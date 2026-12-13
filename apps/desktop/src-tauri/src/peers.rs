//! The running desktop owns all device connections, including while hidden.
//! The main WebView may manage peers but never receives identity keys.
mod approvals;
mod control;
pub(crate) mod terminal;
mod vault;

use crate::{
    session_files,
    state::{Shutdown, ShutdownState},
    terminal::{
        host::Owner,
        runtime::{TerminalRuntimeStatus, TerminalSessionRuntime},
    },
};
use reverie_core::{
    peer::{Devices, Identity, LaunchGrant, Network, Roster, Route, Saved},
    workspace_service::AgentLaunch,
};
use reverie_peer::{Command, Run};
use reverie_persistence::SqliteWorkspaceRepository;
use std::{
    io,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Peers(Mutex<Connections>);
#[derive(Default)]
struct Connections {
    network: Option<Network>,
    error: Option<&'static str>,
    closed: bool,
}

struct DeviceFile(PathBuf);
impl Roster for DeviceFile {
    fn save(&self, devices: &[Saved]) -> io::Result<()> {
        session_files::replace(&self.0, &serde_json::to_vec(devices)?)
    }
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
    fn open(&mut self, app: &AppHandle, initiated: bool) -> anyhow::Result<()> {
        if self.network.is_some() || self.closed {
            return Ok(());
        }
        let owner = app.state::<Owner>();
        // Keep the roster out of workspace backups and host ticket inventory.
        let file = DeviceFile(owner.root.join("devices.v2"));
        let saved: Vec<Saved> = match session_files::read(&file.0) {
            Ok(reader) => {
                anyhow::ensure!(
                    reader.metadata()?.len() < 1024 * 1024,
                    "Invalid device list"
                );
                serde_json::from_reader(reader)?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e.into()),
        };
        if !initiated && saved.is_empty() {
            return Ok(());
        }
        if !saved.is_empty() {
            anyhow::ensure!(
                owner.root.join("machine.id").is_file(),
                "Missing local identity"
            );
        }
        let id = machine_id(&owner)?;
        let private_key = match vault::load(id)? {
            Some(key) => key,
            None if saved.is_empty() => {
                let key = reverie_peer::wire::generate_key()?;
                vault::save(id, &key)?;
                key
            }
            None => anyhow::bail!("Missing device key"),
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
        self.error = None;
        Ok(())
    }
    fn network(&self) -> Result<&Network, String> {
        self.network
            .as_ref()
            .ok_or_else(|| "Device service unavailable.".into())
    }
}
const UNAVAILABLE: &str = "Could not open saved devices. Check access to the system credential store and restart Reverie.";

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
            if let Ok(mut state) = peers.0.lock()
                && state.open(&app, false).is_err()
            {
                state.error = Some(UNAVAILABLE)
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
        if state.open(window.app_handle(), true).is_err() {
            state.error = Some(UNAVAILABLE);
            return Err(UNAVAILABLE.into());
        }
        state.network()?.pair(route).map_err(str::to_owned)
    }
}

fn machine_id(owner: &Owner) -> io::Result<Uuid> {
    let path = owner.root.join("machine.id");
    match session_files::read(&path) {
        Ok(mut file) => {
            use std::io::Read;
            let mut bytes = [0; 16];
            if file.metadata()?.len() != 16 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            file.read_exact(&mut bytes)?;
            let id = Uuid::from_bytes(bytes);
            if id.is_nil() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(id)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let id = Uuid::new_v4();
            session_files::replace(&path, id.as_bytes())?;
            Ok(id)
        }
        Err(e) => Err(e),
    }
}

#[tauri::command(async)]
pub(crate) fn peer_state(
    window: WebviewWindow,
    peers: State<'_, Peers>,
) -> Result<Devices, String> {
    let state = peers.main(&window)?;
    Ok(state
        .network
        .as_ref()
        .map(Network::state)
        .unwrap_or_else(|| Devices::empty(local_name(), state.error)))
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
