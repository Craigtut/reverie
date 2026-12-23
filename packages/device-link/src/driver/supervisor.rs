//! Serializes bind, stop and replacement. Dropping a waiter cannot detach
//! a half-bound endpoint or a task still using a native handle.
use iroh::Endpoint;
use std::{
    net::SocketAddr,
    sync::{Arc, RwLock},
    time::Duration,
};
use tokio::{
    runtime::Handle,
    sync::{Notify, mpsc, oneshot, watch},
    task::{JoinHandle, JoinSet},
    time::{Instant, interval},
};
use tokio_util::sync::CancellationToken;

use super::{
    Error, Result,
    budget::{Budget, COOLDOWN, DEADLINE, HANDSHAKES},
    factory::{self, Factory, Identity},
    gate::Epoch,
    policy::{Network, Protocols, Registration},
    screen::{Attempt, Dial, DialResult, Screen},
    session::Candidate,
};
use crate::{IdentitySource, PeerId};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone)]
pub(crate) struct Binding {
    pub(crate) generation: u64,
    pub(crate) routes: Vec<SocketAddr>,
}

enum Command {
    Configure(Registration, oneshot::Sender<Result<()>>),
    #[cfg(test)]
    Replace(oneshot::Sender<Result<()>>),
    Dial(Attempt),
}

pub(crate) struct Driver {
    #[cfg(test)]
    pub(super) bind_attempts: Arc<AtomicUsize>,
    commands: mpsc::Sender<Command>,
    binding: watch::Receiver<Option<Binding>>,
    #[cfg(test)]
    pub(super) budget: Budget,
    refresh: Arc<Notify>,
    stop: CancellationToken,
    worker: JoinHandle<Result<()>>,
    outcome: Option<Result<()>>,
}

impl Driver {
    pub(crate) fn start(
        runtime: &Handle,
        source: Arc<dyn IdentitySource>,
        expected: PeerId,
        protocols: Protocols,
        network: Network,
    ) -> (Self, mpsc::Receiver<Candidate>) {
        let factory = Factory {
            protocols,
            network,
            #[cfg(test)]
            group: factory::GROUP,
            #[cfg(test)]
            port: 0,
            #[cfg(test)]
            tickets: 0,
        };
        let (commands, inbox) = mpsc::channel(HANDSHAKES);
        let (publish, binding) = watch::channel(None);
        let (incoming, receiver) = mpsc::channel(HANDSHAKES);
        let stop = CancellationToken::new();
        let refresh = Arc::new(Notify::new());
        let budget = Budget::default();
        #[cfg(test)]
        let bind_attempts = Arc::new(AtomicUsize::new(0));
        let owner = Owner {
            #[cfg(test)]
            bind_attempts: bind_attempts.clone(),
            source,
            expected,
            factory,
            publish,
            incoming,
            inbox,
            refresh: refresh.clone(),
            stop: stop.clone(),
            budget: budget.clone(),
            generation: 0,
            last_replace: None,
            identity: None,
        };
        let worker = runtime.spawn(owner.run());
        (
            Self {
                #[cfg(test)]
                bind_attempts,
                commands,
                binding,
                refresh,
                stop,
                worker,
                #[cfg(test)]
                budget,
                outcome: None,
            },
            receiver,
        )
    }

    // Coalesce wake and path notifications independently of the dial queue.
    pub(crate) fn refresh_network(&self) {
        if self.binding.borrow().is_some() {
            self.refresh.notify_one();
        }
    }

    pub(crate) fn stop(&self) {
        self.stop.cancel();
    }

    pub(crate) fn addresses(&self) -> watch::Receiver<Option<Binding>> {
        self.binding.clone()
    }

    pub(crate) fn binding(&self) -> Option<Binding> {
        self.binding.borrow().clone()
    }

    #[cfg(test)]
    pub(crate) fn counts(&self) -> super::budget::Counts {
        self.budget.snapshot()
    }

    async fn command(
        &self,
        command: impl FnOnce(oneshot::Sender<Result<()>>) -> Command,
    ) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.commands
            .try_send(command(tx))
            .map_err(|_| Error::Deferred)?;
        rx.await.map_err(|_| Error::Retired)?
    }

    pub(crate) async fn configure(&self, registration: Registration) -> Result<()> {
        self.command(|reply| Command::Configure(registration, reply))
            .await
    }

    #[cfg(test)]
    pub(crate) async fn replace(&self) -> Result<()> {
        self.command(Command::Replace).await
    }

    pub(crate) async fn dial(&self, dial: Dial) -> DialResult {
        let id = dial.id;
        let (reply, done) = oneshot::channel();
        let until = Instant::now() + DEADLINE;
        let cancel = dial.cancelled.clone();
        let result = if self
            .commands
            .try_send(Command::Dial(Attempt { dial, until, reply }))
            .is_err()
        {
            Err(Error::Deferred)
        } else {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => Err(Error::Cancelled),
                _ = tokio::time::sleep_until(until) => Err(Error::Timeout),
                result = done => result.unwrap_or(Err(Error::Retired)),
            }
        };
        DialResult { id, result }
    }

    pub(crate) async fn shutdown(&mut self) -> Result<()> {
        if let Some(result) = self.outcome {
            return result;
        }
        self.stop.cancel();
        let result = (&mut self.worker).await.unwrap_or(Err(Error::Cleanup));
        self.outcome = Some(result);
        result
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

struct Running {
    endpoint: Endpoint,
    screen: Screen,
    tasks: JoinSet<()>,
}

impl Running {
    async fn close(mut self) -> Result<Vec<SocketAddr>> {
        self.screen.epoch.retire();
        self.screen.stop.cancel();
        let mut failed = false;
        while let Some(result) = self.tasks.join_next().await {
            failed |= result.is_err();
        }
        let addresses = factory::retire(self.endpoint).await?;
        self.screen.budget.reset_mappings();
        if failed {
            Err(Error::Cleanup)
        } else {
            Ok(addresses)
        }
    }
}

struct Owner {
    #[cfg(test)]
    bind_attempts: Arc<AtomicUsize>,
    source: Arc<dyn IdentitySource>,
    expected: PeerId,
    factory: Factory,
    publish: watch::Sender<Option<Binding>>,
    incoming: mpsc::Sender<Candidate>,
    inbox: mpsc::Receiver<Command>,
    refresh: Arc<Notify>,
    stop: CancellationToken,
    budget: Budget,
    generation: u64,
    last_replace: Option<Instant>,
    identity: Option<Identity>,
}

impl Owner {
    async fn bind(
        &mut self,
        registration: Registration,
        preferred: Option<&[SocketAddr]>,
        opening: Option<&oneshot::Sender<Result<()>>>,
    ) -> Result<Running> {
        if self.identity.is_none() {
            self.identity = Some(Identity::load(self.source.clone(), self.expected).await?);
        }
        let cancelled =
            || self.stop.is_cancelled() || opening.is_some_and(oneshot::Sender::is_closed);
        if cancelled() {
            return Err(Error::Cancelled);
        }
        #[cfg(test)]
        self.bind_attempts.fetch_add(1, Ordering::SeqCst);
        let endpoint = self
            .factory
            .bind(self.identity.as_ref().unwrap(), preferred)
            .await?;
        if cancelled() {
            factory::retire(endpoint).await?;
            return Err(Error::Cancelled);
        }
        let screen = Screen {
            local: self.expected,
            protocols: self.factory.protocols.clone(),
            network: self.factory.network,
            registration: Arc::new(RwLock::new(registration)),
            budget: self.budget.clone(),
            epoch: Epoch::default(),
            stop: self.stop.child_token(),
            incoming: self.incoming.clone(),
        };
        self.generation += 1;
        self.publish_routes(&endpoint);
        Ok(Running {
            endpoint,
            screen,
            tasks: JoinSet::new(),
        })
    }

    fn publish_routes(&self, endpoint: &Endpoint) {
        let routes = endpoint
            .addr()
            .ip_addrs()
            .filter_map(|addr| self.factory.network.route(*addr).ok())
            .take(16)
            .collect();
        let current = Binding {
            generation: self.generation,
            routes,
        };
        self.publish.send_if_modified(|old| {
            if old
                .as_ref()
                .is_some_and(|v| v.generation == current.generation && v.routes == current.routes)
            {
                return false;
            }
            *old = Some(current);
            true
        });
    }

    async fn retire(&self, state: &mut Option<Running>) -> Result<Vec<SocketAddr>> {
        self.publish.send_replace(None);
        match state.take() {
            Some(run) => run.close().await,
            None => Ok(Vec::new()),
        }
    }

    async fn replace(&mut self, state: &mut Option<Running>) -> Result<()> {
        let run = state.as_ref().ok_or(Error::Offline)?;
        if self.budget.snapshot().active > 0
            && self.last_replace.is_some_and(|at| at.elapsed() < COOLDOWN)
        {
            return Err(Error::Deferred);
        }
        let registration = run.screen.registration.read().unwrap().clone();
        let addresses = self.retire(state).await?;
        self.last_replace = Some(Instant::now());
        *state = Some(self.bind(registration, Some(&addresses), None).await?);
        Ok(())
    }

    async fn configure(
        &mut self,
        state: &mut Option<Running>,
        registry: Registration,
        reply: &oneshot::Sender<Result<()>>,
    ) -> Result<()> {
        if !registry.active() {
            self.retire(state).await?;
            self.identity = None;
        } else if let Some(run) = state {
            *run.screen.registration.write().unwrap() = registry;
        } else {
            *state = Some(self.bind(registry, None, Some(reply)).await?);
        }
        Ok(())
    }

    async fn run(mut self) -> Result<()> {
        let mut state: Option<Running> = None;
        let mut tick = interval(Duration::from_millis(250));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let command = if let Some(run) = &mut state {
                tokio::select! {
                    _ = self.stop.cancelled() => break,
                    _ = self.incoming.closed() => break,
                    result = run.tasks.join_next(), if !run.tasks.is_empty() => {
                        if matches!(result, Some(Err(_))) {
                            self.retire(&mut state).await?;
                            return Err(Error::Cleanup);
                        }
                        continue;
                    }
                    _ = self.refresh.notified() => {
                        // This only queues a network check in Iroh. Bound the
                        // wait so a full native mailbox cannot stall shutdown.
                        let _ = tokio::time::timeout(
                            Duration::from_millis(250), run.endpoint.network_change()
                        ).await;
                        continue;
                    }
                    _ = tick.tick() => {
                        self.publish_routes(&run.endpoint);
                        if self.budget.replacement_due() {
                            match self.replace(&mut state).await {
                                Ok(()) | Err(Error::Deferred) => {}
                                Err(error) => return Err(error),
                            }
                        }
                        continue;
                    }
                    attempt = run.endpoint.accept() => {
                        let Some(attempt) = attempt else { break };
                        run.screen.incoming(attempt, &mut run.tasks);
                        continue;
                    }
                    command = self.inbox.recv() => command,
                }
            } else {
                tokio::select! {
                    _ = self.stop.cancelled() => break,
                    _ = self.incoming.closed() => break,
                    command = self.inbox.recv() => command,
                }
            };
            let Some(command) = command else { break };
            match command {
                Command::Dial(dial) => match &mut state {
                    Some(run) => run.screen.dial(&run.endpoint, dial, &mut run.tasks),
                    None => {
                        let _ = dial.reply.send(Err(Error::Offline));
                    }
                },
                #[cfg(test)]
                Command::Replace(reply) => {
                    let result = self.replace(&mut state).await;
                    let _ = reply.send(result);
                    if result == Err(Error::Cleanup) {
                        return result;
                    }
                }
                Command::Configure(registry, reply) => {
                    let opening = state.is_none() && registry.active();
                    if reply.is_closed() {
                        continue;
                    }
                    let result = self.configure(&mut state, registry, &reply).await;
                    let abandoned = reply.send(result).is_err();
                    if opening && (abandoned || result.is_err()) {
                        self.retire(&mut state).await?;
                        self.identity = None;
                    }
                    if result == Err(Error::Cleanup) {
                        return result;
                    }
                }
            }
        }
        self.retire(&mut state).await?;
        Ok(())
    }
}
