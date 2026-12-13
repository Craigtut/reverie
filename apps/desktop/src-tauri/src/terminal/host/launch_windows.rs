//! Windows attaches the job and pseudoconsole at process creation. The first
//! thread remains suspended until the host has durably recorded its identity.
use std::path::Path;

use anyhow::{Result, ensure};
use reverie_core::local_ipc::LocalStream;
use reverie_core::pty::{PtyProcess, windows};
use reverie_core::{TerminalSpawnSpec, terminal::TerminalId};

pub(super) fn verify_peer(stream: &LocalStream, expected: u32) -> Result<()> {
    ensure!(
        expected != 0 && stream.peer_pid()? == expected,
        "unexpected local peer"
    );
    Ok(())
}

pub(super) fn spawn(
    id: TerminalId,
    spec: &TerminalSpawnSpec,
    _directory: &Path,
    record: impl FnOnce(u32, String) -> Result<()>,
) -> Result<PtyProcess> {
    windows::spawn(id, spec, record)
}
