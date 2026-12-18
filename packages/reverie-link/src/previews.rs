//! A paired computer's last list of names. The cache can never supply a
//! Workspace or a command target. Its only authority is the current roster.
use crate::private_files;
use reverie_peer::{Phase, Viewing, Workspace};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const PREFIX: &str = "viewer-preview-";
const LIMIT: u64 = 2 * 1024 * 1024;
const WEEK: u64 = 7 * 24 * 3600;

// Keep a closed list of fields even if the wire gains new ones.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Preview {
    saved_at: u64,
    projects: Vec<Project>,
    topics: Vec<Topic>,
    sessions: Vec<Session>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    id: Uuid,
    name: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Topic {
    id: Uuid,
    project_id: Option<Uuid>,
    title: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Session {
    id: Uuid,
    topic_id: Uuid,
    title: String,
    agent: String,
}

impl Preview {
    fn capture(workspace: &Workspace, saved_at: u64) -> Self {
        // Preserve recency by order alone. No run times or activity logs.
        let mut recent: Vec<_> = workspace.sessions.iter().collect();
        recent.sort_by_key(|s| std::cmp::Reverse(&s.updated_at));
        Self {
            saved_at,
            projects: workspace
                .projects
                .iter()
                .map(|p| Project {
                    id: p.id,
                    name: p.name.clone(),
                })
                .collect(),
            topics: workspace
                .topics
                .iter()
                .map(|t| Topic {
                    id: t.id,
                    project_id: t.project_id,
                    title: t.title.clone(),
                })
                .collect(),
            sessions: recent
                .into_iter()
                .map(|s| Session {
                    id: s.id,
                    topic_id: s.topic_id,
                    title: s.title.clone(),
                    agent: s.agent.clone(),
                })
                .collect(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    pairing: Uuid,
    preview: Preview,
}

/// One owner per running installation. DeviceViews serializes the roster
/// read, projection and file replacement with removal on a blocking worker.
pub struct PreviewCache {
    root: PathBuf,
    entries: HashMap<Uuid, Preview>,
    opened: bool,
}

impl PreviewCache {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            entries: HashMap::new(),
            opened: false,
        }
    }

    fn path(&self, id: Uuid) -> PathBuf {
        self.root.join(format!("{PREFIX}{id}.json"))
    }

    pub fn clear(root: &Path) -> io::Result<()> {
        sweep(root, &HashSet::new())
    }

    pub fn forget(&mut self, id: Uuid) -> io::Result<()> {
        self.entries.remove(&id);
        let path = self.path(id);
        let removed = delete(&path);
        let staged = delete(&path.with_extension("pending"));
        removed.and(staged)
    }

    pub fn refresh<'a>(
        &mut self,
        views: impl Iterator<Item = (Uuid, &'a Viewing)>,
    ) -> HashMap<Uuid, Preview> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.update(views, now)
    }

    fn update<'a>(
        &mut self,
        views: impl Iterator<Item = (Uuid, &'a Viewing)>,
        now: u64,
    ) -> HashMap<Uuid, Preview> {
        let views: Vec<_> = views
            .filter(|(_, view)| {
                matches!(
                    view.phase,
                    Phase::Online | Phase::Connecting | Phase::Offline
                )
            })
            .collect();
        let allowed: HashSet<_> = views.iter().map(|(id, _)| *id).collect();
        if !self.opened {
            // A crash can leave a staged write or a file for a retired grant.
            let _ = sweep(&self.root, &allowed);
            for &id in &allowed {
                if let Some(preview) = read(&self.path(id), id) {
                    self.entries.insert(id, preview);
                } else {
                    let _ = self.forget(id);
                }
            }
            self.opened = true;
        }
        let expired: Vec<_> = self
            .entries
            .iter()
            .filter(|(id, preview)| {
                !allowed.contains(id)
                    || now
                        .checked_sub(preview.saved_at)
                        .is_none_or(|age| age >= WEEK)
            })
            .map(|(id, _)| *id)
            .collect();
        for id in expired {
            let _ = self.forget(id);
        }
        let mut result = HashMap::new();
        for (id, view) in views {
            if view.phase == Phase::Online {
                if let Some(workspace) = &view.workspace {
                    self.record(id, workspace, now);
                }
            } else if let Some(preview) = self.entries.get(&id) {
                result.insert(id, preview.clone());
            }
        }
        result
    }

    fn record(&mut self, id: Uuid, workspace: &Workspace, now: u64) {
        // Polling, approvals and terminal activity alone must not cause a
        // disk write every second. Renew unchanged names at most hourly.
        let saved = self.entries.get(&id);
        let mut preview = Preview::capture(workspace, saved.map_or(now, |p| p.saved_at));
        if saved == Some(&preview) && now.saturating_sub(preview.saved_at) < 3600 {
            return;
        }
        preview.saved_at = now;
        let record = Record {
            version: 1,
            pairing: id,
            preview,
        };
        let path = self.path(id);
        if let Ok(bytes) = serde_json::to_vec(&record)
            && bytes.len() as u64 <= LIMIT
            && private_files::replace(&path, &bytes).is_ok()
        {
            self.entries.insert(id, record.preview);
        } else {
            // A failed replacement must not resurrect deleted sessions.
            let _ = self.forget(id);
        }
    }
}

fn read(path: &Path, id: Uuid) -> Option<Preview> {
    let mut bytes = Vec::new();
    private_files::read(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    let record: Record = serde_json::from_slice(&bytes).ok()?;
    (record.version == 1 && record.pairing == id).then_some(record.preview)
}

fn delete(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn sweep(root: &Path, allowed: &HashSet<Uuid>) -> io::Result<()> {
    let mut result = Ok(());
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        let Some(stem) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix(PREFIX))
        else {
            continue;
        };
        let Ok(id) = Uuid::parse_str(stem) else {
            continue;
        };
        match path.extension().and_then(|s| s.to_str()) {
            Some("pending") => result = delete(&path).and(result),
            Some("json") if !allowed.contains(&id) => result = delete(&path).and(result),
            _ => {}
        }
    }
    result
}

#[cfg(test)]
mod tests;
