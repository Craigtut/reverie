//! Desktop supervisor for terminal sessions. The independent host owns the
//! PTY, terminal state and stable agent endpoints across desktop restarts.
mod activity;
mod audit;
mod link;
mod recovery;
mod remote;
pub(crate) use remote::RemoteTerminal;

use anyhow::{Context, Result, bail, ensure};
use reverie_core::WorkspaceService;
use reverie_core::agents::derive_session_title;
use reverie_core::domain::{AgentKind, SessionId};
use reverie_core::terminal::{TerminalColor, TerminalId};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter, Manager};

use super::engine::{EngineCommand, EngineEvent, EngineExit};
use super::ghostty::TerminalResizeAnchor;
use super::host;
use super::ingress::Targets;

pub(crate) use activity::{
    backfill_codex_rollout_paths, claude_home_dir, refresh_codex_rollout_path_after_activity,
};
use link::Link;
/// The terminal's default foreground/background. Reverie sources these from the
/// active shell theme and mirrors them into libghostty's embedder color defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalThemeColors {
    pub foreground: TerminalColor,
    pub background: TerminalColor,
}

impl Default for TerminalThemeColors {
    fn default() -> Self {
        // Dark-theme values (the shell's `--text` / `--bg` tokens). The app
        // boots dark, so a terminal spawned before the frontend pushes the
        // active theme via `set_terminal_theme` already looks right.
        Self {
            foreground: TerminalColor {
                r: 0xEF,
                g: 0xE9,
                b: 0xDF,
            },
            background: TerminalColor {
                r: 0x0B,
                g: 0x0A,
                b: 0x09,
            },
        }
    }
}

#[derive(Clone)]
pub struct TerminalSessionRuntime {
    sessions: Arc<Mutex<HashMap<TerminalId, TerminalSessionRecord>>>,
    links: Arc<Mutex<HashMap<TerminalId, Arc<Link>>>>,
    // A lost launch acknowledgement or an unreachable host must fence only
    // the affected session, leaving the rest of the workspace usable.
    uncertain: Arc<Mutex<HashMap<TerminalId, audit::Pending>>>,
    pub(crate) lifecycle: Arc<Mutex<()>>,
    current_terminal_by_session: Arc<Mutex<HashMap<SessionId, TerminalId>>>,
    // The active shell theme's default terminal colors, pushed from the
    // frontend. Applied to each terminal at spawn and re-broadcast on change.
    default_colors: Arc<Mutex<TerminalThemeColors>>,
    // Native window visibility gates frame delivery independently of session
    // selection. The selected session stays protected from the reaper while
    // the window is hidden.
    window_visible: Arc<AtomicBool>,
}

impl Default for TerminalSessionRuntime {
    fn default() -> Self {
        Self {
            sessions: Arc::default(),
            links: Arc::default(),
            lifecycle: Arc::default(),
            uncertain: Arc::default(),
            current_terminal_by_session: Arc::default(),
            default_colors: Arc::new(Mutex::new(TerminalThemeColors::default())),
            window_visible: Arc::new(AtomicBool::new(true)),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSessionRecord {
    pub session_id: Option<SessionId>,
    pub terminal_id: TerminalId,
    pub title: Option<String>,
    pub cols: u16,
    pub rows: u16,
    pub status: TerminalRuntimeStatus,
    pub frames_emitted: usize,
    pub bytes_read: usize,
    pub last_exit_success: Option<bool>,
    // Reaper bookkeeping (not serialized to the frontend; `Instant` is not a
    // wall clock anyway). `last_output_at` is when the PTY last produced bytes;
    // `last_active_at` is when the user last sent input. The idle-session reaper
    // uses these to avoid reaping a session that is producing output or that the
    // user just interacted with, and as an idle-time fallback for CLIs with no
    // activity-hook integration.
    #[serde(skip)]
    pub last_output_at: Instant,
    #[serde(skip)]
    pub last_active_at: Instant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalRuntimeStatus {
    Running,
    Exited,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TerminalStreamStarted {
    label: &'static str,
    session_id: Option<SessionId>,
    terminal_id: TerminalId,
    cols: u16,
    rows: u16,
    target_frames: Option<usize>,
}

/// Emitted when a session's normalized OSC title changes, so the frontend can
/// update the session's live label without refetching the whole snapshot.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TerminalTitleChangedEvent {
    session_id: SessionId,
    terminal_id: TerminalId,
    title: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TerminalExitEvent {
    label: &'static str,
    session_id: Option<SessionId>,
    terminal_id: TerminalId,
    frames_emitted: usize,
    chunks_read: usize,
    bytes_read: usize,
    rust_elapsed_ms: f64,
    total_emit_ms: f64,
    avg_emit_ms: f64,
    max_emit_ms: f64,
    child_success: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TerminalFailedEvent {
    session_id: Option<SessionId>,
    terminal_id: Option<TerminalId>,
    message: String,
}

impl TerminalSessionRuntime {
    /// The active theme's default terminal colors (dark until the frontend
    /// pushes the live theme). Read at spawn so default-colored cells match the
    /// shell.
    pub fn default_colors(&self) -> TerminalThemeColors {
        self.default_colors
            .lock()
            .map(|colors| *colors)
            .unwrap_or_default()
    }

    pub fn set_theme_colors(&self, foreground: TerminalColor, background: TerminalColor) {
        *self.default_colors.lock().unwrap() = TerminalThemeColors {
            foreground,
            background,
        };
        self.broadcast(EngineCommand::SetDefaultColors {
            foreground,
            background,
        });
    }
    fn broadcast(&self, command: EngineCommand) {
        let links: Vec<_> = self.links.lock().unwrap().values().cloned().collect();
        for link in links {
            let _ = link.send(command.clone());
        }
    }
    pub fn attach(&self, id: TerminalId, channel: Channel<InvokeResponseBody>) -> Result<()> {
        let link = self.link(id)?;
        let mut view = link.view.lock().unwrap();
        view.sink = Some(channel);
        if view.remote_active() {
            view.reclaim(&link, self.window_visible())
        } else {
            link.send(EngineCommand::Reseed)
        }
    }
    pub fn has_live_session(&self, id: SessionId) -> bool {
        self.sessions
            .lock()
            .unwrap()
            .values()
            .any(|r| r.session_id == Some(id) && matches!(r.status, TerminalRuntimeStatus::Running))
    }

    pub fn list_sessions(&self) -> Result<Vec<TerminalSessionRecord>> {
        let mut records = self
            .sessions
            .lock()
            .map_err(|_| anyhow::anyhow!("terminal runtime session map is poisoned"))?
            .values()
            .cloned()
            .collect::<Vec<_>>();
        records.sort_by_key(|record| record.terminal_id);
        Ok(records)
    }

    pub fn write_input(&self, id: TerminalId, input: &[u8]) -> Result<()> {
        if !input.is_empty() {
            self.local_write(id, |request_id| EngineCommand::Input {
                bytes: input.to_vec(),
                request_id,
            })?;
            self.update_record(id, |r| r.last_active_at = Instant::now())?;
        }
        Ok(())
    }
    pub fn paste_text(&self, id: TerminalId, text: String) -> Result<()> {
        if !text.is_empty() {
            self.local_write(id, |request_id| EngineCommand::PasteText {
                text,
                request_id,
            })?;
            self.update_record(id, |r| r.last_active_at = Instant::now())?;
        }
        Ok(())
    }
    pub fn resize_terminal(
        &self,
        id: TerminalId,
        cols: u16,
        rows: u16,
        anchor: Option<TerminalResizeAnchor>,
    ) -> Result<()> {
        ensure!(
            cols > 0 && rows > 0,
            "terminal resize requires non-zero cols and rows"
        );
        let link = self.link(id)?;
        let mut view = link.view.lock().unwrap();
        if !view.remote_active() {
            link.send(EngineCommand::Resize { cols, rows, anchor })?;
        }
        view.local_grid = (cols, rows);
        self.update_record(id, |r| {
            r.cols = cols;
            r.rows = rows
        })
    }
    pub fn read_terminal_rows(
        &self,
        id: TerminalId,
        start_id: u64,
        count: usize,
        generation: u32,
    ) -> Result<Vec<u8>> {
        match self
            .link(id)?
            .request(|request_id| EngineCommand::ReadRows {
                start_id,
                count,
                generation,
                request_id,
            })? {
            EngineEvent::Rows { bytes, .. } => Ok(bytes),
            _ => bail!("unexpected history reply"),
        }
    }
    pub fn set_frontend_active(&self, id: TerminalId, active: bool) -> Result<()> {
        let link = self.link(id)?;
        let mut view = link.view.lock().unwrap();
        view.local_active = active;
        if active && self.window_visible() && view.remote_active() {
            view.reclaim(&link, self.window_visible())?;
        } else if !view.remote_active() {
            link.send(EngineCommand::SetFrontendActive(active))?;
        }
        Ok(())
    }
    pub fn window_visible(&self) -> bool {
        self.window_visible.load(Ordering::SeqCst)
    }
    pub fn set_window_visible(&self, visible: bool) {
        if self.window_visible.swap(visible, Ordering::SeqCst) != visible {
            let links: Vec<_> = self.links.lock().unwrap().values().cloned().collect();
            for link in links {
                let mut view = link.view.lock().unwrap();
                let visible = self.window_visible();
                if visible && view.local_active && view.remote_active() {
                    let _ = view.reclaim(&link, true);
                } else if !view.remote_active() {
                    let _ = link.send(EngineCommand::SetWindowVisible(visible));
                }
            }
        }
    }
    fn link(&self, id: TerminalId) -> Result<Arc<Link>> {
        self.links
            .lock()
            .unwrap()
            .get(&id)
            .cloned()
            .with_context(|| format!("terminal session {id} has no live PTY controller"))
    }
    pub fn terminate_session(&self, id: TerminalId) -> Result<()> {
        self.link(id)?.send(EngineCommand::Stop { force: false })?;
        self.await_exit(&[id])?;
        ensure!(
            !self.uncertain.lock().unwrap().contains_key(&id),
            "Reverie is still verifying the session exit. Try again shortly."
        );
        Ok(())
    }
    fn await_exit(&self, ids: &[TerminalId]) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(4);
        while ids
            .iter()
            .any(|id| self.links.lock().unwrap().contains_key(id))
        {
            ensure!(
                Instant::now() < deadline,
                "A session has not confirmed shutdown. Retry to stop it."
            );
            thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
    pub fn terminate_for_session(&self, session: SessionId) -> Result<()> {
        self.require_resolved(session)?;
        for r in self.list_sessions()? {
            if r.session_id == Some(session) && matches!(r.status, TerminalRuntimeStatus::Running) {
                self.terminate_session(r.terminal_id)?;
            }
        }
        Ok(())
    }
    pub fn shutdown_all(&self) -> Result<()> {
        let ids: Vec<_> = self.links.lock().unwrap().keys().copied().collect();
        self.broadcast(EngineCommand::Stop { force: false });
        self.await_exit(&ids)?;
        ensure!(
            self.unresolved_count() == 0,
            "Reverie is reconnecting to a session. Retry Quit shortly."
        );
        ensure!(
            !self
                .list_sessions()?
                .iter()
                .any(|r| matches!(r.status, TerminalRuntimeStatus::Running)),
            "Could not verify every session stopped"
        );
        Ok(())
    }
    pub(crate) fn is_current_terminal_for_session(
        &self,
        session_id: Option<SessionId>,
        terminal_id: TerminalId,
    ) -> bool {
        let Some(session_id) = session_id else {
            return true;
        };
        let Ok(current) = self.current_terminal_by_session.lock() else {
            return false;
        };
        current.get(&session_id) == Some(&terminal_id)
    }

    fn register_exited(
        &self,
        terminal_id: TerminalId,
        frames_emitted: usize,
        bytes_read: usize,
        child_success: bool,
    ) -> Result<()> {
        self.update_record(terminal_id, |record| {
            record.status = TerminalRuntimeStatus::Exited;
            record.frames_emitted = frames_emitted;
            record.bytes_read = bytes_read;
            record.last_exit_success = Some(child_success);
        })
    }

    fn register_failed(&self, terminal_id: TerminalId) {
        let _ = self.update_record(terminal_id, |record| {
            record.status = TerminalRuntimeStatus::Failed;
            record.last_exit_success = Some(false);
        });
    }

    fn update_record(
        &self,
        terminal_id: TerminalId,
        update: impl FnOnce(&mut TerminalSessionRecord),
    ) -> Result<()> {
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| anyhow::anyhow!("terminal runtime session map is poisoned"))?;
        let record = sessions
            .get_mut(&terminal_id)
            .with_context(|| format!("terminal session {terminal_id} is not registered"))?;
        update(record);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn runtime_rejects_control_commands_for_unknown_terminal() {
        let runtime = TerminalSessionRuntime::default();
        let terminal_id = TerminalId::new_v4();

        let input_error = runtime.write_input(terminal_id, b"hello").unwrap_err();
        let resize_error = runtime
            .resize_terminal(terminal_id, 120, 32, None)
            .unwrap_err();
        let read_rows_error = runtime
            .read_terminal_rows(terminal_id, 0, 10, 1)
            .unwrap_err();
        let terminate_error = runtime.terminate_session(terminal_id).unwrap_err();

        assert!(
            input_error
                .to_string()
                .contains("has no live PTY controller")
        );
        assert!(
            resize_error
                .to_string()
                .contains("has no live PTY controller")
        );
        assert!(
            terminate_error
                .to_string()
                .contains("has no live PTY controller")
        );
        // A history-range request for an unknown terminal fails at the command
        // channel lookup (there is no worker to serve it).
        assert!(
            read_rows_error
                .to_string()
                .contains("has no live PTY controller")
        );
    }

    #[test]
    fn runtime_rejects_zero_sized_resize_before_touching_controller() {
        let runtime = TerminalSessionRuntime::default();
        let terminal_id = TerminalId::new_v4();

        let error = runtime
            .resize_terminal(terminal_id, 0, 32, None)
            .unwrap_err();

        assert!(error.to_string().contains("non-zero cols and rows"));
    }
}
