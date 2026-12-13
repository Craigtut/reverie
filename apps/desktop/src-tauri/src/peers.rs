//! The running desktop owns all device connections, including while hidden.
//! The main WebView may manage peers but never receives identity keys.
mod approvals;
mod control;
mod storage;
pub(crate) mod terminal;
mod vault;

use crate::{
    state::{Shutdown, ShutdownState},
    terminal::{
        host::Owner,
        runtime::{TerminalRuntimeStatus, TerminalSessionRuntime},
    },
};
use reverie_core::{
    peer::{Devices, Identity, LaunchGrant, Network, Route},
    workspace_service::AgentLaunch,
};
use reverie_peer::{Command, Run};
use reverie_persistence::SqliteWorkspaceRepository;
use std::sync::{Arc, Mutex, MutexGuard};
use storage::{DeviceFile, Installation, MissingKey};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Peers(Mutex<Connections>);
#[derive(Default)]
struct Connections {
    network: Option<Network>,
    failure: Option<OpenFailure>,
    closed: bool,
}

enum OpenFailure {
    Unavailable,
    MissingKey(MissingKey),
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

impl Connections {
    fn open(&mut self, app: &AppHandle, initiated: bool) -> Result<(), String> {
        if self.network.is_some() || self.closed {
            return Ok(());
        }
        self.failure = None;
        if self.start(app, initiated).is_err() {
            self.failure = Some(OpenFailure::Unavailable);
            return Err(UNAVAILABLE.into());
        }
        Ok(())
    }

    fn start(&mut self, app: &AppHandle, initiated: bool) -> anyhow::Result<()> {
        let owner = app.state::<Owner>();
        let file = DeviceFile::new(&owner.root);
        let (id, private_key, saved) = match file.inspect(initiated, vault::load)? {
            Installation::Idle => return Ok(()),
            Installation::MissingKey(missing) => {
                self.failure = Some(OpenFailure::MissingKey(missing));
                return Ok(());
            }
            Installation::Ready {
                id,
                private_key,
                saved,
            } => (id, private_key, saved),
        };
        let identity = Identity {
            id,
            private_key,
            name: local_name(),
            version: app.package_info().version.to_string(),
            dev: crate::commands::is_dev_channel(app),
        };
        let repo = app
            .state::<Arc<SqliteWorkspaceRepository>>()
            .inner()
            .clone();
        let host = DesktopHost {
            app: app.clone(),
            runtime: app.state::<TerminalSessionRuntime>().inner().clone(),
        };
        let controller =
            control::OwnerControl::new(LaunchGrant::new(&private_key), repo.clone(), host);
        self.network = Some(Network::start(
            identity,
            repo,
            Arc::new(controller),
            Arc::new(file),
            saved,
            app.try_state::<Arc<reverie_core::ConnectionService>>()
                .map(|s| s.inner().clone()),
        )?);
        Ok(())
    }
    fn network(&self) -> Result<&Network, String> {
        self.network
            .as_ref()
            .ok_or_else(|| "Device service unavailable.".into())
    }
}
const UNAVAILABLE: &str =
    "Could not open saved devices. Check access to the system credential store and try again.";

impl Peers {
    fn main(&self, window: &WebviewWindow) -> Result<MutexGuard<'_, Connections>, String> {
        if window.label() != "main" {
            return Err("Use the main window.".into());
        }
        self.0
            .lock()
            .map_err(|_| "Device access unavailable.".into())
    }
    pub fn restore(app: AppHandle) {
        std::thread::spawn(move || {
            let peers = app.state::<Self>();
            if let Ok(mut state) = peers.0.lock() {
                let _ = state.open(&app, false);
            }
        });
    }
    pub fn close(&self) {
        if let Ok(mut state) = self.0.lock() {
            state.closed = true;
            state.network = None;
        }
    }
    fn pair(&self, window: &WebviewWindow, route: Option<Route>) -> Result<(), String> {
        let mut state = self.main(window)?;
        state.open(window.app_handle(), true)?;
        state.network()?.pair(route).map_err(str::to_owned)
    }
}

#[derive(serde::Serialize)]
pub(crate) struct PeerSnapshot {
    #[serde(flatten)]
    devices: Devices,
    #[serde(rename = "loadFailed")]
    load_failed: bool,
    #[serde(rename = "resetToken", skip_serializing_if = "Option::is_none")]
    reset_token: Option<Uuid>,
}

#[tauri::command(async)]
pub(crate) fn peer_state(
    window: WebviewWindow,
    peers: State<'_, Peers>,
) -> Result<PeerSnapshot, String> {
    let state = peers.main(&window)?;
    let (error, reset_token) = match &state.failure {
        Some(OpenFailure::MissingKey(missing)) => (
            Some("Reverie can’t find this computer’s device key."),
            Some(missing.token),
        ),
        Some(OpenFailure::Unavailable) => (Some(UNAVAILABLE), None),
        None => (None, None),
    };
    Ok(PeerSnapshot {
        devices: state
            .network
            .as_ref()
            .map(Network::state)
            .unwrap_or_else(|| Devices::empty(local_name(), error)),
        load_failed: state.failure.is_some(),
        reset_token,
    })
}

#[tauri::command(async)]
pub(crate) fn peer_reload(window: WebviewWindow, peers: State<'_, Peers>) -> Result<(), String> {
    peers.main(&window)?.open(window.app_handle(), false)
}

#[tauri::command(async)]
pub(crate) fn peer_reset_pairings(
    window: WebviewWindow,
    peers: State<'_, Peers>,
    token: Uuid,
) -> Result<(), String> {
    let mut state = peers.main(&window)?;
    if state.closed || state.network.is_some() {
        return Err(UNAVAILABLE.into());
    }
    let Some(OpenFailure::MissingKey(missing)) = &state.failure else {
        return Err(UNAVAILABLE.into());
    };
    let owner = window.state::<Owner>();
    if DeviceFile::new(&owner.root)
        .reset(missing, token, vault::load)
        .is_err()
    {
        // Invalidate the confirmation. A fresh check may restore access.
        state.failure = Some(OpenFailure::Unavailable);
        return Err(UNAVAILABLE.into());
    }
    state.failure = None;
    Ok(())
}

#[tauri::command(async)]
pub(crate) fn peer_invite(window: WebviewWindow, peers: State<'_, Peers>) -> Result<(), String> {
    peers.pair(&window, None)
}

#[tauri::command(async)]
pub(crate) fn peer_connect(
    window: WebviewWindow,
    peers: State<'_, Peers>,
    destination: String,
    windows: bool,
) -> Result<(), String> {
    peers.pair(
        &window,
        Some(Route {
            destination: destination.trim().into(),
            windows,
        }),
    )
}

#[tauri::command]
pub(crate) fn peer_approve(
    window: WebviewWindow,
    peers: State<'_, Peers>,
    code: String,
) -> Result<(), String> {
    peers
        .main(&window)?
        .network()?
        .approve(&code)
        .map_err(str::to_owned)
}

#[tauri::command]
pub(crate) fn peer_cancel(window: WebviewWindow, peers: State<'_, Peers>) -> Result<(), String> {
    peers.main(&window)?.network()?.cancel();
    Ok(())
}

#[tauri::command(async)]
pub(crate) fn peer_remove(
    window: WebviewWindow,
    peers: State<'_, Peers>,
    id: Uuid,
) -> Result<(), String> {
    peers
        .main(&window)?
        .network()?
        .remove(id)
        .map_err(str::to_owned)
}

#[tauri::command]
pub(crate) fn peer_retry(
    window: WebviewWindow,
    peers: State<'_, Peers>,
    id: Uuid,
) -> Result<(), String> {
    peers
        .main(&window)?
        .network()?
        .retry(id)
        .map_err(str::to_owned)
}

#[tauri::command]
pub(crate) fn peer_command(
    window: WebviewWindow,
    peers: State<'_, Peers>,
    request: Command,
) -> Result<(), String> {
    peers
        .main(&window)?
        .network()?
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
    fn attach(
        &self,
        run: Run,
        cols: u16,
        rows: u16,
    ) -> Option<Box<dyn reverie_core::peer::Terminal>> {
        Some(Box::new(self.runtime.remote(run, cols, rows).ok()?))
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
