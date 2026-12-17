//! Per-session hook config writer for Claude Code.
//!
//! Each launched Claude session gets a private settings file (under Reverie's
//! CLI-readable home, never the user's `~/.claude`) declaring lifecycle
//! hooks (command for SessionStart, HTTP otherwise) that point at Reverie's localhost hook server. The launch path attaches
//! it with `claude --settings <file>`, which merges additively on top of the
//! user's own settings and leaves `~/.claude` (credentials/auth) untouched, so
//! no credential-home redirect is needed and the CLI never re-prompts to sign
//! in. We deliberately do NOT set `CLAUDE_CONFIG_DIR`: that would redirect the
//! whole config + credential tree and force a fresh login.
//!
//! Codex is intentionally different: it has no HTTP hook type (command-only)
//! and its command hooks are trust-gated, so it is instrumented entirely through
//! `-c` overrides rather than a written file. That lives in
//! [`crate::codex_hooks`]; this module is Claude-only.
//!
//! This module only writes the files; minting tokens, registering them with
//! the hook server, and attaching them onto the spawn live in the Tauri shell
//! so this module stays trivially unit-testable against a tempdir.

use std::{
    fs::{self, OpenOptions},
    io::Write as _,
    path::{Path, PathBuf},
};

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

use anyhow::{Context, Result};
use serde::Serialize;

use crate::hook_server::HookSource;

/// Hook events we ask each CLI to forward. The translators in
/// [`crate::hook_server`] understand all of these; adding new events here
/// should go together with a new arm in `translate_claude` / `translate_codex`.
const CLAUDE_HOOK_EVENTS: &[&str] = &[
    "PermissionRequest",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "Elicitation",
    "ElicitationResult",
    "Stop",
    "StopFailure",
    "SessionStart",
    "SessionEnd",
    "UserPromptSubmit",
    // Fires when Claude blocks on the user: a permission dialog, an MCP
    // elicitation, or the idle prompt. It is the only hook that signals "the
    // turn is live but the agent is waiting for you" for asks that do NOT cross
    // a tool boundary, so without it a session that pops a question reads as
    // still-working (green) until something else moves it. No matcher: the
    // matcher key is the notification type, not a tool name, and a tool-style
    // `"*"` matcher would suppress it.
    "Notification",
];

/// Claude hook events that key off a tool name and therefore take a `matcher`.
/// Every other event uses the bare `{ hooks: [...] }` group with no matcher.
/// `SessionStart` deliberately stays out of this list: giving it a matcher
/// like `"startup"` would suppress the hook on `resume`, and Reverie resumes
/// sessions constantly, so it must fire for every start source.
const CLAUDE_TOOL_MATCHED_EVENTS: &[&str] = &[
    "PermissionRequest",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
];

/// Outcome of a successful config write. The launch path attaches
/// `config_file` to the spawn (Claude: `--settings <config_file>`). We do not
/// return an env var to set: redirecting the credential home is exactly what
/// this design avoids.
#[derive(Clone, Debug)]
pub struct WrittenHookConfig {
    pub config_dir: PathBuf,
    pub config_file: PathBuf,
}

/// Compose the URL that hook payloads should be POSTed to. Always
/// `http://127.0.0.1:<port>/hooks/<cli>/<token>` so the server can route by
/// source and authorize by token in a single pass.
pub fn hook_url(source: HookSource, port: u16, token: &str) -> String {
    format!("http://127.0.0.1:{port}{}", hook_path(source, token))
}

/// Exact token-bound path used by the session host and runtime.
pub fn hook_path(source: HookSource, token: &str) -> String {
    let cli = match source {
        HookSource::ClaudeCode => "claude",
        HookSource::CodexCli => "codex",
    };
    format!("/hooks/{cli}/{token}")
}

/// Write the Claude Code settings file for one session into `config_dir`. The
/// directory is created (with restrictive permissions on Unix) if it doesn't
/// exist. The resulting `settings.json` is attached at launch with
/// `claude --settings <config_file>`; Claude merges it on top of the user's
/// own settings. Include any existing per-launch settings in the same file
/// because Claude takes a single --settings value.
pub fn write_claude_settings(
    config_dir: &Path,
    hook_url: &str,
    inline_settings: Option<&str>,
    wake_helper: Option<&Path>,
) -> Result<WrittenHookConfig> {
    let mut settings: serde_json::Map<String, serde_json::Value> = inline_settings
        .map(serde_json::from_str)
        .transpose()
        .context("decoding inline Claude Code settings")?
        .unwrap_or_default();
    let mut hooks = build_claude_settings(hook_url).hooks;
    if let Some(path) = wake_helper.and_then(Path::to_str) {
        let quoted = path.replace('\'', r#"'"'"'"#);
        for event in ["SessionStart", "Stop"] {
            hooks
                .get_mut(event)
                .expect("lifecycle hook")
                .push(ClaudeMatcherGroup {
                    matcher: None,
                    hooks: vec![ClaudeHookEntry::Command {
                        command: format!("'{quoted}' --claude-wake"),
                        timeout: 86400,
                        background: true,
                        async_rewake: true,
                    }],
                });
        }
    }
    settings.insert("hooks".to_owned(), serde_json::to_value(hooks)?);
    allow_hook_server_through_sandbox(&mut settings, hook_url)?;
    ensure_private_dir(config_dir)?;
    let json =
        serde_json::to_string_pretty(&settings).context("serializing Claude Code settings.json")?;
    let target = config_dir.join("settings.json");
    write_private_file(&target, json.as_bytes())
        .with_context(|| format!("writing {}", target.display()))?;
    Ok(WrittenHookConfig {
        config_dir: config_dir.to_path_buf(),
        config_file: target,
    })
}

/// With Claude's sandbox on, HTTP hooks go out through the sandbox network
/// proxy, which refuses loopback addresses unless they are listed in
/// `sandbox.network.allowedDomains`; every hook then fails with HTTP 403 and
/// Reverie loses the session's activity. Allow exactly the hook server's
/// `127.0.0.1:<port>`. The entry is added even when this launch doesn't turn
/// the sandbox on, because the user's own settings may. Arrays merge across
/// Claude settings scopes, so this only adds to the user's list.
fn allow_hook_server_through_sandbox(
    settings: &mut serde_json::Map<String, serde_json::Value>,
    hook_url: &str,
) -> Result<()> {
    let Some(authority) = hook_url
        .strip_prefix("http://")
        .and_then(|rest| rest.split('/').next())
        .filter(|authority| !authority.is_empty())
    else {
        return Ok(());
    };
    let allowed = settings
        .entry("sandbox")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .context("inline Claude setting `sandbox` is not an object")?
        .entry("network")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .context("inline Claude setting `sandbox.network` is not an object")?
        .entry("allowedDomains")
        .or_insert_with(|| serde_json::json!([]))
        .as_array_mut()
        .context("inline Claude setting `sandbox.network.allowedDomains` is not an array")?;
    if !allowed.iter().any(|entry| entry == authority) {
        allowed.push(authority.into());
    }
    Ok(())
}

#[derive(Debug, Serialize)]
struct ClaudeSettings<'a> {
    hooks: std::collections::BTreeMap<&'static str, Vec<ClaudeMatcherGroup<'a>>>,
}

/// One entry under an event in Claude's `hooks` map. Claude requires this
/// `{ matcher?, hooks: [...] }` grouping; a flat list of hook entries is
/// silently ignored. `matcher` is present only for tool-keyed events.
#[derive(Debug, Serialize)]
struct ClaudeMatcherGroup<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    matcher: Option<&'static str>,
    hooks: Vec<ClaudeHookEntry<'a>>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ClaudeHookEntry<'a> {
    Http {
        url: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        timeout: Option<u64>,
    },
    Command {
        command: String,
        timeout: u64,
        // Keep older clients that only understand async from blocking on the wait.
        #[serde(rename = "async", skip_serializing_if = "std::ops::Not::not")]
        background: bool,
        #[serde(rename = "asyncRewake", skip_serializing_if = "std::ops::Not::not")]
        async_rewake: bool,
    },
}

/// Per-event hook timeout override, in seconds. PermissionRequest holds its HTTP
/// connection open while the user answers the native approval card, so it gets a
/// long ceiling, set comfortably above the hook server's own decision wait
/// (`APPROVAL_DECISION_TIMEOUT`, 600s). That ordering matters: Claude must wait
/// for our reply, be it a decision or the no-decision 204 we send when the wait
/// times out, rather than abandoning the hook first and prompting in its TUI.
/// Every other event replies immediately and keeps Claude's defaults.
fn claude_hook_timeout(event: &str) -> Option<u64> {
    match event {
        "PermissionRequest" => Some(900),
        _ => None,
    }
}

// Claude 2.1.296 ignores HTTP SessionStart hooks. Send the startup
// payload directly from stdin. Do not read curl config or use a proxy.
#[cfg(unix)]
fn session_start_command(url: &str) -> String {
    let quoted = url.replace('\'', r#"'"'"'"#);
    format!(
        "/usr/bin/curl -q --noproxy '*' --silent --max-time 2 --header 'Content-Type: application/json' --data-binary @- -- '{quoted}' >/dev/null 2>&1 || true"
    )
}

#[cfg(windows)]
fn session_start_command(url: &str) -> String {
    let windows = std::env::var("SystemRoot")
        .unwrap_or_else(|_| "C:/Windows".into())
        .replace('\\', "/");
    // Only allow a literal path and the generated loopback URL in the command.
    if !windows
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || b":/-_ .".contains(&c))
        || !url
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b":/-_.".contains(&c))
    {
        return String::new();
    }
    format!(
        r#""{windows}/System32/curl.exe" -q --noproxy "*" --silent --max-time 2 --header "Content-Type: application/json" --data-binary "@-" --output NUL -- "{url}""#
    )
}

fn build_claude_settings(hook_url: &str) -> ClaudeSettings<'_> {
    let mut hooks = std::collections::BTreeMap::new();
    for event in CLAUDE_HOOK_EVENTS {
        let matcher = if CLAUDE_TOOL_MATCHED_EVENTS.contains(event) {
            Some("*")
        } else {
            None
        };
        hooks.insert(
            *event,
            vec![ClaudeMatcherGroup {
                matcher,
                hooks: vec![if *event == "SessionStart" {
                    ClaudeHookEntry::Command {
                        command: session_start_command(hook_url),
                        timeout: 3,
                        background: false,
                        async_rewake: false,
                    }
                } else {
                    ClaudeHookEntry::Http {
                        url: hook_url,
                        timeout: claude_hook_timeout(event),
                    }
                }],
            }],
        );
    }
    ClaudeSettings { hooks }
}

fn ensure_private_dir(dir: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)?;
        }
        crate::local_ipc::private_directory(dir)?;
    }
    #[cfg(unix)]
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = fs::metadata(dir).with_context(|| format!("stat {}", dir.display()))?;
        let mut perms = metadata.permissions();
        perms.set_mode(0o700);
        fs::set_permissions(dir, perms).with_context(|| format!("chmod 0700 {}", dir.display()))?;
    }
    Ok(())
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn hook_url_formats_claude_and_codex_paths() {
        assert_eq!(
            hook_url(HookSource::ClaudeCode, 42_111, "tok-abc"),
            "http://127.0.0.1:42111/hooks/claude/tok-abc"
        );
        assert_eq!(
            hook_url(HookSource::CodexCli, 42_111, "tok-abc"),
            "http://127.0.0.1:42111/hooks/codex/tok-abc"
        );
    }

    #[test]
    fn claude_wake_preserves_lifecycle_hooks_and_quotes_the_sidecar() {
        let dir = TempDir::new().unwrap();
        let written = write_claude_settings(
            dir.path(),
            "http://127.0.0.1:9000/hooks/claude/test",
            None,
            Some(Path::new("/Agent's App/hook")),
        )
        .unwrap();
        let settings: serde_json::Value =
            serde_json::from_slice(&fs::read(written.config_file).unwrap()).unwrap();
        for event in CLAUDE_HOOK_EVENTS {
            let groups = settings["hooks"][*event].as_array().unwrap();
            assert!(groups[0]["hooks"][0].get("asyncRewake").is_none());
            if matches!(*event, "SessionStart" | "Stop") {
                assert_eq!(groups.len(), 2);
                let wake = &groups[1]["hooks"][0];
                assert_eq!(wake["type"], "command");
                assert_eq!(wake["command"], r#"'/Agent'"'"'s App/hook' --claude-wake"#);
                assert_eq!(wake["async"], true);
                assert_eq!(wake["asyncRewake"], true);
            } else {
                assert_eq!(groups.len(), 1);
            }
        }
    }

    #[test]
    fn write_claude_settings_uses_supported_transport_for_every_event() {
        let dir = TempDir::new().unwrap();
        let url = "http://127.0.0.1:9000/hooks/claude/tok-1";
        let written = write_claude_settings(
            &dir.path().join("claude"),
            url,
            Some(r#"{"sandbox":{"enabled":true}}"#),
            None,
        )
        .expect("writes");
        assert_eq!(written.config_file, dir.path().join("claude/settings.json"));

        let body = fs::read_to_string(&written.config_file).expect("read settings.json");
        let parsed: serde_json::Value = serde_json::from_str(&body).expect("valid json");
        assert_eq!(parsed["sandbox"]["enabled"], true);
        assert_eq!(
            parsed["sandbox"]["network"]["allowedDomains"],
            serde_json::json!(["127.0.0.1:9000"]),
            "the sandbox proxy must let HTTP hooks reach the hook server"
        );
        let hooks = parsed
            .get("hooks")
            .and_then(|h| h.as_object())
            .expect("hooks object");
        for event in CLAUDE_HOOK_EVENTS {
            let groups = hooks
                .get(*event)
                .and_then(|v| v.as_array())
                .unwrap_or_else(|| panic!("missing hook group for {event}"));
            assert_eq!(groups.len(), 1, "{event} should have one matcher group");
            let group = &groups[0];

            // The HTTP hook lives in the nested `hooks` array, NOT flat on the
            // group: Claude ignores a flat hook entry.
            let entries = group
                .get("hooks")
                .and_then(|v| v.as_array())
                .unwrap_or_else(|| panic!("{event} group missing nested hooks array"));
            assert_eq!(entries.len(), 1, "{event} should declare one HTTP hook");
            if *event == "SessionStart" {
                assert_eq!(entries[0]["type"], "command");
                assert!(entries[0]["command"].as_str().unwrap().contains(url));
            } else {
                assert_eq!(entries[0]["type"], "http");
                assert_eq!(entries[0]["url"], url);
            }

            // Tool-keyed events carry a matcher; lifecycle events must not, and
            // SessionStart in particular must stay matcher-free so it fires on
            // resume as well as startup.
            if CLAUDE_TOOL_MATCHED_EVENTS.contains(event) {
                assert_eq!(group["matcher"], "*", "{event} should match all tools");
            } else {
                assert!(
                    group.get("matcher").is_none(),
                    "{event} must not carry a matcher (would suppress resume/lifecycle)"
                );
            }

            // PermissionRequest holds open for the approval card, so it carries a
            // long timeout; every other event keeps Claude's defaults (no field).
            if *event == "PermissionRequest" {
                assert_eq!(
                    entries[0]["timeout"], 900,
                    "PermissionRequest should hold open for the approval card"
                );
            } else if *event == "SessionStart" {
                assert_eq!(entries[0]["timeout"], 3);
            } else {
                assert!(
                    entries[0].get("timeout").is_none(),
                    "{event} should not override Claude's default timeout"
                );
            }
        }
    }

    #[test]
    fn hook_server_allowance_keeps_existing_sandbox_settings() {
        let dir = TempDir::new().unwrap();
        let url = "http://127.0.0.1:9000/hooks/claude/tok-1";
        let inline = r#"{"sandbox":{"enabled":false,"network":{"allowedDomains":["github.com","127.0.0.1:9000"]}}}"#;
        let written = write_claude_settings(&dir.path().join("claude"), url, Some(inline), None)
            .expect("writes");
        let parsed: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&written.config_file).unwrap()).unwrap();
        assert_eq!(parsed["sandbox"]["enabled"], false);
        assert_eq!(
            parsed["sandbox"]["network"]["allowedDomains"],
            serde_json::json!(["github.com", "127.0.0.1:9000"])
        );

        let written =
            write_claude_settings(&dir.path().join("claude"), url, None, None).expect("writes");
        let parsed: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&written.config_file).unwrap()).unwrap();
        assert!(parsed["sandbox"].get("enabled").is_none());
        assert_eq!(
            parsed["sandbox"]["network"]["allowedDomains"],
            serde_json::json!(["127.0.0.1:9000"])
        );
    }

    #[cfg(unix)]
    #[test]
    fn config_files_get_owner_only_permissions_on_unix() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        let written =
            write_claude_settings(&dir.path().join("claude"), "http://localhost/h", None, None)
                .expect("writes");

        let dir_mode = fs::metadata(&written.config_dir)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let file_mode = fs::metadata(&written.config_file)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700, "config dir should be private");
        assert_eq!(
            file_mode, 0o600,
            "config file should be owner read/write only"
        );
    }
}
