//! This phone's device links. The same commands the desktop answers, so the
//! shared web app pairs and views the same way: pairing through the shared
//! controller, one viewer per paired computer, and remote terminals. A viewer
//! can accept a paired connection but never serves its own workspace.
mod device;
mod startup;
pub(crate) mod terminal;

pub(crate) use startup::restore;

use device_link::{Error, PairedNode};
use reverie_link::{
    Pairing, PeerSnapshot, SavedRoutes,
    pairing::{Action, Reply},
    previews::PreviewCache,
    terminal::Terminals,
};
use reverie_peer::{Command, PhoneSessions, link::DeviceKind};
use startup::Installed;
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use uuid::Uuid;

pub(crate) struct PhoneLinks {
    pairing: Pairing,
    sessions: PhoneSessions,
    terminals: Terminals,
    routes: SavedRoutes,
}

impl PhoneLinks {
    async fn bind(
        config: device_link::Config,
        routes: SavedRoutes,
        previews: PreviewCache,
    ) -> Result<Self, Error> {
        let runtime = tokio::runtime::Handle::current();
        let (node, links) = PairedNode::start(&runtime, config).await?;
        let (sessions, service) = PhoneSessions::bind(&node, links);
        runtime.spawn(service);
        #[cfg(debug_assertions)]
        runtime.spawn(trace(node.status()));
        Ok(Self {
            pairing: Pairing::new(node, DeviceKind::Phone, previews),
            sessions,
            terminals: Terminals::new(runtime),
            routes,
        })
    }

    /// Dial the saved routes now, then keep them current until the node stops.
    async fn follow_routes(&self) {
        self.routes.follow(self.node()).await;
    }

    fn node(&self) -> &PairedNode {
        self.pairing.node()
    }

    async fn perform(&self, action: Action) -> Result<Reply, Error> {
        self.pairing
            .perform(action, |id| async move {
                let pairing = Uuid::from_bytes(*id.as_bytes());
                self.terminals.remove(pairing);
                tokio::time::timeout(
                    std::time::Duration::from_secs(3),
                    self.sessions.wait_removed(id),
                )
                .await
                .unwrap_or(false)
            })
            .await
    }

    fn running(&self) -> Result<(), String> {
        if self.node().status().stopped() {
            return Err(STOPPED.into());
        }
        Ok(())
    }
}

// Debug builds only: the node's state changes, without addresses or keys,
// so a stalled phone can be diagnosed from logcat or the Xcode console.
#[cfg(debug_assertions)]
async fn trace(mut status: device_link::Status) {
    let mut last = String::new();
    loop {
        let line = {
            let s = status.snapshot();
            format!(
                "phase={:?} listening={} discovering={} connected={} connecting={} waiting={} error={:?}",
                s.attempt.phase,
                s.listening,
                s.discovering,
                s.connected,
                s.trust
                    .grants
                    .iter()
                    .filter(|g| s.is_connecting(g.pairing))
                    .count(),
                s.trust
                    .grants
                    .iter()
                    .filter(|g| s.retry_scheduled(g.pairing))
                    .count(),
                s.last_error
            )
        };
        if line != last {
            println!("[reverie] device link {line}");
            last = line;
        }
        if status.changed().await.is_err() {
            eprintln!("[reverie] device link node stopped");
            return;
        }
    }
}

/// The window's view of remote state. Going to the background invalidates
/// every offer the page holds, so nothing it queued runs after it returns.
#[derive(Default)]
pub(crate) struct Viewers {
    epoch: Mutex<u32>,
}

impl Viewers {
    fn check<R: tauri::Runtime>(
        &self,
        window: &WebviewWindow<R>,
    ) -> Result<MutexGuard<'_, u32>, String> {
        if window.label() != "main" {
            return Err("Use the main window.".into());
        }
        self.epoch
            .lock()
            .map_err(|_| "Device access unavailable.".into())
    }
}

pub(crate) fn suspend(app: &AppHandle) {
    if let Ok(mut epoch) = app.state::<Viewers>().epoch.lock() {
        *epoch = epoch.wrapping_add(1);
        if let Some(links) = app.try_state::<PhoneLinks>() {
            links.terminals.clear();
            links.sessions.suspend();
        }
    }
    let _ = app.emit_to("main", "remote_viewer_suspended", ());
}

/// Back in the foreground: the network may have changed while frozen, and
/// hints from the saved routes lapse after ten minutes.
pub(crate) fn wake(app: &AppHandle) {
    if let Some(links) = app.try_state::<PhoneLinks>() {
        links.node().wake();
    }
}

const STOPPED: &str = "Device links stopped. Close and reopen Reverie to reconnect.";
const UNAVAILABLE: &str = "Could not open saved computers. Try again.";

fn local_name() -> String {
    if cfg!(target_os = "ios") || cfg!(target_os = "android") {
        "This device".into()
    } else {
        "Phone".into()
    }
}

#[tauri::command]
pub(crate) async fn peer_state(window: WebviewWindow) -> Result<PeerSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || snapshot(&window))
        .await
        .map_err(|_| UNAVAILABLE.to_owned())?
}

fn snapshot(window: &WebviewWindow) -> Result<PeerSnapshot, String> {
    let viewer_epoch = *window.state::<Viewers>().check(window)?;
    if let Some(links) = window.try_state::<PhoneLinks>() {
        return Ok(links
            .pairing
            .snapshot(viewer_epoch, local_name(), |id| links.sessions.viewer(id)));
    }
    let installed = window.state::<Installed>();
    Ok(PeerSnapshot::startup(
        viewer_epoch,
        local_name(),
        installed.checking(),
        installed.failure(),
    ))
}

#[tauri::command]
pub(crate) async fn peer_reload(
    window: WebviewWindow,
    viewers: State<'_, Viewers>,
) -> Result<(), String> {
    drop(viewers.check(&window)?);
    if let Some(links) = window.try_state::<PhoneLinks>() {
        links.running()?;
    }
    startup::retry(window.app_handle())
        .await
        .map_err(|_| UNAVAILABLE.into())
}

#[tauri::command]
pub(crate) async fn peer_reset_pairings(
    window: WebviewWindow,
    viewers: State<'_, Viewers>,
    token: Uuid,
) -> Result<(), String> {
    drop(viewers.check(&window)?);
    startup::reset(window.app_handle(), token)
        .await
        .map_err(|_| UNAVAILABLE.into())
}

#[tauri::command]
pub(crate) async fn peer_retry(
    window: WebviewWindow,
    viewers: State<'_, Viewers>,
    id: Uuid,
) -> Result<(), String> {
    drop(viewers.check(&window)?);
    let links = window.try_state::<PhoneLinks>().ok_or(UNAVAILABLE)?;
    links.running()?;
    links.pairing.retry(id).await.map_err(str::to_owned)
}

#[tauri::command]
pub(crate) fn peer_command(
    window: WebviewWindow,
    viewers: State<'_, Viewers>,
    viewer_epoch: u32,
    request: Command,
) -> Result<(), String> {
    // Held through submission, so a suspend can't slip in between the check
    // and the queue.
    let epoch = viewers.check(&window)?;
    if *epoch != viewer_epoch {
        return Err("Remote control was released.".into());
    }
    let links = window.try_state::<PhoneLinks>().ok_or(UNAVAILABLE)?;
    links.running()?;
    let result = links.sessions.command(request).map_err(str::to_owned);
    drop(epoch);
    result
}

#[tauri::command]
pub(crate) async fn device_link_action(
    window: WebviewWindow,
    viewers: State<'_, Viewers>,
    request: Action,
) -> Result<Reply, String> {
    drop(viewers.check(&window)?);
    if window.try_state::<PhoneLinks>().is_none() {
        let installed = window.state::<Installed>();
        match request {
            Action::Status if installed.checking() => return Ok(Reply::Checking),
            Action::Status if installed.idle() => return Ok(Reply::idle()),
            Action::Join { .. } => startup::prepare(window.app_handle())
                .await
                .map_err(|_| "Could not open saved computers.")?,
            _ => return Err("Device links are unavailable.".into()),
        }
    }
    let links = window
        .try_state::<PhoneLinks>()
        .ok_or("Device links are not enabled.")?;
    links.running()?;
    links
        .perform(request)
        .await
        .map_err(|error| reverie_link::pairing::message(error).to_owned())
}

pub(crate) fn network_changed(app: AppHandle) {
    #[cfg(debug_assertions)]
    eprintln!("[reverie] device link network changed");
    if let Some(links) = app.try_state::<PhoneLinks>() {
        links.node().network_notifier()();
    }
}
