//! The node is a bounded command queue. One service task owns local intent
//! and route updates. Network work and review waits never block this queue.
use std::{net::SocketAddr, sync::Arc};
use tokio::{
    runtime::Handle,
    sync::{Notify, mpsc, oneshot, watch},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::{
    AttemptId, AttemptProgress, AttemptStatus, Enrollment, IdentitySource, Link, Network, Outcome,
    PairingId, PeerId, ReleaseChannel, Review, TrustStatus, TrustStore, Validator,
    driver::{self, Error, Result},
};
mod join;
mod reconnect;
mod reports;
mod service;

pub struct Identity {
    peer: PeerId,
    source: Arc<dyn IdentitySource>,
}

impl Identity {
    pub fn from_source(expected: PeerId, source: Arc<dyn IdentitySource>) -> Self {
        Self {
            peer: expected,
            source,
        }
    }

    /// Resolve a local source on a blocking worker before opening its store.
    /// On bind the driver independently checks the key against this identity.
    pub fn resolve(source: Arc<dyn IdentitySource>) -> Result<Self> {
        let peer = driver::public_id(source.as_ref())?;
        Ok(Self::from_source(peer, source))
    }

    /// For disposable sessions. There is no seed export or persistent fallback.
    pub fn disposable() -> Result<Self> {
        let (peer, source) = driver::disposable()?;
        Ok(Self { peer, source })
    }
    pub fn peer(&self) -> PeerId {
        self.peer
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Discovery {
    #[default]
    Off,
    #[cfg(feature = "discovery")]
    Local,
    #[cfg(all(test, feature = "discovery"))]
    Blocked,
}

pub struct Config {
    pub app: String,
    pub channel: ReleaseChannel,
    pub identity: Identity,
    pub network: Network,
    pub discovery: Discovery,
    pub enrollment: Enrollment,
    pub preface: Vec<u8>,
    pub validators: Arc<dyn Validator>,
    pub store: Arc<dyn TrustStore>,
}

/// Only for an explicit local display or copy action. Never persist this
/// value or pass it through diagnostics, events or status snapshots.
pub struct Invitation {
    pub attempt: AttemptId,
    pub expires: u64,
    source: std::sync::Weak<super::attempt::Attempt>,
    protocols: driver::policy::Protocols,
    network: Network,
}

impl Invitation {
    /// Render the current invitation synchronously. The handle owns no
    /// invitation bytes. A claim, cancellation or expiry ends access.
    /// Clear any UI copy as soon as the attempt leaves the open phase.
    pub fn display<T>(&self, render: impl FnOnce(&str) -> T) -> Result<T> {
        let text = self
            .source
            .upgrade()
            .ok_or(Error::Retired)?
            .display(&self.protocols, self.network)?;
        // Never call application code under the attempt lock.
        Ok(render(&text))
    }
}

pub enum Join {
    AttemptStarted(AttemptId),
    RoutesRefreshed(PeerId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Removal {
    pub durable: Outcome,
    pub suspended: bool,
    pub cleanup: Result<()>,
}

/// A complete snapshot. Neither the invitation nor review data is an event.
#[derive(Clone)]
pub struct Snapshot {
    pub revision: u64,
    /// Changes on wake and after old network targets have been invalidated.
    /// Applications can then resubmit saved addresses as untrusted hints.
    pub route_refresh: u64,
    pub attempt: AttemptStatus,
    pub trust: TrustStatus,
    pub connected: usize,
    pub(super) learned: Arc<std::collections::HashMap<PairingId, LearnedRoutes>>,
    online: Arc<[PairingId]>,
    connecting: Arc<[PairingId]>,
    retrying: Arc<[PairingId]>,
    incompatible: Arc<[PairingId]>,
    pub listening: bool,
    pub discovering: bool,
    pub last_error: Option<Error>,
}

/// Direct observations and peer statements are deliberately distinguishable.
/// Neither can establish trust or authorize a connection.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LearnedRoutes {
    pub successful: Option<SocketAddr>,
    pub reported: Option<Vec<SocketAddr>>,
}

impl Snapshot {
    pub fn learned_routes(&self, id: PairingId) -> Option<&LearnedRoutes> {
        self.learned.get(&id)
    }

    /// Display only. A link can close again before the caller uses it.
    pub fn is_connected(&self, pairing: PairingId) -> bool {
        self.online.contains(&pairing)
    }

    /// Display only, including the initial wait before a dial.
    pub fn is_connecting(&self, pairing: PairingId) -> bool {
        self.connecting.contains(&pairing)
    }

    pub fn retry_scheduled(&self, pairing: PairingId) -> bool {
        self.retrying.contains(&pairing)
    }

    /// Only set on a local application's explicit rejection of a peer version.
    pub fn version_mismatch(&self, pairing: PairingId) -> bool {
        self.incompatible.contains(&pairing)
    }
}

#[derive(Clone)]
pub struct Status(watch::Receiver<Snapshot>);
impl Status {
    /// A stopped service retains a final snapshot for diagnostics only.
    pub fn stopped(&self) -> bool {
        self.0.has_changed().is_err()
    }

    pub fn snapshot(&self) -> Snapshot {
        self.0.borrow().clone()
    }
    pub async fn changed(&mut self) -> Result<Snapshot> {
        self.0.changed().await.map_err(|_| Error::Retired)?;
        Ok(self.0.borrow_and_update().clone())
    }
}

pub struct LinkReceiver(mpsc::Receiver<Link>);

impl LinkReceiver {
    pub async fn recv(&mut self) -> Option<Link> {
        while let Some(link) = self.0.recv().await {
            if link.reserve(|| ()).is_ok() {
                return Some(link);
            }
        }
        None
    }
}

type Reply<T> = oneshot::Sender<Result<T>>;
enum Command {
    Host(Reply<Invitation>),
    Join(Zeroizing<String>, Reply<Join>),
    Review(Reply<(Review, AttemptProgress)>),
    Decide(Box<Review>, bool, Reply<AttemptProgress>),
    Cancel(AttemptId, Reply<AttemptProgress>),
    Remove(PairingId, Reply<Removal>),
    RouteTarget(PeerId, PairingId, Reply<crate::RouteTarget>),
    Restore(crate::RouteTarget, LearnedRoutes, Reply<()>),
    Refresh(crate::RouteTarget, Vec<SocketAddr>, Reply<()>),
    Connect(PeerId, Reply<()>),
    LastRoute(PeerId, Reply<Option<SocketAddr>>),
    NetworkChange(Reply<()>),
}

pub struct PairedNode {
    peer: PeerId,
    commands: mpsc::Sender<Command>,
    wake: Arc<Notify>,
    network: Arc<Notify>,
    status: Status,
    stop: CancellationToken,
    service: tokio::sync::Mutex<ServiceState>,
}

enum ServiceState {
    Running(JoinHandle<Result<()>>),
    Stopped(Result<()>),
}

impl PairedNode {
    pub async fn start(runtime: &Handle, cfg: Config) -> Result<(Self, LinkReceiver)> {
        let peer = cfg.identity.peer;
        let (commands, requests) = mpsc::channel(32);
        let (links, receiver) = mpsc::channel(16);
        let (ready, started) = oneshot::channel();
        let stop = CancellationToken::new();
        let shutdown = stop.clone();
        let wake = Arc::new(Notify::new());
        let resumed = wake.clone();
        let network = Arc::new(Notify::new());
        let changed = network.clone();
        let service = runtime.spawn(async move {
            let mut service = match service::Service::new(cfg, links).await {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready.send(Err(e));
                    return Err(e);
                }
            };
            let initial = service.configure().await;
            let result = if ready.send(initial.map(|_| service.status())).is_ok() && initial.is_ok()
            {
                service.run(requests, shutdown, resumed, changed).await
            } else {
                initial
            };
            service.shutdown().await?;
            result
        });
        let status = match started.await {
            Ok(Ok(status)) => status,
            _ => {
                stop.cancel();
                return Err(service
                    .await
                    .ok()
                    .and_then(Result::err)
                    .unwrap_or(Error::Cleanup));
            }
        };
        Ok((
            Self {
                peer,
                commands,
                wake,
                network,
                status,
                stop,
                service: tokio::sync::Mutex::new(ServiceState::Running(service)),
            },
            LinkReceiver(receiver),
        ))
    }

    pub fn peer(&self) -> PeerId {
        self.peer
    }
    pub fn status(&self) -> Status {
        self.status.clone()
    }

    async fn call<T>(&self, make: impl FnOnce(Reply<T>) -> Command) -> Result<T> {
        let (reply, done) = oneshot::channel();
        self.commands.try_send(make(reply)).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => Error::Deferred,
            mpsc::error::TrySendError::Closed(_) => Error::Retired,
        })?;
        done.await.map_err(|_| Error::Retired)?
    }

    pub async fn host(&self) -> Result<Invitation> {
        self.call(Command::Host).await
    }
    /// Copy bounded input before returning so a display callback can
    /// pass it directly to a second node without extending the borrow.
    pub fn join<'a>(&'a self, text: &str) -> impl Future<Output = Result<Join>> + Send + use<'a> {
        let input =
            (text.len() <= crate::wire::invite::MAX_TEXT).then(|| Zeroizing::new(text.to_owned()));
        async move {
            let input = input.ok_or(Error::Limit)?;
            self.call(|r| Command::Join(input, r)).await
        }
    }
    pub async fn review(&self) -> Result<Review> {
        self.review_with_progress().await.map(|(review, _)| review)
    }
    /// Retain the outcome before presenting a decision, even if the
    /// subsequent approval caller stops waiting for its response.
    pub async fn review_with_progress(&self) -> Result<(Review, AttemptProgress)> {
        self.call(Command::Review).await
    }
    /// Records the local vote. Observe the returned progress for durability.
    pub async fn approve(&self, review: Review) -> Result<AttemptProgress> {
        self.call(|r| Command::Decide(Box::new(review), true, r))
            .await
    }
    pub async fn decline(&self, review: Review) -> Result<AttemptProgress> {
        self.call(|r| Command::Decide(Box::new(review), false, r))
            .await
    }
    /// The store may already have crossed its irreversible boundary. In that
    /// case wait for the actual outcome without blocking other node commands.
    pub async fn cancel(&self, id: AttemptId) -> Result<AttemptProgress> {
        let mut progress = self.call(|r| Command::Cancel(id, r)).await?;
        while progress.snapshot().phase == crate::Phase::Writing {
            progress.changed().await?;
        }
        Ok(progress)
    }
    pub async fn remove(&self, id: PairingId) -> Result<Removal> {
        // Never report a full command queue as a removal result.
        let (reply, done) = oneshot::channel();
        self.commands
            .send(Command::Remove(id, reply))
            .await
            .map_err(|_| Error::Retired)?;
        done.await.map_err(|_| Error::Retired)?
    }
    /// Obtain this before collecting addresses. Removal or a network change
    /// invalidates every outstanding target.
    pub async fn route_target(&self, peer: PeerId, id: PairingId) -> Result<crate::RouteTarget> {
        self.call(|r| Command::RouteTarget(peer, id, r)).await
    }

    /// Supply untrusted routes collected for this target. Hints never change trust.
    pub async fn hint(&self, target: crate::RouteTarget, addresses: &[SocketAddr]) -> Result<()> {
        if addresses.len() > super::routes::MAX_ROUTES {
            return Err(Error::Limit);
        }
        self.call(|r| Command::Refresh(target, addresses.to_vec(), r))
            .await
    }
    /// Restore hints from disk. The observed address is still unverified on
    /// this network. Fresh reports replace older peer assertions.
    pub async fn restore_hints(
        &self,
        target: crate::RouteTarget,
        saved: LearnedRoutes,
    ) -> Result<()> {
        if saved
            .reported
            .as_ref()
            .is_some_and(|r| r.len() > super::routes::MAX_ROUTES)
        {
            return Err(Error::Limit);
        }
        self.call(|r| Command::Restore(target, saved, r)).await
    }
    /// The address of the last successful outgoing connection to this peer
    /// on the current network, for an application to keep across restarts
    /// and return through `hint`. Like any hint it never changes trust.
    pub async fn last_route(&self, peer: PeerId) -> Result<Option<SocketAddr>> {
        self.call(|r| Command::LastRoute(peer, r)).await
    }
    /// Schedule a dial. Only the link receiver reports successful admission.
    pub async fn reconnect(&self, peer: PeerId) -> Result<()> {
        self.call(|r| Command::Connect(peer, r)).await
    }
    /// Coalesce native resume notifications without blocking the UI thread.
    /// A network change is separate and invalidates the previous routes.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// For native callbacks that cannot wait on the node. Coalesce repeated
    /// events without losing them behind a full command queue. A callback
    /// retained after shutdown holds no endpoint, identity or trust state.
    pub fn network_notifier(&self) -> impl Fn() + Send + Sync + 'static {
        let changed = self.network.clone();
        move || changed.notify_one()
    }

    /// Use this form when the caller needs to wait for invalidation.
    pub async fn network_changed(&self) -> Result<()> {
        self.call(Command::NetworkChange).await
    }

    /// Shared application state can await shutdown without taking ownership.
    /// Cancelling a waiter leaves the task available to the next waiter.
    pub async fn shutdown(&self) -> Result<()> {
        self.stop.cancel();
        let mut state = self.service.lock().await;
        let result = match &mut *state {
            ServiceState::Running(task) => task.await.unwrap_or(Err(Error::Cleanup)),
            ServiceState::Stopped(result) => return *result,
        };
        *state = ServiceState::Stopped(result);
        result
    }
}

impl Drop for PairedNode {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
mod discovery;

#[cfg(test)]
mod tests;
