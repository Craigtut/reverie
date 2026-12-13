//! The Windows payload is the unmodified x64 NSIS installer. The release
//! signer binds its host protocol to the file name in the trusted comment.
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt, path::Path};
use tauri_plugin_updater::Update;

pub(super) fn installed(exe: &Path) -> bool {
    exe.file_name()
        .is_some_and(|name| name == "reverie-desktop.exe")
        && exe.with_file_name("reverie-hosts.lock").is_file()
        && exe.with_file_name("uninstall.exe").is_file()
}

// The NSIS stub itself can be 32-bit. The signed name describes the installed
// payload. Never use a URL or an unsigned field in latest.json for this check.
pub(super) fn inspect(update: &Update, bytes: &[u8]) -> Result<u64> {
    update.verify(bytes)?;
    ensure!(bytes.starts_with(b"MZ"), "Expected a Windows installer.");
    let decoded = STANDARD.decode(update.signature.trim())?;
    let signature = minisign_verify::Signature::decode(std::str::from_utf8(&decoded)?)?;
    let prefix = format!("file:Reverie_{}_x64_host", update.version);
    let protocol = signature
        .trusted_comment()
        .split('\t')
        .find_map(|field| field.strip_prefix(&prefix))
        .and_then(|file| file.strip_suffix("-setup.exe"))
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|version| *version != 0)
        .context("This update is missing its signed Windows session host version.")?;
    Ok(protocol)
}

pub(super) fn check_helpers(root: &Path, exe: &Path) -> Result<()> {
    // The incoming SSH relay exits with the owner, so setup waits for it.
    for helper in ["reverie-bridge-preturn-hook.exe", "reverie-codex-hook.exe"] {
        OpenOptions::new().write(true).share_mode(0).open(exe.with_file_name(helper))
            .with_context(|| format!("Windows cannot replace {helper} yet. Close any session using it or try again later."))?;
    }
    crate::terminal::host::windows_image::prepare_bridge(root, exe)
        .context("Windows cannot replace the messaging bridge yet. Try again later.")
}

pub(super) fn install(update: &Update, bytes: &[u8], relaunch: bool) -> Result<()> {
    // The plugin re-verifies the staged bytes, launches NSIS and exits.
    // Explicit Quit omits /R, even if a compatible update was already staged.
    update
        .clone()
        .restart_after_install(relaunch)
        .install(bytes)?;
    anyhow::bail!("Windows setup returned without exiting Reverie.")
}
