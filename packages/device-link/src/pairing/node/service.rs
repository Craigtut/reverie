use std::{net::SocketAddr, sync::Arc, time::Duration};

use tokio::{
    runtime::Handle,
    sync::{mpsc, watch},
    task::{JoinHandle, JoinSet},
    time::{interval, sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use super::super::{
    Engine,
    attempt::{self, Attempts, Phase},
    routes::{InvitationRoutes, Routes, Target},
    trust::Trust,
};
use super::{
    Command, Config, Invitation, Join, Removal, Snapshot, Status,
    discovery::DiscoveryTask,
    reconnect::{Outbound, Progress, Reconnect},
};
use crate::{
    Link, Network, Outcome, PairingId,
    driver::{
        Error, Result,
        policy::{Direction, Pairing, Protocols, Registration},
        session::Candidate,
        supervisor::Driver,
    },
    wire::{
        self,
        invite::{Invitation as Offer, LIFETIME},
    },
};

const TASKS: usize = 32;

enum Completion {
    Pair(
        Result<PairingId>,
        Option<(Arc<attempt::Attempt>, InvitationRoutes)>,
    ),
    Link(Result<Box<Link>>, Origin),
}

enum Origin {
    Incoming(Target),
    Outgoing(Outbound),
}

pub(super) struct Service {
    engine: Arc<Engine>,
    driver: Arc<Driver>,
    writer: JoinHandle<()>,
    incoming: mpsc::Receiver<Candidate>,
    links: mpsc::Sender<Link>,
    tasks: JoinSet<Completion>,
    network: Network,
    routes: Routes,
    reports: super::reports::Reports,
    reconnect: Reconnect,
    discovery: DiscoveryTask,
    publish: watch::Sender<Snapshot>,
    error: Option<Error>,
}

impl Service {
    pub(super) async fn new(cfg: Config, links: mpsc::Sender<Link>) -> Result<Self> {
        let protocols = Protocols::new(&cfg.app, cfg.channel, cfg.enrollment.role)?;
        cfg.enrollment.encode()?;
        wire::profile::preface(&cfg.preface)?;
        let local = cfg.identity.peer;
        let (trust, writer) = Trust::open(local, cfg.store).await?;
        let (driver, incoming) = Driver::start(
            &Handle::current(),
            cfg.identity.source,
            local,
            protocols.clone(),
            cfg.network,
        );
        let attempts = Attempts::default();
        let (publish, _) = watch::channel(Snapshot {
            revision: 0,
            route_refresh: 0,
            attempt: *attempts.status().borrow(),
            trust: trust.status().borrow().clone(),
            connected: 0,
            learned: Arc::default(),
            online: Arc::default(),
            connecting: Arc::default(),
            retrying: Arc::default(),
            incompatible: Arc::default(),
            listening: false,
            discovering: false,
            last_error: None,
        });
        let engine = Arc::new(Engine {
            #[cfg(test)]
            drop_message: None,
            local,
            trust,
            protocols,
            attempts,
            profile: cfg.enrollment,
            preface: cfg.preface,
            validators: cfg.validators,
            callbacks: Default::default(),
        });
        Ok(Self {
            engine,
            writer,
            driver: Arc::new(driver),
            incoming,
            links,
            tasks: JoinSet::new(),
            routes: Routes::new(cfg.network),
            reports: super::reports::Reports::new(),
            network: cfg.network,
            reconnect: Reconnect::default(),
            discovery: DiscoveryTask::new(cfg.discovery, cfg.network),
            publish,
            error: None,
        })
    }

    pub(super) fn status(&self) -> Status {
        Status(self.publish.subscribe())
    }

    fn notify(&self) {
        let attempt = *self.engine.attempts.status().borrow();
        let trust = self.engine.trust.status().borrow().clone();
        let listening = self.driver.binding().is_some();
        let connected = self.reconnect.connected();
        let incompatible = self.reconnect.incompatible();
        let mut connecting = Vec::new();
        let mut retrying = Vec::new();
        for grant in trust.grants.iter() {
            match self.reconnect.progress(grant.peer) {
                Some(Progress::Connecting) => connecting.push(grant.pairing),
                Some(Progress::Waiting) => retrying.push(grant.pairing),
                None => {}
            }
        }
        let discovering = self.discovery.active();
        let learned = self.routes.learned();
        self.publish.send_if_modified(|snapshot| {
            if snapshot.attempt.revision == attempt.revision
                && snapshot.trust.sequence == trust.sequence
                && snapshot.learned.as_ref() == &learned
                && snapshot.connecting.as_ref() == connecting.as_slice()
                && snapshot.retrying.as_ref() == retrying.as_slice()
                && snapshot.online.as_ref() == connected.as_slice()
                && snapshot.incompatible.as_ref() == incompatible.as_slice()
                && snapshot.listening == listening
                && snapshot.discovering == discovering
                && snapshot.last_error == self.error
            {
                return false;
            }
            *snapshot = Snapshot {
                revision: snapshot.revision + 1,
                route_refresh: snapshot.route_refresh,
                attempt,
                trust,
                connected: connected.len(),
                learned: Arc::new(learned),
                online: connected.into(),
                connecting: connecting.into(),
                retrying: retrying.into(),
                incompatible: incompatible.into(),
                listening,
                discovering,
                last_error: self.error,
            };
            true
        });
    }

    fn registry(&self, pairing: Pairing) -> Result<Registration> {
        let mut registry = Registration::new(pairing, self.engine.trust.pins())?;
        registry.generation = self.routes.generation.clone();
        Ok(registry)
    }

    pub(super) async fn configure(&mut self) -> Result<()> {
        let pairing = match self.engine.attempts.current() {
            Ok(attempt) if attempt.host == self.engine.local => Pairing::Host,
            Ok(attempt) => Pairing::Join(attempt.host),
            Err(_) => Pairing::Closed,
        };
        self.reconnect.synchronize(
            &self.engine.trust,
            self.engine.local,
            self.engine.protocols.role,
        );
        let registry = self.registry(pairing)?;
        self.driver.configure(registry).await?;
        self.discovery
            .sync(&self.engine, self.driver.binding())
            .await?;
        self.notify();
        Ok(())
    }

    async fn host(&mut self) -> Result<Invitation> {
        if self.engine.protocols.role == crate::Role::Viewer
            || !self.engine.protocols.role.permits(Direction::Accept)
            || self.engine.attempts.current().is_ok()
        {
            return Err(Error::Policy);
        }
        self.driver.configure(self.registry(Pairing::Host)?).await?;
        let routes = timeout(Duration::from_secs(3), async {
            loop {
                if let Some(bound) = self.driver.binding()
                    && !bound.routes.is_empty()
                {
                    return bound.routes.into_iter().take(8).collect();
                }
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .map_err(|_| Error::Route)?;
        let offer = Offer {
            host: self.engine.local,
            attempt: crate::AttemptId(*wire::random()?),
            secret: wire::random()?,
            routes,
            expires: attempt::now()? + LIFETIME,
        };
        offer.encode(&self.engine.protocols, self.network)?;
        let active = self.engine.attempts.open(offer)?;
        self.error = None;
        Ok(Invitation {
            attempt: active.id,
            expires: active.expires,
            source: Arc::downgrade(&active),
            protocols: self.engine.protocols.clone(),
            network: self.network,
        })
    }

    async fn join(&mut self, text: &str) -> Result<Join> {
        let offer = Offer::import(
            text,
            &self.engine.protocols,
            self.network,
            self.engine.local,
            attempt::now()?,
        )?;
        let peer = offer.host;
        if let Ok(target) = self.routes.target(&self.engine.trust, peer) {
            self.routes
                .add(&self.engine.trust, &target, &offer.routes)?;
            self.reconnect.prompt(peer, true)?;
            return Ok(Join::RoutesRefreshed(peer));
        }
        if !self.engine.protocols.role.permits(Direction::Dial) {
            return Err(Error::Policy);
        }
        if self.tasks.len() >= TASKS {
            return Err(Error::Deferred);
        }
        let routes = self.routes.invitation(peer, offer.routes.clone());
        let active = self.engine.attempts.open(offer)?;
        self.error = None;
        if let Err(e) = self.configure().await {
            active.end(Phase::Failed, None);
            return Err(e);
        }
        let id = active.id;
        let engine = self.engine.clone();
        let driver = self.driver.clone();
        self.tasks.spawn(async move {
            let result = match super::join::select(&driver, &active, &routes.addresses).await {
                Ok(session) => engine.pair_for(session, active.clone()).await,
                Err(error) => Err(error),
            };
            if result.is_err() {
                active.end(Phase::Failed, None);
            }
            Completion::Pair(result, Some((active, routes)))
        });
        Ok(Join::AttemptStarted(id))
    }

    async fn remove(&mut self, id: PairingId) -> Result<Removal> {
        let durable = match self.engine.trust.remove(id).await {
            Ok(outcome) => outcome,
            Err(Error::Uncertain) => Outcome::Unknown,
            Err(e) => return Err(e),
        };
        self.routes.forget(id);
        let cleanup = self.configure().await;
        Ok(Removal {
            durable,
            suspended: durable != Outcome::Committed,
            cleanup,
        })
    }

    fn hint(&mut self, target: Target, addresses: &[SocketAddr]) -> Result<()> {
        self.routes.add(&self.engine.trust, &target, addresses)?;
        self.reconnect.prompt(target.peer, false)
    }

    async fn command(&mut self, cmd: Command) -> Result<()> {
        match cmd {
            Command::Host(reply) => {
                if reply.is_closed() {
                    return Ok(());
                }
                let result = self.host().await;
                self.notify();
                if let Err(Ok(invite)) = reply.send(result) {
                    let _ = self.engine.attempts.cancel(invite.attempt);
                }
                self.configure().await?;
            }
            Command::Join(text, reply) => {
                if reply.is_closed() {
                    return Ok(());
                }
                let result = self.join(&text).await;
                let _ = reply.send(result);
            }
            Command::Review(reply) => {
                let _ = reply.send(self.engine.attempts.review_with_progress());
            }
            Command::Decide(review, accept, reply) => {
                let attempts = &self.engine.attempts;
                let result = if accept {
                    attempts.approve(*review)
                } else {
                    attempts.decide(*review, false)
                };
                self.notify();
                let _ = reply.send(result);
            }
            Command::Cancel(id, reply) => {
                let result = self.engine.attempts.cancel(id);
                self.notify();
                let _ = reply.send(result);
            }
            Command::Remove(id, reply) => {
                let _ = reply.send(self.remove(id).await);
            }
            Command::RouteTarget(peer, id, reply) => {
                let result = self
                    .routes
                    .target(&self.engine.trust, peer)
                    .and_then(|target| {
                        (target.pairing == id)
                            .then_some(target)
                            .ok_or(Error::Retired)
                    });
                let _ = reply.send(result);
            }
            Command::Restore(target, saved, reply) => {
                let result = self
                    .routes
                    .restore(&self.engine.trust, &target, saved)
                    .and_then(|_| self.reconnect.prompt(target.peer, false));
                let _ = reply.send(result);
            }
            Command::Refresh(target, addresses, reply) => {
                let _ = reply.send(self.hint(target, &addresses));
            }
            Command::Connect(peer, reply) => {
                let result = self
                    .routes
                    .candidates(&self.engine.trust, peer)
                    .and_then(|routes| {
                        if routes.is_empty() {
                            Err(Error::Route)
                        } else {
                            self.reconnect.prompt(peer, true)
                        }
                    });
                let _ = reply.send(result);
            }
            Command::LastRoute(peer, reply) => {
                let _ = reply.send(self.routes.successful(&self.engine.trust, peer));
            }
            Command::NetworkChange(reply) => {
                self.change_network(Some(reply)).await?;
            }
        }
        Ok(())
    }

    fn request_routes(&self) {
        self.publish.send_modify(|snapshot| {
            snapshot.revision += 1;
            snapshot.route_refresh = snapshot.route_refresh.wrapping_add(1);
        });
    }

    async fn change_network(&mut self, reply: Option<super::Reply<()>>) -> Result<()> {
        self.driver.refresh_network();
        self.routes.change_network();
        self.reports.network_changed();
        self.engine.attempts.network_changed();
        self.reconnect.invalidate();
        self.discovery.reset().await?;
        let result = self.configure().await;
        self.request_routes();
        if let Some(reply) = reply {
            let _ = reply.send(result);
        } else if let Err(error) = result {
            self.error = Some(error);
        }
        Ok(())
    }

    fn incoming(&mut self, candidate: Candidate) {
        if self.tasks.len() >= TASKS {
            return;
        }
        let engine = self.engine.clone();
        match candidate {
            Candidate::Pair(pair) => {
                let Ok(attempt) = engine.attempts.current() else {
                    return;
                };
                self.tasks.spawn(async move {
                    Completion::Pair(engine.pair_for(pair, attempt).await, None)
                });
            }
            Candidate::Link(link) => {
                let Ok(target) = self.routes.target(&engine.trust, link.peer) else {
                    return;
                };
                self.tasks.spawn(async move {
                    Completion::Link(
                        engine.admit(link).await.map(Box::new),
                        Origin::Incoming(target),
                    )
                });
            }
        }
    }

    fn dial(&mut self, mut request: Outbound) {
        let driver = self.driver.clone();
        let engine = self.engine.clone();
        self.tasks.spawn(async move {
            let response = super::join::reconnect(&driver, &request).await;
            request.deferred = matches!(response, Err(Error::Deferred));
            let result = match response {
                Ok(link) => engine.admit(link).await.map(Box::new),
                Err(e) => Err(e),
            };
            Completion::Link(result, Origin::Outgoing(request))
        });
    }

    async fn complete(&mut self, outcome: Completion) -> Result<()> {
        match outcome {
            Completion::Pair(result, routes) => {
                self.configure().await?;
                match (result, routes) {
                    (Ok(id), Some((_, routes))) => {
                        if let Some(peer) = self.routes.paired(&self.engine.trust, id, routes)? {
                            self.reconnect.prompt(peer, true)?;
                        }
                    }
                    (Err(e), Some((attempt, _)))
                        if self.engine.attempts.latest(&attempt)
                            && self.engine.attempts.status().borrow().phase != Phase::Cancelled =>
                    {
                        self.error = Some(e);
                    }
                    _ => {}
                }
            }
            Completion::Link(result, origin) => {
                let target = match &origin {
                    Origin::Incoming(target) => target,
                    Origin::Outgoing(dial) if self.reconnect.finished(dial) => &dial.target,
                    Origin::Outgoing(_) => return Ok(()),
                };
                match result {
                    Ok(mut link) => {
                        link.reserve(|| ())?;
                        if let Origin::Outgoing(dial) = origin
                            && let Some(route) = link.live.observed_route
                        {
                            self.routes
                                .succeeded(&self.engine.trust, &dial.target, route)?;
                        }
                        let context = link.context();
                        let permit = self.links.try_reserve().map_err(|_| Error::Deferred)?;
                        self.reports
                            .start(&mut link, self.network, self.driver.addresses())?;
                        permit.send(*link);
                        self.reconnect.delivered(context);
                        self.error = None;
                    }
                    Err(Error::VersionMismatch) => {
                        if self.routes.check(&self.engine.trust, target).is_ok() {
                            self.reconnect.version_mismatch(target);
                        }
                    }
                    Err(e) if matches!(origin, Origin::Outgoing(_)) => self.error = Some(e),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    async fn tick(&mut self) -> Result<()> {
        let _ = self.engine.attempts.current();
        let bound = self.driver.binding();
        self.discovery.sync(&self.engine, bound).await?;
        while self.tasks.len() < TASKS {
            let Some(next) =
                self.reconnect
                    .due(self.engine.protocols.role, &self.engine.trust, &self.routes)
            else {
                break;
            };
            self.dial(next);
        }
        Ok(())
    }

    pub(super) async fn run(
        &mut self,
        mut commands: mpsc::Receiver<Command>,
        stop: CancellationToken,
        resumed: Arc<tokio::sync::Notify>,
        network: Arc<tokio::sync::Notify>,
    ) -> Result<()> {
        let mut attempts = self.engine.attempts.status();
        let mut trust = self.engine.trust.status();
        let mut tick = interval(Duration::from_millis(200));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _=stop.cancelled()=>break,
                _=self.links.closed()=>break,
                _=tick.tick()=>self.tick().await?,
                _=resumed.notified()=>{
                    self.driver.refresh_network();
                    self.reconnect.wake();
                    self.request_routes();
                },
                _=network.notified()=>self.change_network(None).await?,
                status=attempts.changed()=>{status.map_err(|_|Error::Offline)?; self.configure().await?;}
                status=trust.changed()=>{status.map_err(|_|Error::Store)?;self.configure().await?;}
                report = self.reports.next() => {
                    let report = report?;
                    let context = report.context;
                    if self.reports.current(&report.epoch) && context.try_reserve(||()).is_ok()
                        && let Ok(target)=self.routes.target(&self.engine.trust,context.peer())
                        && target.pairing==context.pairing() {
                        let _=self.routes.report(&self.engine.trust,&target,report.routes);
                    }
                }
                event=self.discovery.next()=>match event{
                    Some((peer,routes))=>{
                        if let Ok(target) = self.routes.target(&self.engine.trust, peer)
                            && self.routes.discovered(&self.engine.trust, &target, &routes).is_ok()
                            && !routes.is_empty()
                        {
                            let _ = self.reconnect.prompt(peer, false);
                        }
                    }
                    None=>self.discovery.failed().await?,
                },
                command=commands.recv()=>match command{Some(cmd)=>self.command(cmd).await?,None=>break},
                candidate=self.incoming.recv()=>match candidate{Some(c)=>self.incoming(c),None=>return Err(Error::Offline)},
                result=self.tasks.join_next(),if !self.tasks.is_empty()=>{
                    let outcome=result.unwrap().map_err(|_|Error::Cleanup)?;
                    if let Err(error)=self.complete(outcome).await{self.error=Some(error);}
                }
            }
            self.notify();
        }
        Ok(())
    }

    pub(super) async fn shutdown(mut self) -> Result<()> {
        self.engine.attempts.network_changed();
        self.driver.stop();
        let mut failed = self.discovery.reset().await.is_err();
        failed |= !self.reports.shutdown().await;
        while let Some(result) = self.tasks.join_next().await {
            failed |= result.is_err();
        }
        let mut driver = Arc::try_unwrap(self.driver).map_err(|_| Error::Cleanup)?;
        let native = driver.shutdown().await;
        self.engine.callbacks.drain().await;
        let attempt = *self.engine.attempts.status().borrow();
        let trust = self.engine.trust.status().borrow().clone();
        drop(self.engine);
        failed |= self.writer.await.is_err();
        let result = if failed { Err(Error::Cleanup) } else { native };
        self.publish.send_modify(|status| {
            status.revision += 1;
            status.attempt = attempt;
            status.trust = trust;
            status.connected = 0;
            status.online = Arc::default();
            status.connecting = Arc::default();
            status.retrying = Arc::default();
            status.incompatible = Arc::default();
            status.listening = false;
            status.discovering = false;
            status.last_error = result.err();
        });
        result
    }
}

#[cfg(test)]
#[tokio::test]
async fn i3_late_pairing_error_does_not_change_the_new_snapshot() {
    use super::{Discovery, tests::Device};
    use crate::{Identity, Role};

    let device = Device::new("guest", Role::DialOnly);
    let host = Identity::disposable().unwrap().peer();
    let (sender, _links) = mpsc::channel(1);
    let mut service = Service::new(device.config(Network::Loopback, Discovery::Off), sender)
        .await
        .unwrap();
    let status = service.status();
    let offer = |n| Offer {
        host,
        attempt: crate::AttemptId([n; 16]),
        secret: wire::random().unwrap(),
        expires: attempt::now().unwrap() + LIFETIME,
        routes: vec!["127.0.0.1:4041".parse().unwrap()],
    };
    let original = offer(1);
    let old_routes = service.routes.invitation(host, original.routes.clone());
    let first = service.engine.attempts.open(original).unwrap();
    service.engine.attempts.cancel(first.id).unwrap();
    let replacement = offer(2);
    let routes = service.routes.invitation(host, replacement.routes.clone());
    let second = service.engine.attempts.open(replacement).unwrap();
    service.configure().await.unwrap();
    let before = status.snapshot();
    service
        .complete(Completion::Pair(
            Err(Error::Offline),
            Some((first, old_routes)),
        ))
        .await
        .unwrap();
    service.notify();
    let current = status.snapshot();
    assert_eq!(current.revision, before.revision);
    assert!(current.last_error.is_none() && current.attempt.attempt == Some(second.id));
    assert_eq!(current.attempt.phase, Phase::Open);

    second.end(Phase::Failed, None);
    service
        .complete(Completion::Pair(
            Err(Error::Offline),
            Some((second, routes)),
        ))
        .await
        .unwrap();
    service.notify();
    assert_eq!(status.snapshot().last_error, Some(Error::Offline));
    service.shutdown().await.unwrap();
}
