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
    peer::{Devices, Identity, Inbox, LaunchGrant, Network},
    workspace_service::AgentLaunch,
};
use reverie_peer::{Command, Run};
use reverie_persistence::SqliteWorkspaceRepository;
use std::sync::{Arc, Mutex, MutexGuard};
use storage::{DeviceFile, Installation, MissingKey};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Peers {
    state: Mutex<Connections>,
    // OS key access can wait for a person. Serialize setup without blocking
    // device snapshots, local work or Quit on a credential prompt.
    setup: Mutex<()>,
}
#[derive(Default)]
struct Connections {
    viewer_epoch: u32,
    network: Option<Network>,
    inbox: Option<Inbox>,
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
    fn start(
        &mut self,
        app: &AppHandle,
        file: DeviceFile,
        installation: Installation,
    ) -> anyhow::Result<()> {
        if self.inbox.is_none() && !matches!(installation, Installation::MissingKey(_)) {
            self.inbox = Some(Inbox::bind(crate::commands::is_dev_channel(app))?);
        }
        let (id, private_key, saved) = match installation {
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
            self.inbox
                .take()
                .ok_or_else(|| anyhow::anyhow!("Missing device inbox"))?,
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
    fn suspend_viewer(&mut self) {
        self.viewer_epoch = self.viewer_epoch.wrapping_add(1);
        if let Some(network) = &self.network {
            network.suspend_viewer();
        }
    }

    fn viewer(&self, epoch: u32) -> Result<&Network, String> {
        if self.viewer_epoch != epoch {
            return Err("Remote control was released.".into());
        }
        self.network()
    }

    fn network(&self) -> Result<&Network, String> {
        self.network
            .as_ref()
            .ok_or_else(|| "Device service unavailable.".into())
    }
}
// Native notifications can arrive while the WebView is frozen. Invalidate
// its offers and drain unsent actions before asking it to clear the screen.
pub(crate) fn suspend_viewer(app: &AppHandle) {
    if let Some(peers) = app.try_state::<Peers>()
        && let Ok(mut state) = peers.lock()
    {
        state.suspend_viewer();
    }
    let _ = app.emit_to("main", "remote_viewer_suspended", ());
}

const UNAVAILABLE: &str =
    "Could not open saved devices. Check access to the system credential store and try again.";

impl Peers {
    fn check_window(window: &WebviewWindow) -> Result<(), String> {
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
    fn main(&self, window: &WebviewWindow) -> Result<MutexGuard<'_, Connections>, String> {
        Self::check_window(window)?;
        self.lock()
    }
    fn begin_setup(&self) -> Result<MutexGuard<'_, ()>, String> {
        self.setup
            .try_lock()
            .map_err(|_| "Already checking device credentials.".into())
    }
    fn open(&self, app: &AppHandle, initiated: bool) -> Result<(), String> {
        let _setup = self.begin_setup()?;
        {
            let state = self.lock()?;
            if state.network.is_some() || state.closed {
                return Ok(());
            }
        }
        let file = DeviceFile::new(&app.state::<Owner>().root);
        let installation = file.inspect(initiated, vault::select(&app.config().identifier));
        let mut state = self.lock()?;
        if state.closed {
            return Ok(());
        }
        state.failure = None;
        installation
            .and_then(|data| state.start(app, file, data))
            .map_err(|_| {
                state.inbox = None;
                state.failure = Some(OpenFailure::Unavailable);
                UNAVAILABLE.to_owned()
            })
    }
    pub fn restore(app: AppHandle) {
        std::thread::spawn(move || {
            let peers = app.state::<Self>();
            let _ = peers.open(&app, false);
            // Defer credential access on an empty installation. Hand off the
            // same endpoint and first stream when either side starts pairing.
            loop {
                std::thread::sleep(std::time::Duration::from_millis(300));
                let ready = {
                    let Ok(mut state) = peers.lock() else { return };
                    if state.closed || state.network.is_some() {
                        return;
                    }
                    state.failure.is_none() && state.inbox.as_mut().is_some_and(Inbox::ready)
                };
                if ready {
                    let _ = peers.open(&app, true);
                }
            }
        });
    }
    pub fn close(&self) {
        if let Ok(mut state) = self.lock() {
            state.closed = true;
            state.network = None;
            state.inbox = None;
        }
    }
    fn pair(&self, window: &WebviewWindow, destination: String) -> Result<(), String> {
        Self::check_window(window)?;
        self.open(window.app_handle(), true)?;
        self.lock()?
            .network()?
            .pair(destination)
            .map_err(str::to_owned)
    }
}

#[test]
fn credential_wait_does_not_block_device_state_or_quit() {
    let peers = Peers::default();
    let _prompt = peers.begin_setup().unwrap();
    assert!(peers.begin_setup().is_err());
    assert!(peers.state.try_lock().is_ok());
    peers.close();
    assert!(peers.lock().unwrap().closed);
}

#[derive(serde::Serialize)]
pub(crate) struct PeerSnapshot {
    #[serde(rename = "viewerEpoch")]
    viewer_epoch: u32,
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
        viewer_epoch: state.viewer_epoch,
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
    Peers::check_window(&window)?;
    peers.open(window.app_handle(), false)
}

#[tauri::command(async)]
pub(crate) fn peer_reset_pairings(
    window: WebviewWindow,
    peers: State<'_, Peers>,
    token: Uuid,
) -> Result<(), String> {
    Peers::check_window(&window)?;
    let _setup = peers.begin_setup()?;
    let missing = {
        let mut state = peers.lock()?;
        if state.closed || state.network.is_some() {
            return Err(UNAVAILABLE.into());
        }
        match state.failure.take() {
            Some(OpenFailure::MissingKey(missing)) => missing,
            other => {
                state.failure = other;
                return Err(UNAVAILABLE.into());
            }
        }
    };
    let owner = window.state::<Owner>();
    if DeviceFile::new(&owner.root)
        .reset(&missing, token, vault::select(&window.config().identifier))
        .is_err()
    {
        // Invalidate the confirmation. A fresh check may restore access.
        peers.lock()?.failure = Some(OpenFailure::Unavailable);
        return Err(UNAVAILABLE.into());
    }
    drop(_setup);
    peers.open(window.app_handle(), false)
}

#[tauri::command(async)]
pub(crate) fn peer_connect(
    window: WebviewWindow,
    peers: State<'_, Peers>,
    destination: String,
) -> Result<(), String> {
    peers.pair(&window, destination.trim().into())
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
    viewer_epoch: u32,
    request: Command,
) -> Result<(), String> {
    peers
        .main(&window)?
        .viewer(viewer_epoch)?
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
