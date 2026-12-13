use super::{AgentKind, NativeSessionRef, same_logical_path};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{BufRead, BufReader, ErrorKind, Read},
    path::{Path, PathBuf},
};

// Since 0.9, Cortex writes one compact metadata line followed by a potentially
// large private checkpoint. Never deserialize the checkpoint into adapter_payload.
const HEADER_LIMIT: u64 = 256 * 1024;
const PREFIX: &[u8] = br#"{"meta":"#;

fn checkpoint_header(path: &Path) -> Result<Option<CortexSessionMetadata>> {
    let file = match fs::metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
        Ok(info) => {
            ensure!(info.is_file(), "invalid Cortex checkpoint");
            fs::File::open(path)?
        }
    };
    let mut reader = BufReader::new(file.take(HEADER_LIMIT));
    if !reader.fill_buf()?.starts_with(PREFIX) {
        // Older releases wrote a separate checkpoint and meta.json.
        return Ok(None);
    }
    let mut line = Vec::new();
    reader.read_until(b'\n', &mut line)?;
    let header = line[PREFIX.len()..]
        .strip_suffix(b",\n")
        .context("invalid or oversized Cortex metadata header")?;
    let metadata: CortexSessionMetadata = serde_json::from_slice(header)?;
    ensure!(
        path.parent().and_then(Path::file_name) == Some(std::ffi::OsStr::new(&metadata.id)),
        "Cortex metadata does not match the session directory"
    );
    Ok(Some(metadata))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CortexSessionMetadata {
    pub id: String,
    pub mode: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub cwd: PathBuf,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    #[serde(flatten)]
    pub adapter_payload: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CortexSessionDiscovery {
    pub metadata_path: PathBuf,
    pub metadata: CortexSessionMetadata,
}

impl CortexSessionMetadata {
    pub fn from_json(encoded: &str) -> Result<Self> {
        serde_json::from_str(encoded).context("failed to decode Cortex session metadata")
    }

    pub fn metadata_path(cortex_home: impl AsRef<Path>, session_id: &str) -> PathBuf {
        cortex_home
            .as_ref()
            .join("sessions")
            .join(session_id)
            .join("meta.json")
    }

    /// Resolve a saved metadata path, including pre-upgrade session references.
    /// A 0.9 header supersedes any stale meta.json left by the previous CLI.
    pub(crate) fn read(path: PathBuf) -> Result<CortexSessionDiscovery> {
        let name = path.file_name().and_then(|name| name.to_str());
        if matches!(name, Some("meta.json" | "state.json")) {
            let state = path.with_file_name("state.json");
            if let Some(metadata) = checkpoint_header(&state)? {
                return Ok(CortexSessionDiscovery {
                    metadata_path: state,
                    metadata,
                });
            }
            ensure!(
                name != Some("state.json"),
                "Cortex checkpoint has no metadata header"
            );
        }
        ensure!(path.is_file(), "missing Cortex metadata");
        let metadata = Self::from_json(&fs::read_to_string(&path)?)?;
        Ok(CortexSessionDiscovery {
            metadata_path: path,
            metadata,
        })
    }

    pub fn discover_latest_for_cwd(
        cortex_home: impl AsRef<Path>,
        cwd: impl AsRef<Path>,
        launched_after_ms: Option<i64>,
        claimed_native_ids: &BTreeSet<String>,
    ) -> Result<Option<CortexSessionDiscovery>> {
        let sessions_dir = cortex_home.as_ref().join("sessions");
        if !sessions_dir.exists() {
            return Ok(None);
        }

        let mut best: Option<CortexSessionDiscovery> = None;
        for entry in fs::read_dir(&sessions_dir).with_context(|| {
            format!(
                "failed to read Cortex sessions directory at {}",
                sessions_dir.display()
            )
        })? {
            let entry = entry.with_context(|| {
                format!(
                    "failed to inspect Cortex session entry under {}",
                    sessions_dir.display()
                )
            })?;
            let Ok(CortexSessionDiscovery {
                metadata_path,
                metadata,
            }) = Self::read(entry.path().join("meta.json"))
            else {
                continue;
            };
            if entry.file_name() != std::ffi::OsStr::new(&metadata.id) {
                continue;
            }

            if !same_logical_path(&metadata.cwd, cwd.as_ref()) {
                continue;
            }
            // Never adopt a native id another Reverie session already owns.
            if claimed_native_ids.contains(&metadata.id) {
                continue;
            }

            let timestamp = metadata
                .updated_at
                .or(metadata.created_at)
                .unwrap_or_default();
            if let Some(min_timestamp) = launched_after_ms {
                if timestamp < min_timestamp {
                    continue;
                }
            }

            let should_replace = best
                .as_ref()
                .map(|current| {
                    let current_timestamp = current
                        .metadata
                        .updated_at
                        .or(current.metadata.created_at)
                        .unwrap_or_default();
                    timestamp > current_timestamp
                        || (timestamp == current_timestamp && metadata.id > current.metadata.id)
                })
                .unwrap_or(true);

            if should_replace {
                best = Some(CortexSessionDiscovery {
                    metadata_path,
                    metadata,
                });
            }
        }

        Ok(best)
    }

    pub fn into_native_ref(self, metadata_path: impl Into<PathBuf>) -> NativeSessionRef {
        let mut payload = serde_json::Map::new();
        payload.insert("cwd".to_owned(), serde_json::json!(self.cwd));
        if let Some(mode) = self.mode {
            payload.insert("mode".to_owned(), serde_json::json!(mode));
        }
        if let Some(provider) = self.provider {
            payload.insert("provider".to_owned(), serde_json::json!(provider));
        }
        if let Some(model) = self.model {
            payload.insert("model".to_owned(), serde_json::json!(model));
        }
        if let Some(created_at) = self.created_at {
            payload.insert("createdAt".to_owned(), serde_json::json!(created_at));
        }
        if let Some(updated_at) = self.updated_at {
            payload.insert("updatedAt".to_owned(), serde_json::json!(updated_at));
        }
        for (key, value) in self.adapter_payload {
            payload.insert(key, value);
        }

        NativeSessionRef {
            kind: AgentKind::CortexCode,
            session_id: Some(self.id),
            metadata_path: Some(metadata_path.into()),
            adapter_payload: serde_json::Value::Object(payload),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_header_supersedes_legacy_metadata_without_ingesting_the_checkpoint() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("sessions/native");
        fs::create_dir_all(&dir).unwrap();
        let legacy = dir.join("meta.json");
        let state = dir.join("state.json");
        let meta = serde_json::json!({"id":"native","cwd":root.path(),"updatedAt":2000});
        fs::write(&legacy, r#"{"id":"native","cwd":"old","updatedAt":1000}"#).unwrap();
        fs::write(&state, r#"{"version":1,"history":[]}"#).unwrap();
        assert_eq!(
            CortexSessionMetadata::read(legacy.clone())
                .unwrap()
                .metadata_path,
            legacy
        );
        // Invalid UTF-8 beyond the first line catches any full-file reads.
        let mut checkpoint = format!("{{\"meta\":{meta},\n\"state\":").into_bytes();
        checkpoint.extend_from_slice(&[0xff; 1024]);
        fs::write(&state, checkpoint).unwrap();
        let discover = |claimed: &BTreeSet<String>| {
            CortexSessionMetadata::discover_latest_for_cwd(
                root.path(),
                root.path(),
                Some(1500),
                claimed,
            )
            .unwrap()
        };
        let found = discover(&BTreeSet::new()).unwrap();
        assert_eq!(found.metadata_path, state);
        assert_eq!(found.metadata.updated_at, Some(2000));
        assert!(found.metadata.adapter_payload.is_empty());
        assert!(discover(&BTreeSet::from(["native".to_owned()])).is_none());
        assert_eq!(CortexSessionMetadata::read(state.clone()).unwrap(), found);
    }

    #[test]
    fn invalid_headers_do_not_fall_back_to_stale_metadata() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("meta.json");
        fs::write(&path, r#"{"id":"native","cwd":"old"}"#).unwrap();
        for header in [
            r#"{"id":"wrong","cwd":"elsewhere"}"#.to_string(),
            " ".repeat(HEADER_LIMIT as usize),
            "broken".to_string(),
        ] {
            fs::write(
                root.path().join("state.json"),
                format!("{{\"meta\":{header},\n\"state\":{{}}}}"),
            )
            .unwrap();
            assert!(CortexSessionMetadata::read(path.clone()).is_err());
        }
    }
}
