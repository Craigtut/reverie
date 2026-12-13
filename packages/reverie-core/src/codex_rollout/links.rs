//! Codex paints a styled label for a local document without its destination.
//! Retain just link pairs for the last queried rollout. Never guess a thread
//! from a folder or a label, and don't silently choose between duplicate labels.
use super::{RolloutLine, extract_assistant_message_text, read_codex_rollout_meta};
use anyhow::{Result, ensure};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::{
    collections::{BTreeSet, HashMap},
    fs::File,
    io::{BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct CodexDocumentLinks {
    path: PathBuf,
    native_id: String,
    offset: u64,
    targets: HashMap<String, BTreeSet<String>>,
    bytes: usize,
}

impl CodexDocumentLinks {
    pub fn destinations(
        &mut self,
        path: &Path,
        native_id: &str,
        label: &str,
    ) -> Result<Vec<String>> {
        let mut file = File::open(path)?;
        if self.path != path || self.native_id != native_id || file.metadata()?.len() < self.offset
        {
            ensure!(
                read_codex_rollout_meta(path)
                    .is_some_and(|m| m.is_root_cli_session && m.session_id == native_id),
                "Unverified Codex thread"
            );
            *self = Self {
                path: path.into(),
                native_id: native_id.into(),
                ..Self::default()
            };
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut reader = BufReader::new(file);
        let mut line = String::new();
        loop {
            line.clear();
            let n = reader.read_line(&mut line)?;
            // Retry a partially appended record on the next request.
            if !line.ends_with('\n') {
                break;
            }
            if line.contains("assistant")
                && line.contains('[')
                && let Ok(record) = serde_json::from_str::<RolloutLine>(&line)
                && record.record_type == "response_item"
                && let Some(message) = extract_assistant_message_text(&record.payload)
            {
                self.collect(&message)?;
            }
            self.offset += n as u64;
        }
        Ok(self
            .targets
            .get(&normalize(label))
            .into_iter()
            .flatten()
            .cloned()
            .collect())
    }

    fn collect(&mut self, message: &str) -> Result<()> {
        let mut active = None;
        for event in Parser::new_ext(message, Options::ENABLE_TABLES) {
            match event {
                Event::Start(Tag::Link { dest_url, .. }) => {
                    active = Some((String::new(), dest_url))
                }
                Event::Text(t) | Event::Code(t) => {
                    if let Some((label, _)) = active.as_mut() {
                        label.push_str(&t)
                    }
                }
                Event::SoftBreak | Event::HardBreak => {
                    if let Some((label, _)) = active.as_mut() {
                        label.push(' ')
                    }
                }
                Event::End(TagEnd::Link) => {
                    if let Some((label, href)) = active.take() {
                        let label = normalize(&label);
                        if label.is_empty() || href.is_empty() || href.starts_with('#') {
                            continue;
                        }
                        let size = label.len() + href.len() + 64;
                        if self
                            .targets
                            .entry(label)
                            .or_default()
                            .insert(href.into_string())
                        {
                            self.bytes += size;
                        }
                        ensure!(self.bytes <= 4 * 1024 * 1024, "Codex link budget exceeded");
                    }
                }
                _ => (),
            }
        }
        Ok(())
    }
}

fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn table_labels_are_scoped_to_assistant_and_native_thread() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        writeln!(
            f,
            "{}",
            serde_json::json!({"type":"session_meta","payload":{"id":"abc","source":"cli"}})
        )
        .unwrap();
        let msg = |role: &str, text: &str| {
            serde_json::json!({"type":"response_item","payload":{"type":"message","role":role,"content":[{"type":"output_text","text":text}]}}).to_string()
        };
        writeln!(f, "{}", msg("user", "[My guide](ignored.md)")).unwrap();
        writeln!(f,"{}",msg("assistant","|Doc|Notes|\n|---|---|\n|[**My** `guide`](docs/a.md#intro)|Test|\n\n`[My guide](ignored.md)`")).unwrap();
        let mut index = CodexDocumentLinks::default();
        assert!(index.destinations(f.path(), "other", "My guide").is_err());
        assert_eq!(
            index.destinations(f.path(), "abc", "My  guide").unwrap(),
            ["docs/a.md#intro"]
        );
        write!(
            f,
            "{}",
            msg("assistant", "[My guide](b.md) [My guide](b.md)")
        )
        .unwrap();
        assert_eq!(
            index
                .destinations(f.path(), "abc", "My guide")
                .unwrap()
                .len(),
            1
        );
        writeln!(f).unwrap();
        assert_eq!(
            index.destinations(f.path(), "abc", "My guide").unwrap(),
            ["b.md", "docs/a.md#intro"]
        );
    }
}
