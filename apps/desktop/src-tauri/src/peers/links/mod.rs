//! The desktop's device links: the shared pairing controller and viewer
//! terminals over this computer's node, plus the owner and viewer sessions
//! for each admitted link. The WebView only sees an explicit invitation
//! response, an approved display projection and local operation handles.
mod installation;
mod startup;
pub(super) use startup::Installed;
pub(crate) use startup::restore;
#[cfg(any(windows, target_os = "macos"))]
mod network;
pub(crate) mod terminal;

#[cfg(all(test, feature = "device-link-loopback"))]
use device_link::{
    Config, Discovery, Identity, Network, Outcome, PairingId, Phase, ReleaseChannel,
};
use device_link::{Error, LinkReceiver, PairedNode};
#[cfg(all(test, feature = "device-link-loopback"))]
use reverie_link::qr;
#[cfg(all(test, feature = "device-link-loopback"))]
use reverie_link::store;
use reverie_link::{
    Pairing, PeerSnapshot,
    pairing::{Action, Reply},
    previews::PreviewCache,
};
use reverie_peer::link::DeviceKind;
#[cfg(all(test, feature = "device-link-loopback"))]
use reverie_peer::link::Machine;
#[cfg(all(test, feature = "device-link-loopback"))]
use std::path::Path;
use std::sync::Arc;
use tauri::{Manager, WebviewWindow};
use uuid::Uuid;

pub(super) struct DesktopLinks {
    terminals: reverie_link::terminal::Terminals,
    pairing: Arc<Pairing>,
    routes: tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
    sessions: Option<reverie_core::peer::link::DesktopSessions>,
}

impl DesktopLinks {
    // The startup owner will supply the identity, channel and private
    // directory after Gate B. Only disposable test callers exist today.
    #[cfg(all(test, feature = "device-link-loopback"))]
    async fn start(
        root: &Path,
        identity: Identity,
        machine: Machine,
        name: String,
    ) -> Result<(Self, LinkReceiver), Error> {
        Self::start_with_preface(root, identity, machine, name, machine.preface_bytes()).await
    }

    #[cfg(all(test, feature = "device-link-loopback"))]
    async fn start_with_preface(
        root: &Path,
        identity: Identity,
        machine: Machine,
        name: String,
        preface: Vec<u8>,
    ) -> Result<(Self, LinkReceiver), Error> {
        if machine.kind != DeviceKind::Desktop || machine.id.is_nil() {
            return Err(Error::Policy);
        }
        let local = identity.peer();
        let previews = PreviewCache::new(root.to_owned());
        let root = root.to_owned();
        let store = tokio::task::spawn_blocking(move || store::FileStore::open(&root, local))
            .await
            .map_err(|_| Error::Store)?
            .map_err(|_| Error::Store)?;
        Self::start_with_store(previews, identity, machine, name, preface, Arc::new(store)).await
    }

    #[cfg(all(test, feature = "device-link-loopback"))]
    async fn start_with_store(
        previews: PreviewCache,
        identity: Identity,
        machine: Machine,
        name: String,
        preface: Vec<u8>,
        store: Arc<dyn device_link::TrustStore>,
    ) -> Result<(Self, LinkReceiver), Error> {
        let config = Config {
            app: "reverie".into(),
            channel: ReleaseChannel::Development,
            network: Network::Loopback,
            discovery: Discovery::Off,
            identity,
            enrollment: machine.enrollment(name),
            preface,
            validators: Arc::new(machine),
            store,
        };
        Self::bind(config, previews).await
    }

    async fn bind(
        config: device_link::Config,
        previews: PreviewCache,
    ) -> Result<(Self, LinkReceiver), Error> {
        let (node, links) = PairedNode::start(&tokio::runtime::Handle::current(), config).await?;
        Ok((
            Self {
                pairing: Arc::new(Pairing::new(node, DeviceKind::Desktop, previews)),
                routes: tokio::sync::Mutex::new(None),
                sessions: None,
                terminals: reverie_link::terminal::Terminals::new(tokio::runtime::Handle::current()),
            },
            links,
        ))
    }

    // Start only after publication, under the startup binding guard. An
    // unpublished node never spawns a second owner of application work.
    fn follow_routes(&self, routes: reverie_link::SavedRoutes, runtime: &tokio::runtime::Handle) {
        let pairing = self.pairing.clone();
        let mut task = self.routes.try_lock().expect("exclusive startup");
        *task = Some(runtime.spawn(async move {
            routes.follow(pairing.node()).await;
        }));
    }

    async fn stop_node(&self) -> Result<(), Error> {
        let result = self.node().shutdown().await;
        let mut task = self.routes.lock().await;
        if let Some(worker) = task.as_mut() {
            let finished = worker.await;
            task.take();
            finished.map_err(|_| Error::Cleanup)?;
        }
        result
    }

    fn node(&self) -> &PairedNode {
        self.pairing.node()
    }

    pub(super) fn stopped(&self) -> bool {
        self.node().status().stopped()
    }

    async fn perform(&self, action: Action) -> Result<Reply, Error> {
        if self.stopped() {
            return Err(Error::Offline);
        }
        self.pairing
            .perform(action, |id| async move {
                self.terminals.remove(Uuid::from_bytes(*id.as_bytes()));
                // The node has fenced the grant. Cache and route retirement
                // can still be waiting on a local worker, even for an offline peer.
                match &self.sessions {
                    Some(sessions) => tokio::time::timeout(
                        std::time::Duration::from_secs(3),
                        sessions.wait_removed(id),
                    )
                    .await
                    .unwrap_or(false),
                    None => true,
                }
            })
            .await
    }
}

impl DesktopLinks {
    pub(super) fn snapshot(&self, epoch: u32, name: String) -> PeerSnapshot {
        self.pairing
            .snapshot(epoch, name, |id| self.sessions.as_ref()?.viewer(id))
    }

    pub(super) fn suspend(&self) {
        self.terminals.clear();
        if let Some(sessions) = &self.sessions {
            sessions.suspend();
        }
    }

    pub(super) fn command(&self, command: reverie_peer::Command) -> Result<(), &'static str> {
        self.sessions
            .as_ref()
            .ok_or("Device links are unavailable.")?
            .command(command)
    }

    pub(super) async fn retry(&self, id: Uuid) -> Result<(), String> {
        self.pairing.retry(id).await.map_err(str::to_owned)
    }
}

#[cfg(any(windows, target_os = "macos"))]
thread_local! {
    static OBSERVER: std::cell::RefCell<Option<network::Observer>> = const { std::cell::RefCell::new(None) };
}

#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn stop_observing_network() {
    OBSERVER.with(|slot| slot.take());
}

pub(crate) fn wake(app: &tauri::AppHandle) {
    if let Some(links) = app.try_state::<DesktopLinks>() {
        links.node().wake();
    }
}

/// The node runs on its own workers. On exit, wait for native cleanup
/// and for the session service to confirm its workers have stopped.
pub(crate) fn shutdown<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<(), Error> {
    let installed = app.try_state::<Installed>();
    let runtime = installed.as_ref().and_then(|s| s.take_runtime());
    let result = tauri::async_runtime::block_on(async {
        tokio::time::timeout(std::time::Duration::from_secs(8), async {
            if let Some(state) = &installed {
                state.wait_for_binding().await?;
            }
            let Some(links) = app.try_state::<DesktopLinks>() else {
                return Ok(());
            };
            links.suspend();
            let result = links.stop_node().await;
            if let Some(sessions) = &links.sessions {
                sessions.wait_stopped().await?
            }
            result
        })
        .await
        .map_err(|_| Error::Timeout)?
    });
    if let Some(runtime) = runtime {
        runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    }
    result
}

#[tauri::command]
pub(crate) async fn device_link_action<R: tauri::Runtime>(
    window: WebviewWindow<R>,
    request: Action,
) -> Result<Reply, String> {
    super::Peers::check_window(&window)?;
    if window.try_state::<DesktopLinks>().is_none()
        && let Some(installed) = window.try_state::<Installed>()
    {
        match request {
            Action::Status if installed.checking() => return Ok(Reply::Checking),
            Action::Status if installed.idle() => return Ok(Reply::idle()),
            Action::Host | Action::Join { .. } => installed
                .prepare()
                .await
                .map_err(|_| "Could not open saved devices.")?,
            _ => return Err("Device links are unavailable.".into()),
        }
    }
    let links = window
        .try_state::<DesktopLinks>()
        .ok_or("Device links are not enabled.")?;
    crate::crash_log::device_link::command(links.perform(request))
        .await
        .map_err(|error| reverie_link::pairing::message(error).to_owned())
}

#[cfg(all(test, feature = "device-link-loopback"))]
mod tests;
