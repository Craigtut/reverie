use super::{
    AgentAdapter, AgentKind, ApprovalCapability, CommandSpec, CortexSessionMetadata,
    DiscoveryContext, LaunchContext, LaunchPolicy, NativeSessionRef, PermissionMode,
    program_or_default, workspace_sandbox_enabled,
};
use anyhow::{Result, anyhow, bail};
use std::path::Path;

// The 0.7 CLI had only --yolo. Omitting it can auto-approve sandboxed
// commands, and enabling it ignores deny rules. Neither expresses Ask.
// Unknown packaging keeps the explicit flags, never a bare-command retry.
fn installed_version(executable: &Path) -> Option<String> {
    #[cfg(windows)]
    let entry = super::windows::executable(executable).ok()?.1?;
    #[cfg(not(windows))]
    let entry = executable.canonicalize().ok()?;
    // Both npm names point to the same dist/index.js in the package.
    if !entry.ends_with("dist/index.js") {
        return None;
    }
    let manifest = entry.parent()?.parent()?.join("package.json");
    #[derive(serde::Deserialize)]
    struct Package {
        name: String,
        version: String,
    }
    let package: Package = serde_json::from_slice(&std::fs::read(manifest).ok()?).ok()?;
    (package.name == "@animus-labs/cortex-code").then_some(package.version)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CortexAdapter;

impl CortexAdapter {
    fn apply_launch_policy(command: &mut CommandSpec, policy: LaunchPolicy) {
        let mode = match policy.permission.unwrap_or_default() {
            PermissionMode::Ask => "ask",
            PermissionMode::Auto => "auto",
            PermissionMode::Bypass => "bypass",
        };
        command
            .args
            .extend(["--permission-mode".to_owned(), mode.to_owned()]);
        if let Some(sandbox) = policy.sandbox.and_then(workspace_sandbox_enabled) {
            let rung = if sandbox { "workspace" } else { "off" };
            command
                .args
                .extend(["--sandbox".to_owned(), rung.to_owned()]);
        }
    }
}

impl AgentAdapter for CortexAdapter {
    fn incompatibility(&self, executable: &Path) -> Option<String> {
        let version = installed_version(executable)?;
        let mut parts = version.split('.');
        let major = parts.next()?.parse::<u32>().ok()?;
        let minor = parts.next()?.parse::<u32>().ok()?;
        (major == 0 && minor < 8).then(|| format!(
            "Cortex Code {major}.{minor} cannot enforce the selected permissions. Update Cortex Code to 0.8.0 or later."
        ))
    }

    fn kind(&self) -> AgentKind {
        AgentKind::CortexCode
    }

    fn approval_capability(&self) -> ApprovalCapability {
        // Cortex is ours: its permission handler awaits an external decision file
        // before falling back to the TUI prompt. See `cortex-mono` session.ts.
        ApprovalCapability::AnswerFromCard
    }

    fn display_name(&self) -> &'static str {
        "Cortex Code"
    }

    fn executable_candidates(&self) -> &'static [&'static str] {
        &["cortex", "cortex-code"]
    }

    fn supports_fullscreen_toggle(&self) -> bool {
        true
    }

    fn apply_fullscreen_preference(&self, command: &mut CommandSpec, fullscreen: bool) {
        command.args.push(
            if fullscreen {
                "--fullscreen"
            } else {
                "--inline"
            }
            .to_owned(),
        );
    }

    fn build_new_command(&self, ctx: &LaunchContext) -> Result<CommandSpec> {
        let mut command = CommandSpec::new(program_or_default(ctx, "cortex"), &ctx.cwd);

        Self::apply_launch_policy(&mut command, ctx.launch_policy);

        if let Some(model) = &ctx.model {
            command.args.extend(["--model".to_owned(), model.clone()]);
        }

        Ok(command)
    }

    fn build_resume_command(
        &self,
        ctx: &LaunchContext,
        native: &NativeSessionRef,
    ) -> Result<CommandSpec> {
        if native.kind != AgentKind::CortexCode {
            bail!(
                "cannot resume {} native session with Cortex adapter",
                native.kind.as_str()
            );
        }

        let session_id = native
            .session_id
            .as_deref()
            .ok_or_else(|| anyhow!("Cortex resume requires a native Cortex session id"))?;

        let mut command = CommandSpec::new(program_or_default(ctx, "cortex"), &ctx.cwd)
            .with_args(["--resume", session_id]);

        Self::apply_launch_policy(&mut command, ctx.launch_policy);

        Ok(command)
    }

    fn discover_native_session(&self, ctx: &DiscoveryContext) -> Result<Option<NativeSessionRef>> {
        let Some(cortex_home) = ctx.agent_home.as_ref() else {
            return Ok(None);
        };
        match CortexSessionMetadata::discover_latest_for_cwd(
            cortex_home,
            &ctx.cwd,
            ctx.launched_after_ms,
            &ctx.claimed_native_ids,
        )? {
            Some(discovery) => Ok(Some(
                discovery.metadata.into_native_ref(discovery.metadata_path),
            )),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn detects_legacy_npm_install_and_recognizes_upgrade_without_running_cli() {
        let root = tempfile::tempdir().unwrap();
        let package = root.path().join("node_modules/@animus-labs/cortex-code");
        fs::create_dir_all(package.join("dist")).unwrap();
        let entry = package.join("dist/index.js");
        fs::write(&entry, "throw new Error('unexpected invocation')").unwrap();
        #[cfg(windows)]
        let executable = {
            let shim = root.path().join("cortex.cmd");
            fs::write(&shim, "exit 1").unwrap();
            fs::write(root.path().join("node.exe"), "").unwrap();
            shim
        };
        #[cfg(not(windows))]
        let executable = {
            let bin = root.path().join("cortex");
            std::os::unix::fs::symlink(&entry, &bin).unwrap();
            bin
        };
        let install = |version: &str| {
            let manifest = serde_json::json!({
                "name": "@animus-labs/cortex-code",
                "version": version,
                "bin": {"cortex":"./dist/index.js"}
            });
            fs::write(package.join("package.json"), manifest.to_string()).unwrap();
        };
        install("0.7.0");
        let reason = CortexAdapter.incompatibility(&executable).unwrap();
        assert!(reason.contains("0.8.0 or later"));
        for version in ["0.8.0", "0.9.0", "0.10.0", "1.0.0"] {
            install(version);
            assert_eq!(CortexAdapter.incompatibility(&executable), None);
        }
    }
}
