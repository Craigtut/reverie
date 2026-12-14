//! Native pairing controller. The WebView only sees an explicit invitation
//! response, an approved display projection and local operation handles.
mod installation;
mod startup;
pub(super) use startup::Installed;
pub(crate) use startup::restore;
#[cfg(any(windows, target_os = "macos"))]
mod network;
mod qr;
mod store;
pub(crate) mod terminal;

use device_link::{
    AttemptId, AttemptProgress, AttemptStatus, Error, Join, Outcome, PairedNode, PairingId, Phase,
    Review, Role,
};
use device_link::{Config, LinkReceiver};
#[cfg(all(test, feature = "device-link-loopback"))]
use device_link::{Discovery, Identity, Network, ReleaseChannel};
use reverie_peer::link::{DeviceKind, Machine};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
#[cfg(all(test, feature = "device-link-loopback"))]
use std::path::Path;
use std::sync::Arc;
use tauri::{Manager, WebviewWindow};
use tokio::sync::Mutex;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Action {
    Host,
    Join { invitation: String },
    Review { operation: Uuid },
    Approve { decision: Uuid },
    Decline { decision: Uuid },
    Cancel { operation: Uuid },
    Progress { operation: Uuid },
    Remove { pairing: Uuid },
    Status,
}

#[derive(Serialize)]
#[serde(
    tag = "result",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Reply {
    Checking,
    Invitation {
        operation: Uuid,
        text: String,
        qr: Vec<String>,
        expires: u64,
    },
    Started {
        operation: Uuid,
    },
    Refreshed,
    Review {
        decision: Uuid,
        name: String,
        kind: &'static str,
        access: &'static str,
        number: String,
        expires: u64,
    },
    Progress {
        attempt: Progress,
    },
    Removed {
        durable: &'static str,
        suspended: bool,
        cleanup_complete: bool,
    },
    Status {
        revision: String,
        operation: Option<Uuid>,
        attempt: Progress,
        grants: Vec<Grant>,
        uncertain: bool,
        cleanup_pending: bool,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Progress {
    phase: &'static str,
    attempt: Option<Uuid>,
    pairing: Option<Uuid>,
    saved: Option<Uuid>,
    peer_confirmed: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Grant {
    name: String,
    kind: &'static str,
    connected: bool,
    version_mismatch: bool,
    attempt: Uuid,
    pairing: Uuid,
    peer_confirmed: bool,
    suspended: bool,
}

impl Grant {
    fn from_saved(
        grant: &device_link::SavedGrant,
        status: &device_link::Snapshot,
    ) -> Result<Self, Error> {
        let (machine, name) = Machine::approved(&grant.binding).map_err(|_| Error::Store)?;
        Ok(Self {
            name: name.to_owned(),
            kind: match machine.kind {
                DeviceKind::Desktop => "desktop",
                DeviceKind::Phone => "phone",
            },
            connected: status.is_connected(grant.pairing) && !grant.suspended,
            version_mismatch: status.version_mismatch(grant.pairing) && !grant.suspended,
            attempt: Uuid::from_bytes(*grant.attempt.as_bytes()),
            pairing: Uuid::from_bytes(*grant.pairing.as_bytes()),
            peer_confirmed: grant.peer_confirmed,
            suspended: grant.suspended,
        })
    }
}

impl From<AttemptStatus> for Progress {
    fn from(value: AttemptStatus) -> Self {
        let phase = match value.phase {
            Phase::Idle => "idle",
            Phase::Open => "open",
            Phase::Claimed => "claimed",
            Phase::Reviewing => "reviewing",
            Phase::Approved => "approved",
            Phase::Saving => "saving",
            Phase::Writing => "writing",
            Phase::Saved => "saved",
            Phase::Uncertain => "uncertain",
            Phase::Done => "done",
            Phase::Cancelled => "cancelled",
            Phase::Failed => "failed",
            Phase::Expired => "expired",
        };
        Self {
            phase,
            attempt: value.attempt.map(|a| Uuid::from_bytes(*a.as_bytes())),
            pairing: value.pairing.map(|p| Uuid::from_bytes(*p.as_bytes())),
            saved: value.saved.map(|p| Uuid::from_bytes(*p.as_bytes())),
            peer_confirmed: value.peer_confirmed,
        }
    }
}

struct LocalAttempt {
    operation: Uuid,
    attempt: AttemptId,
    displayed: Option<(Uuid, Review)>,
}

fn comparison(number: u32) -> String {
    format!("{number:06}")
}

pub(super) struct DesktopLinks {
    terminals: terminal::Terminals,
    node: Arc<PairedNode>,
    routes: Mutex<Option<tokio::task::JoinHandle<()>>>,
    sessions: Option<reverie_core::peer::link::DesktopSessions>,
    actions: Mutex<Actions>,
}

#[derive(Default)]
struct Actions {
    current: Option<LocalAttempt>,
    votes: VecDeque<(Uuid, AttemptProgress)>,
}

impl Actions {
    fn track(&mut self, operation: Uuid, progress: AttemptProgress) -> Reply {
        // Retain only status, never the invitation or review. The durable
        // grant also carries the attempt ID across application restarts.
        self.votes.retain(|(id, _)| *id != operation);
        if self.votes.len() == 16 {
            self.votes.pop_front();
        }
        let attempt = progress.snapshot().into();
        self.votes.push_back((operation, progress));
        Reply::Progress { attempt }
    }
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
        let root = root.to_owned();
        let store = tokio::task::spawn_blocking(move || store::FileStore::open(&root, local))
            .await
            .map_err(|_| Error::Store)?
            .map_err(|_| Error::Store)?;
        Self::start_with_store(identity, machine, name, preface, Arc::new(store)).await
    }

    #[cfg(all(test, feature = "device-link-loopback"))]
    async fn start_with_store(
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
        Self::bind(config).await
    }

    async fn bind(config: Config) -> Result<(Self, LinkReceiver), Error> {
        let (node, links) = PairedNode::start(&tokio::runtime::Handle::current(), config).await?;
        Ok((
            Self {
                node: Arc::new(node),
                routes: Mutex::new(None),
                sessions: None,
                terminals: terminal::Terminals::new(tokio::runtime::Handle::current()),
                actions: Mutex::default(),
            },
            links,
        ))
    }

    // Start only after publication, under the startup binding guard. An
    // unpublished node never spawns a second owner of application work.
    fn follow_routes(&self, routes: installation::SavedRoutes, runtime: &tokio::runtime::Handle) {
        let node = self.node.clone();
        let mut task = self.routes.try_lock().expect("exclusive startup");
        *task = Some(runtime.spawn(async move {
            routes.follow(&node).await;
        }));
    }

    async fn stop_node(&self) -> Result<(), Error> {
        let result = self.node.shutdown().await;
        let mut task = self.routes.lock().await;
        if let Some(worker) = task.as_mut() {
            let finished = worker.await;
            task.take();
            finished.map_err(|_| Error::Cleanup)?;
        }
        result
    }

    pub(super) fn stopped(&self) -> bool {
        self.node.status().stopped()
    }

    async fn perform(&self, action: Action) -> Result<Reply, Error> {
        if self.stopped() {
            return Err(Error::Offline);
        }
        // A removal waits for the trust writer, never for a review response.
        if let Action::Remove { pairing } = action {
            let id = PairingId::from_bytes(*pairing.as_bytes());
            let removal = self.node.remove(id).await?;
            self.terminals.remove(pairing);
            // The node has fenced the grant. Cache and route retirement
            // can still be waiting on a local worker, even for an offline peer.
            let cleared = match &self.sessions {
                Some(sessions) => tokio::time::timeout(
                    std::time::Duration::from_secs(3),
                    sessions.wait_removed(id),
                )
                .await
                .unwrap_or(false),
                None => true,
            };
            return Ok(Reply::Removed {
                durable: match removal.durable {
                    Outcome::Committed => "committed",
                    Outcome::Failed => "failed",
                    Outcome::Unknown => "unknown",
                },
                suspended: removal.suspended,
                cleanup_complete: removal.cleanup.is_ok() && cleared,
            });
        }
        let mut actions = self.actions.try_lock().map_err(|_| Error::Deferred)?;
        if matches!(action, Action::Host | Action::Join { .. })
            && self.node.status().snapshot().trust.uncertain
        {
            return Err(Error::Uncertain);
        }
        let slot = &mut actions.current;
        match action {
            Action::Host => {
                let invitation = self.node.host().await?;
                let Some((text, qr)) = invitation
                    .display(|text| qr::rows(text).map(|rows| (text.to_owned(), rows)))?
                else {
                    self.node.cancel(invitation.attempt).await?;
                    return Err(Error::Limit);
                };
                let operation = Uuid::new_v4();
                *slot = Some(LocalAttempt {
                    operation,
                    attempt: invitation.attempt,
                    displayed: None,
                });
                Ok(Reply::Invitation {
                    operation,
                    text,
                    qr,
                    expires: invitation.expires,
                })
            }
            Action::Join { invitation } => match self.node.join(&invitation).await? {
                Join::RoutesRefreshed(_) => Ok(Reply::Refreshed),
                Join::AttemptStarted(attempt) => {
                    let operation = Uuid::new_v4();
                    *slot = Some(LocalAttempt {
                        operation,
                        attempt,
                        displayed: None,
                    });
                    Ok(Reply::Started { operation })
                }
            },
            Action::Review { operation } => {
                let local = slot
                    .as_mut()
                    .filter(|l| l.operation == operation)
                    .ok_or(Error::Retired)?;
                let (review, progress) = self.node.review_with_progress().await?;
                if review.attempt != local.attempt {
                    return Err(Error::Retired);
                }
                let decision = Uuid::new_v4();
                let kind = match review.enrollment.role {
                    Role::Both => "desktop",
                    Role::Viewer => "phone",
                    Role::AcceptOnly | Role::DialOnly => return Err(Error::Policy),
                };
                let reply = Reply::Review {
                    decision,
                    kind,
                    name: review.enrollment.name.clone(),
                    access: "This device can view workspaces, control eligible terminals and run agents that can change files, including in future projects.",
                    number: comparison(review.number),
                    expires: review.expires,
                };
                local.displayed = Some((decision, review));
                actions.track(operation, progress);
                Ok(reply)
            }
            Action::Approve { decision } | Action::Decline { decision } => {
                let local = slot.as_mut().ok_or(Error::Retired)?;
                let (_, review) = local
                    .displayed
                    .take_if(|(id, _)| *id == decision)
                    .ok_or(Error::Retired)?;
                let progress = if matches!(action, Action::Approve { .. }) {
                    self.node.approve(review).await?
                } else {
                    self.node.decline(review).await?
                };
                Ok(Reply::Progress {
                    attempt: progress.snapshot().into(),
                })
            }
            Action::Cancel { operation } => {
                let local = slot
                    .as_mut()
                    .filter(|l| l.operation == operation)
                    .ok_or(Error::Retired)?;
                local.displayed = None;
                let progress = self.node.cancel(local.attempt).await?;
                Ok(actions.track(operation, progress))
            }
            Action::Progress { operation } => {
                let (_, progress) = actions
                    .votes
                    .iter()
                    .find(|(id, _)| *id == operation)
                    .ok_or(Error::Retired)?;
                Ok(Reply::Progress {
                    attempt: progress.snapshot().into(),
                })
            }
            Action::Status => {
                let snapshot = self.node.status().snapshot();
                if snapshot.attempt.phase != Phase::Reviewing
                    && let Some(local) = slot.as_mut()
                {
                    local.displayed = None;
                }
                let grants = snapshot
                    .trust
                    .grants
                    .iter()
                    .map(|grant| Grant::from_saved(grant, &snapshot))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Reply::Status {
                    revision: snapshot.revision.to_string(),
                    operation: slot
                        .as_ref()
                        .filter(|l| Some(l.attempt) == snapshot.attempt.attempt)
                        .map(|l| l.operation),
                    attempt: snapshot.attempt.into(),
                    grants,
                    uncertain: snapshot.trust.uncertain,
                    cleanup_pending: snapshot.trust.cleanup_pending,
                })
            }
            Action::Remove { .. } => unreachable!(),
        }
    }
}

impl DesktopLinks {
    pub(super) fn devices(&self, name: String) -> reverie_core::peer::Devices {
        match &self.sessions {
            Some(sessions) => sessions.devices(name, &self.node.status().snapshot()),
            None => reverie_core::peer::Devices::empty(name, None),
        }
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
        let snapshot = self.node.status().snapshot();
        let grant = snapshot
            .trust
            .grants
            .iter()
            .find(|g| !g.suspended && *g.pairing.as_bytes() == *id.as_bytes())
            .ok_or("Device unavailable.")?;
        self.node
            .reconnect(grant.peer)
            .await
            .map_err(|_| "Could not reconnect.".to_owned())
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
        links.node.wake();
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
            Action::Status if installed.idle() => {
                return Ok(Reply::Status {
                    revision: "idle".to_owned(),
                    operation: None,
                    grants: vec![],
                    attempt: Progress {
                        phase: "idle",
                        attempt: None,
                        pairing: None,
                        saved: None,
                        peer_confirmed: false,
                    },
                    uncertain: false,
                    cleanup_pending: false,
                });
            }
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
        .map_err(|error| {
            match error {
                Error::Deferred => "Device links are busy. Try again.",
                Error::Retired | Error::Timeout => "This pairing request is no longer current.",
                Error::Store | Error::Uncertain => "Check saved devices before trying again.",
                _ => "Could not complete the device link request.",
            }
            .to_owned()
        })
}

#[cfg(all(test, feature = "device-link-loopback"))]
mod tests;
