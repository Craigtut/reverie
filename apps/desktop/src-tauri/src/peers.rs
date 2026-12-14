//! The running desktop owns all device connections, including while hidden.
//! The main WebView may manage peers but never receives identity keys.
mod approvals;
mod control;
pub(crate) mod links;
mod vault;

use crate::{
    state::{Shutdown, ShutdownState},
    terminal::{
        host::Owner,
        runtime::{TerminalRuntimeStatus, TerminalSessionRuntime},
    },
};
use reverie_core::{
    peer::{Devices, LaunchGrant, Terminal},
    workspace_service::AgentLaunch,
};
use reverie_peer::{Command, Run};
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Peers {
    state: Mutex<Connections>,
}
#[derive(Default)]
struct Connections {
    viewer_epoch: u32,
    closed: bool,
}

fn local_name() -> String {
    #[cfg(unix)]
    {
        let mut bytes = [0u8; 256];
        // SAFETY: the buffer has the given capacity and is always read within its bounds.
        if unsafe { libc::gethostname(bytes.as_mut_ptr().cast(), bytes.len()) } == 0 {
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            if let Ok(host) = std::str::from_utf8(&bytes[..end]) {
                let name = host.trim_end_matches(".local");
                if !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control) {
                    return name.into();
                }
            }
        }
        "Mac".into()
    }
    #[cfg(windows)]
    {
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".into())
    }
}

// Native notifications can arrive while the WebView is frozen. Invalidate
// its offers and drain unsent actions before asking it to clear the screen.
pub(crate) fn suspend_viewer(app: &AppHandle) {
    if let Some(peers) = app.try_state::<Peers>()
        && let Ok(mut state) = peers.lock()
    {
        state.viewer_epoch = state.viewer_epoch.wrapping_add(1);
        if let Some(links) = app.try_state::<links::DesktopLinks>() {
            links.suspend();
        }
    }
    let _ = app.emit_to("main", "remote_viewer_suspended", ());
}

const UNAVAILABLE: &str =
    "Could not open saved devices. Check access to the system credential store and try again.";

impl Peers {
    fn check_window<R: tauri::Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
        if window.label() != "main" {
            return Err("Use the main window.".into());
        }
        Ok(())
    }
    fn lock(&self) -> Result<MutexGuard<'_, Connections>, String> {
        self.state
            .lock()
            .map_err(|_| "Device access unavailable.".into())
    }
    fn main<R: tauri::Runtime>(
        &self,
        window: &WebviewWindow<R>,
    ) -> Result<MutexGuard<'_, Connections>, String> {
        Self::check_window(window)?;
        self.lock()
    }
    pub fn close(&self) {
        if let Ok(mut state) = self.lock() {
            state.closed = true;
        }
    }
}

#[derive(serde::Serialize)]
pub(crate) struct PeerSnapshot {
    #[serde(rename = "viewerEpoch")]
    viewer_epoch: u32,
    #[serde(flatten)]
    devices: Devices,
    #[serde(rename = "linkStopped")]
    link_stopped: bool,
    #[serde(rename = "loadFailed")]
    load_failed: bool,
    #[serde(rename = "resetToken", skip_serializing_if = "Option::is_none")]
    reset_token: Option<Uuid>,
}

#[tauri::command(async)]
pub(crate) fn peer_state<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    peers: State<'_, Peers>,
) -> Result<PeerSnapshot, String> {
    let state = peers.main(&window)?;
    if let Some(links) = window.try_state::<links::DesktopLinks>() {
        let link_stopped = links.stopped();
        return Ok(PeerSnapshot {
            viewer_epoch: state.viewer_epoch,
            link_stopped,
            devices: if link_stopped {
                Devices::empty(local_name(), None)
            } else {
                links.devices(local_name())
            },
            load_failed: false,
            reset_token: None,
        });
    }
    if let Some(installed) = window.try_state::<links::Installed>() {
        let failure = installed.failure();
        let failed = failure.is_some();
        return Ok(PeerSnapshot {
            viewer_epoch: state.viewer_epoch,
            devices: Devices::empty(local_name(), failure.map(|(message, _)| message)),
            link_stopped: false,
            load_failed: failed,
            reset_token: failure.and_then(|(_, token)| token),
        });
    }
    Err(UNAVAILABLE.into())
}

#[tauri::command]
pub(crate) async fn peer_reload<R: tauri::Runtime>(window: WebviewWindow<R>) -> Result<(), String> {
    Peers::check_window(&window)?;
    window
        .try_state::<links::Installed>()
        .ok_or(UNAVAILABLE)?
        .retry()
        .await
        .map_err(|_| UNAVAILABLE.into())
}

#[tauri::command]
pub(crate) async fn peer_reset_pairings<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    token: Uuid,
) -> Result<(), String> {
    Peers::check_window(&window)?;
    window
        .try_state::<links::Installed>()
        .ok_or(UNAVAILABLE)?
        .reset(token)
        .await
        .map_err(|_| UNAVAILABLE.into())
}

#[tauri::command]
pub(crate) async fn peer_retry(window: WebviewWindow, id: Uuid) -> Result<(), String> {
    Peers::check_window(&window)?;
    let links = window
        .try_state::<links::DesktopLinks>()
        .ok_or(UNAVAILABLE)?;
    crate::crash_log::device_link::command(links.retry(id)).await
}

#[tauri::command]
pub(crate) fn peer_command<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    peers: State<'_, Peers>,
    viewer_epoch: u32,
    request: Command,
) -> Result<(), String> {
    let state = peers.main(&window)?;
    if state.closed || state.viewer_epoch != viewer_epoch {
        return Err("Remote control was released.".into());
    }
    window
        .try_state::<links::DesktopLinks>()
        .ok_or(UNAVAILABLE)?
        .command(request)
        .map_err(str::to_owned)
}

struct DesktopHost {
    app: AppHandle,
    runtime: TerminalSessionRuntime,
}

impl control::RunHost for DesktopHost {
    fn changed(&self) {
        let _ = self.app.emit("session_record_changed", ());
    }
    fn provision_general(&self) -> anyhow::Result<std::path::PathBuf> {
        // Leave the CLI's folder trust decision to the interactive session.
        crate::commands::provision_general_workspace(&self.app).map_err(anyhow::Error::msg)
    }
    fn lifecycle(&self) -> &Mutex<()> {
        &self.runtime.lifecycle
    }
    fn available(&self) -> bool {
        !self.app.state::<Owner>().quitting()
            && self.app.state::<ShutdownState>().get() == Shutdown::Open
    }
    fn live(&self, session: Uuid, terminal: Uuid) -> bool {
        self.runtime
            .is_current_terminal_for_session(Some(session), terminal)
            && self.runtime.has_live_session(session)
    }
    fn ready_to_resume(&self, id: Uuid) -> bool {
        !self.runtime.has_live_session(id) && self.runtime.require_resolved(id).is_ok()
    }
    fn question(
        &self,
        grant: &LaunchGrant,
        session: &reverie_core::Session,
        run: Run,
    ) -> Option<reverie_peer::Approval> {
        DesktopHost::question(self, grant, session, run)
    }
    fn answer(&self, session: &reverie_core::Session, allow: bool) -> bool {
        DesktopHost::answer(self, session, allow)
    }
    fn link_attach(
        &self,
        request: reverie_core::peer::link::Attach<'_>,
    ) -> Result<Box<dyn reverie_core::peer::Terminal>, device_link::Error> {
        Ok(Box::new(self.runtime.attach_link(request)?))
    }
    fn runs(&self) -> Vec<Run> {
        self.runtime
            .list_sessions()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|r| {
                let session_id = r.session_id?;
                (r.status == TerminalRuntimeStatus::Running
                    && self
                        .runtime
                        .is_current_terminal_for_session(Some(session_id), r.terminal_id))
                .then_some(Run {
                    session_id,
                    terminal_id: r.terminal_id,
                })
            })
            .collect()
    }
    fn start(&self, session: Uuid, terminal: Uuid, launch: AgentLaunch) -> bool {
        if let Some(resume) = &launch.claude_resume
            && crate::commands::ensure_claude_transcript_for_resume(&resume.cwd, &resume.session_id)
                .is_err()
        {
            return false;
        }
        let started = crate::commands::install_launch(
            self.app.clone(),
            Some(session),
            terminal,
            launch.spec,
            Some(launch.agent_kind),
            launch.injected_native_id,
            None,
        )
        .is_ok();
        let _ = self.app.emit("session_record_changed", ());
        started
    }
    fn stop(&self, terminal: Uuid) -> bool {
        let stopped = self.runtime.terminate_session(terminal).is_ok();
        let _ = self.app.emit("session_record_changed", ());
        stopped
    }
}

impl Terminal for crate::terminal::runtime::RemoteTerminal {
    fn link_accept(
        &mut self,
        generation: u32,
        action: reverie_peer::terminal::TerminalAction,
        queue: &reverie_core::peer::link::TerminalPermit<'_>,
    ) -> Result<reverie_core::peer::link::HostReply, device_link::Error> {
        self.accept_link_action(generation, action, queue)
    }

    fn drain(&mut self) -> anyhow::Result<Vec<Vec<u8>>> {
        crate::terminal::runtime::RemoteTerminal::drain(self)
    }
}
