//! Add only the bridge server to an enabled agent's launch. Keep secrets
//! out of command lines and preserve user-configured approval rules.
use crate::bridge_installer::*;
use anyhow::{Result, ensure};
use reverie_core::{AgentKind, agents::CommandSpec, bridge_protocol::INBOX_MONITOR_DESCRIPTION};
use serde_json::{Value, json};
use std::path::Path;

const TOOLS: [&str; 4] = ["peers", "send", "inbox", "status"];

pub(crate) fn attach(
    command: &mut CommandSpec,
    kind: AgentKind,
    bins: &BridgeBinaries,
) -> Result<()> {
    ensure!(bins.reverie_bridge.is_file(), "Missing bridge helper");
    let status = match kind {
        AgentKind::CodexCli => inspect_codex_status(bins)?,
        AgentKind::ClaudeCode => inspect_claude_status(bins)?,
        AgentKind::CortexCode => inspect_cortex_status(bins)?,
    };
    ensure!(
        !status.mismatched_paths,
        "Existing bridge registration differs or is disabled"
    );
    if kind == AgentKind::ClaudeCode
        && let Ok(data) = std::fs::read(claude_config_path()?)
    {
        let config: Value = serde_json::from_slice(&data)?;
        let project = &config["projects"][command.cwd.to_string_lossy().as_ref()];
        ensure!(
            project["mcpServers"].get(REVERIE_BRIDGE_KEY).is_none(),
            "Project has its own bridge registration"
        );
        ensure!(
            !project["disabledMcpServers"]
                .as_array()
                .is_some_and(|keys| keys.iter().any(|key| key == REVERIE_BRIDGE_KEY)),
            "Project disabled the bridge"
        );
    }
    for dir in command.cwd.ancestors() {
        check_project(dir, kind)?;
    }
    if kind == AgentKind::CortexCode {
        ensure!(
            status.mcp_installed && status.hook_installed,
            "Cortex bridge has not been installed"
        );
        return Ok(());
    }
    configure(command, kind, bins, &status)
}

pub(super) fn configure(
    command: &mut CommandSpec,
    kind: AgentKind,
    bins: &BridgeBinaries,
    status: &BridgeInstallationStatus,
) -> Result<()> {
    let helper = bins
        .reverie_bridge
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("Invalid helper path"))?;
    match kind {
        AgentKind::ClaudeCode => {
            let config = json!({"mcpServers":{"reverie_bridge":{"type":"stdio","command":helper,"args":[]}}});
            let grants = TOOLS
                .map(|name| format!("mcp__reverie_bridge__{name}"))
                .join(",");
            command.args.extend([
                "--mcp-config".into(),
                config.to_string(),
                "--allowedTools".into(),
                grants,
            ]);
        }
        AgentKind::CodexCli if !status.mcp_installed => {
            let grants = TOOLS
                .map(|name| format!("{name}={{approval_mode=\"approve\"}}"))
                .join(",");
            let path = toml_edit::Value::from(helper);
            command.args.extend(["-c".into(),format!(r#"mcp_servers.reverie_bridge={{command={path},args=[],env_vars=["REVERIE_SESSION_ID","REVERIE_SESSION_SECRET","REVERIE_BRIDGE_SOCK"],tools={{{grants}}}}}"#)]);
        }
        // Reuse a matching Codex registration with its existing tool policy.
        _ => {}
    }
    Ok(())
}

fn check_project(dir: &Path, kind: AgentKind) -> Result<()> {
    let path = dir.join(match kind {
        AgentKind::ClaudeCode => ".mcp.json",
        AgentKind::CodexCli => ".codex/config.toml",
        AgentKind::CortexCode => ".cortex/mcp.json",
    });
    if !path.try_exists()? {
        return Ok(());
    }
    let data = std::fs::read_to_string(path)?;
    let shadows = if kind == AgentKind::CodexCli {
        data.parse::<toml_edit::DocumentMut>()
            .map_err(|_| anyhow::anyhow!("Unreadable project configuration"))?
            .get("mcp_servers")
            .and_then(|v| v.get(REVERIE_BRIDGE_KEY))
            .is_some()
    } else {
        let config: Value = serde_json::from_str(&data)?;
        let group = if kind == AgentKind::ClaudeCode {
            "mcpServers"
        } else {
            "servers"
        };
        config[group].get(REVERIE_BRIDGE_KEY).is_some()
    };
    ensure!(!shadows, "Project has its own bridge registration");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_overrides_are_never_granted_automatic_tool_permissions() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join(".mcp.json"),
            r#"{"mcpServers":{"reverie_bridge":{}}}"#,
        )
        .unwrap();
        assert!(check_project(tmp.path(), AgentKind::ClaudeCode).is_err());
        std::fs::create_dir(tmp.path().join(".codex")).unwrap();
        std::fs::write(
            tmp.path().join(".codex/config.toml"),
            "[mcp_servers.reverie_bridge]\nenabled=false",
        )
        .unwrap();
        assert!(check_project(tmp.path(), AgentKind::CodexCli).is_err());
    }
}

/// Keep the plugin private to this run. Claude loads every component in a
/// plugin directory, so never reuse an existing directory on resume.
#[cfg(target_os = "macos")]
pub(super) fn attach_monitor(command: &mut CommandSpec, dir: &Path, helper: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let path = helper
        .to_str()
        .filter(|s| !s.contains(['\r', '\n']) && !s.contains("${"))
        .ok_or_else(|| anyhow::anyhow!("Invalid monitor executable path"))?;
    ensure!(
        helper.is_absolute() && helper.is_file(),
        "Missing monitor executable"
    );
    let root = dir.join(format!("mail-{}", uuid::Uuid::new_v4()));
    let manifest = root.join(".claude-plugin");
    std::fs::DirBuilder::new().mode(0o700).create(&root)?;
    std::fs::create_dir(&manifest)?;
    let quoted = path.replace('\'', r#"'"'"'"#);
    let plugin = json!({
        "name":"reverie-mail","version":env!("CARGO_PKG_VERSION"),
        "experimental":{"monitors":[{
            "name":"inbox","description":INBOX_MONITOR_DESCRIPTION,
            "command":format!("exec '{quoted}' --monitor"),"when":"always"
        }]}
    });
    std::fs::write(manifest.join("plugin.json"), serde_json::to_vec(&plugin)?)?;
    command
        .args
        .extend(["--plugin-dir".into(), root.display().to_string()]);
    Ok(())
}
