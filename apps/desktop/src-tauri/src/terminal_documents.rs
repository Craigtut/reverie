//! Local terminal file gestures. The webview supplies a session and what was
//! clicked. Only the backend chooses a working directory and Codex rollout.
use std::{collections::BTreeSet, path::Path, sync::Mutex};

use percent_encoding::percent_decode_str;
use reverie_core::{
    WorkspaceService,
    codex_rollout::CodexDocumentLinks,
    domain::{AgentKind, Session, SessionId},
};
use serde::Deserialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

#[derive(Default)]
pub(crate) struct DocumentLinks(Mutex<CodexDocumentLinks>);

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Target {
    Path {
        text: String,
    },
    Uri {
        text: String,
    },
    Label {
        text: String,
        fallback: Option<String>,
    },
}

#[tauri::command]
pub(crate) async fn resolve_terminal_document(
    app: AppHandle,
    session_id: SessionId,
    target: Target,
) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let session = app
            .state::<WorkspaceService>()
            .session(session_id)
            .map_err(|_| "Couldn’t read this session.")?
            .ok_or("Session no longer available.")?;
        resolve(&session, &app.state::<DocumentLinks>(), target)
    })
    .await
    .map_err(|_| "Couldn’t look up this document.")?
}

fn resolve(
    session: &Session,
    links: &DocumentLinks,
    target: Target,
) -> Result<Vec<String>, String> {
    let (raw, encoded) = match target {
        Target::Path { text } => (vec![text], false),
        Target::Uri { text } => (vec![text], true),
        Target::Label { text, fallback } => {
            let mut matches = Vec::new();
            if session.agent_kind == AgentKind::CodexCli
                && let Some(native) = &session.native_session_ref
                && native.kind == AgentKind::CodexCli
                && let (Some(path), Some(id)) = (&native.metadata_path, &native.session_id)
            {
                matches = links
                    .0
                    .lock()
                    .map_err(|_| "Couldn’t read document links.")?
                    .destinations(path, id, &text)
                    .map_err(|_| "Couldn’t read this Codex conversation.")?;
            }
            if matches.is_empty() {
                (fallback.into_iter().collect(), false)
            } else {
                (matches, true)
            }
        }
    };
    let paths: BTreeSet<_> = raw
        .iter()
        .filter_map(|s| document_path(&session.cwd, s, encoded))
        .collect();
    Ok(paths.into_iter().collect())
}

// Opening rechecks the canonical destination, including after an ambiguity
// picker or a symlink change. Never pass terminal text to a shell or URL opener.
#[tauri::command]
pub(crate) async fn open_terminal_document(app: AppHandle, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !Path::new(&path).is_absolute() || checked_file(Path::new(&path)).as_ref() != Some(&path)
        {
            return Err("This document is no longer available.".to_owned());
        }
        app.opener()
            .open_path(path, None::<&str>)
            .map_err(|_| "Couldn’t open this document in its default app.".to_owned())
    })
    .await
    .map_err(|_| "Couldn’t open this document.")?
}

fn strip_location(mut s: &str) -> &str {
    for _ in 0..2 {
        if let Some((path, n)) = s.rsplit_once(':')
            && !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_digit())
        {
            s = path
        } else {
            break;
        }
    }
    s
}

fn document_path(cwd: &Path, raw: &str, encoded: bool) -> Option<String> {
    if raw.len() > 16384 || raw.chars().any(char::is_control) {
        return None;
    }
    let s = raw.trim();
    let path = if s
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file:"))
    {
        let uri = tauri::Url::parse(s).ok()?;
        if uri.host_str().is_some_and(|h| h != "localhost") {
            return None;
        }
        uri.to_file_path().ok()?
    } else {
        // A literal path can contain a # or %. Markdown and OSC destinations
        // have URL semantics and are decoded exactly once.
        let literal = if encoded {
            percent_decode_str(s.split(['#', '?']).next()?)
                .decode_utf8()
                .ok()?
        } else {
            std::borrow::Cow::Borrowed(s)
        };
        let mut name = literal.as_ref();
        if !encoded
            && let Some((base, suffix)) = name.rsplit_once("#L")
            && suffix.starts_with(|c: char| c.is_ascii_digit())
        {
            name = base;
        }
        if name.starts_with("//") || name.starts_with("\\\\") || name.contains("://") {
            return None;
        }
        if let Some(tail) = name.strip_prefix("~/") {
            crate::path_env::user_home()?.join(tail)
        } else {
            cwd.join(name)
        }
    };
    let path = strip_location(path.to_str()?);
    if path.chars().any(char::is_control) || path.starts_with("//") || path.starts_with("\\\\") {
        return None;
    }
    #[cfg(unix)]
    if path.contains(':') {
        return None;
    }
    checked_file(Path::new(path))
}

fn checked_file(path: &Path) -> Option<String> {
    let path = path.canonicalize().ok()?;
    let metadata = path.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 != 0 {
            return None;
        }
    }
    // Positive list: application bundles, command files, shortcuts and other
    // launchable formats never go through the OS default application handler.
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    const DOCUMENT_EXTENSIONS: &[&str] = &[
        "md", "mdx", "markdown", "txt", "rst", "adoc", "rtf", "pdf", "doc", "docx", "odt", "pages",
        "xls", "xlsx", "csv", "tsv", "ods", "numbers", "ppt", "pptx", "key", "odp", "png", "jpg",
        "jpeg", "gif", "webp", "heic", "svg", "tiff", "bmp", "json", "jsonl", "toml", "yaml",
        "yml", "ini", "log", "xml", "html", "htm", "css", "scss", "rs", "tsx", "jsx", "c", "cpp",
        "h", "hpp", "go", "swift", "java", "kt", "zig", "sql", "diff", "patch", "lock", "vue",
        "svelte",
    ];
    let allowed = DOCUMENT_EXTENSIONS.contains(&ext.as_str())
        || cfg!(target_os = "macos")
            && matches!(ext.as_str(), "ts" | "js" | "mjs" | "cjs" | "py" | "rb")
        || matches!(
            path.file_name()?.to_str()?,
            "README" | "LICENSE" | "CHANGELOG" | "Dockerfile" | "Makefile"
        );
    if !allowed {
        return None;
    }
    path.into_os_string().into_string().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn hidden_label_resolves_against_only_the_bound_session() {
        let d = tempfile::tempdir().unwrap();
        let cwd = d.path().canonicalize().unwrap();
        let file = cwd.join("a.md");
        fs::write(&file, "# Test").unwrap();
        let log = cwd.join("rollout.jsonl");
        let meta = serde_json::json!({"type":"session_meta","payload":{"id":"abc","source":"cli"}});
        let message = serde_json::json!({"type":"response_item","payload":{
            "type":"message","role":"assistant","content":[{"type":"output_text",
            "text":"|Doc|Notes|\n|---|---|\n|[Table guide](./a.md#intro)|Details|"}]}});
        fs::write(&log, format!("{meta}\n{message}\n")).unwrap();
        let mut session = Session::new(uuid::Uuid::new_v4(), "test", AgentKind::CodexCli, cwd);
        let index = DocumentLinks::default();
        let label = || {
            serde_json::from_value(serde_json::json!({"kind":"label","text":"Table guide"}))
                .unwrap()
        };
        assert!(resolve(&session, &index, label()).unwrap().is_empty());
        session.native_session_ref = Some(reverie_core::domain::NativeSessionRef::codex(
            "abc",
            Some(log),
        ));
        assert_eq!(
            resolve(&session, &index, label()).unwrap(),
            [file.to_str().unwrap()]
        );
    }

    #[test]
    fn resolves_relative_absolute_and_encoded_links() {
        let d = tempfile::tempdir().unwrap();
        let cwd = d.path().canonicalize().unwrap();
        let path = cwd.join("my guide.md");
        fs::write(&path, "test").unwrap();
        for (s, encoded) in [
            ("./my guide.md:14:3".to_owned(), false),
            ("my%20guide.md#intro".into(), true),
            (format!("{}#L42", path.display()), false),
            (tauri::Url::from_file_path(&path).unwrap().to_string(), true),
        ] {
            assert_eq!(document_path(&cwd, &s, encoded).as_deref(), path.to_str());
        }
        for bad in [
            "file://remote/foo.md",
            "https://host/foo.md",
            "missing.md",
            "../",
            "bad%00.md",
        ] {
            assert_eq!(document_path(&cwd, bad, true), None);
        }
    }

    #[cfg(unix)]
    #[test]
    fn never_opens_executables_even_through_document_symlinks() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let d = tempfile::tempdir().unwrap();
        let command = d.path().join("a.command");
        fs::write(&command, "test").unwrap();
        let alias = d.path().join("alias.md");
        symlink(&command, &alias).unwrap();
        assert!(checked_file(&alias).is_none());
        let executable = d.path().join("test.md");
        fs::write(&executable, "test").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(checked_file(&executable).is_none());
    }
}
