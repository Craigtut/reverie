//! Resolve a Windows agent to an executable plus an optional Node entrypoint.
//! User prompts and paths are ordinary argv data, never cmd.exe source.
use std::ffi::OsStr;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// Noninteractive CLI calls from the desktop must not allocate a console.
/// Interactive sessions have their own ConPTY launch path.
pub(crate) fn background_command(path: &Path) -> Result<Command> {
    let (program, entrypoint) = executable(path)?;
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW).args(entrypoint);
    Ok(command)
}

// ConPTY can publish the full program path before the agent sets an OSC
// title. Never persist that path or send it to a paired viewer as a label.
pub(super) fn is_executable_title(title: &str) -> bool {
    let path = Path::new(title.trim_matches('"'));
    path.is_absolute()
        && path.extension().is_some_and(|ext| {
            ["exe", "com", "cmd"]
                .iter()
                .any(|suffix| ext.eq_ignore_ascii_case(OsStr::new(suffix)))
        })
}

#[test]
fn conpty_program_paths_do_not_replace_session_titles() {
    use super::{AgentKind, derive_session_title};

    let title = |raw: &str| derive_session_title(AgentKind::ClaudeCode, raw, "project");
    for path in [
        r"C:\Users\Example\bin\claude.EXE",
        r#""C:\Program Files\nodejs\node.exe""#,
        r"\\server\tools\agent.cmd",
    ] {
        assert_eq!(title(path), None);
    }
    for task in [
        r"Fix C:\bin\claude.exe",
        "Build agent.exe",
        r"C:\work\notes.md",
    ] {
        assert_eq!(title(task).as_deref(), Some(task));
    }
}

pub(crate) fn executable(path: &Path) -> Result<(PathBuf, Option<PathBuf>)> {
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        find_on_path(path).context("Windows executable not found on PATH")?
    };
    let extension = path
        .extension()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(extension.as_str(), "exe" | "com") {
        return Ok((path, None));
    }
    ensure!(extension == "cmd", "unsupported Windows command wrapper");
    let name = path
        .file_stem()
        .and_then(OsStr::to_str)
        .context("invalid CLI name")?
        .to_ascii_lowercase();
    let package = match name.as_str() {
        "cortex" | "cortex-code" => "@animus-labs/cortex-code",
        "codex" => "@openai/codex",
        "claude" => "@anthropic-ai/claude-code",
        _ => bail!("expected a native Windows agent executable"),
    };

    // npm places global shims beside node_modules and local shims in .bin.
    // Resolve only the known package's declared entrypoint. Never parse,
    // evaluate, or forward the contents of a batch wrapper.
    let dir = path.parent().context("missing npm directory")?;
    let modules = if dir.file_name() == Some(OsStr::new(".bin")) {
        dir.parent().context("missing node_modules")?.to_owned()
    } else {
        dir.join("node_modules")
    };
    let package_dir = modules.join(package);
    let manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(package_dir.join("package.json")).context("missing npm agent manifest")?,
    )?;
    ensure!(manifest["name"] == package, "unexpected npm agent package");
    let bin = &manifest["bin"];
    let relative = Path::new(
        bin.as_str()
            .or_else(|| bin[&name].as_str())
            .context("missing npm agent entrypoint")?,
    );
    ensure!(
        relative
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir)),
        "npm entrypoint must be package-relative"
    );
    let entry = package_dir.join(relative);
    ensure!(entry.is_file(), "npm agent entrypoint is missing");
    match entry.extension().and_then(OsStr::to_str) {
        Some("exe") => Ok((entry, None)),
        Some("js" | "mjs" | "cjs") => {
            let adjacent = dir.join("node.exe");
            let node = if adjacent.is_file() {
                adjacent
            } else {
                find_on_path(Path::new("node.exe")).context("node.exe not found on PATH")?
            };
            Ok((node, Some(entry)))
        }
        _ => bail!("unsupported npm agent entrypoint"),
    }
}

fn find_on_path(program: &Path) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}
