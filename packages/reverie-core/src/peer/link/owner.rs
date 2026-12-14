use super::{
    super::{Controller, Permit, projection},
    agents,
};
use crate::{ConnectionService, WorkspaceRepository};
use device_link::{Channel, Error, Kind, Link, LinkContext};
use reverie_peer::{
    Receipt, Status, Viewer, ViewerSession,
    link::{self, DeviceKind, Machine},
};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::watch,
    task::{JoinSet, spawn_blocking},
    time::{MissedTickBehavior, interval},
};
use uuid::Uuid;

struct Serving(LinkContext, Option<Arc<ViewerSession>>);
impl Drop for Serving {
    fn drop(&mut self) {
        if let Some(view) = &self.1 {
            view.disconnect();
        }
        self.0.disconnect();
    }
}

type OperationKey = (Uuid, Uuid, Uuid);
struct Running<'a>(&'a Mutex<HashSet<OperationKey>>, OperationKey);
impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap().remove(&self.1);
    }
}

pub struct Owner {
    running: Mutex<HashSet<OperationKey>>,
    pub(super) id: Uuid,
    repo: Arc<dyn WorkspaceRepository>,
    controller: Arc<dyn Controller>,
    bridge: Option<Arc<ConnectionService>>,
    pub(super) changes: watch::Sender<u64>,
}

impl Owner {
    pub fn new(
        id: Uuid,
        repo: Arc<dyn WorkspaceRepository>,
        controller: Arc<dyn Controller>,
        bridge: Option<Arc<ConnectionService>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            running: Mutex::default(),
            id,
            repo,
            controller,
            bridge,
            changes: watch::channel(0).0,
        })
    }
    /// Also called for removal while the peer is already offline.
    pub fn removed(&self, peer: Uuid, generation: device_link::PairingId) {
        if let Some(bridge) = &self.bridge {
            bridge.agent_retire_grant(peer, Uuid::from_bytes(*generation.as_bytes()));
        }
    }

    pub fn changed(&self) {
        self.changes.send_modify(|n| *n = n.wrapping_add(1));
    }

    fn snapshot(&self, connection: Uuid) -> Result<Vec<u8>, Error> {
        let snapshot = self
            .repo
            .begin_write()
            .and_then(|_guard| self.repo.load_snapshot())
            .map_err(|_| Error::Store)?;
        let mut view = projection::project(self.id, &snapshot);
        view.control = Some(self.controller.describe(connection, &snapshot));
        link::projection(&view).map_err(|_| Error::Limit)
    }

    // Watch coalesces local invalidations during a slow write. Reconcile
    // availability and other sources without a workspace revision, too.
    async fn push(self: Arc<Self>, link: Arc<Link>) -> Result<(), Error> {
        let mut changed = self.changes.subscribe();
        let connection = Uuid::from_bytes(*link.id().as_bytes());
        let mut stream = link.open(Kind::Projection).await?;
        let mut timer = interval(Duration::from_secs(3));
        timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut last = Vec::new();
        let context = link.context();
        loop {
            tokio::select! {
                _=timer.tick()=>{},
                r=changed.changed()=>r.map_err(|_|Error::Offline)?,
            }
            let owner = self.clone();
            let current = context.clone();
            let bytes = spawn_blocking(move || {
                current.try_reserve(|| ())?;
                owner.snapshot(connection)
            })
            .await
            .map_err(|_| Error::Store)??;
            if bytes != last {
                stream.write(&bytes).await.map_err(|_| Error::Offline)?;
                last = bytes;
            }
        }
    }

    pub(super) async fn control(
        self: Arc<Self>,
        mut channel: Channel,
        viewer: Uuid,
        context: LinkContext,
    ) -> Result<(), Error> {
        let connection = Uuid::from_bytes(*context.connection().as_bytes());
        let grant = Uuid::from_bytes(*context.pairing().as_bytes());
        loop {
            let frame = channel.read(link::CONTROL_BYTES).await?;
            let (operation, action) = link::read_command(frame.bytes(), self.id, connection)
                .map_err(|_| Error::Protocol)?;
            let owner = self.clone();
            let permit = context.clone();
            let receipt = spawn_blocking(move || {
                // Keep this marker on the blocking worker, including when a
                // disconnect cancels the task waiting for its final receipt.
                let key = (grant, viewer, operation);
                let _running = {
                    let mut running = owner.running.lock().unwrap();
                    permit.try_reserve(|| ())?;
                    if running.contains(&key) {
                        return Ok(Receipt {
                            operation_id: operation,
                            status: Status::Pending,
                            topic_id: None,
                            session_id: None,
                            terminal_id: None,
                            message: None,
                        });
                    }
                    if running.len() >= 64 {
                        return Err(Error::Deferred);
                    }
                    running.insert(key);
                    Running(&owner.running, key)
                };
                let auth = Permit {
                    viewer,
                    grant,
                    context: &permit,
                };
                Ok::<_, Error>(owner.controller.handle(auth, operation, action))
            })
            .await
            .map_err(|_| Error::Store)??;
            if receipt.operation_id != operation {
                return Err(Error::Protocol);
            }
            let reply = link::receipt(&receipt).map_err(|_| Error::Limit)?;
            self.changed();
            channel.write(&reply).await.map_err(|_| Error::Offline)?;
        }
    }

    pub async fn serve(
        self: Arc<Self>,
        link: Arc<Link>,
        viewer: Option<Arc<Viewer>>,
        display_name: String,
    ) -> Result<(), Error> {
        if link.local_role() != device_link::Role::Both {
            return Err(Error::Direction);
        }
        let remote = Machine::remote(&link).map_err(|_| Error::Policy)?;
        if remote.id == self.id {
            return Err(Error::Policy);
        }
        let desktop = remote.kind == DeviceKind::Desktop;
        if !desktop && viewer.is_some() {
            return Err(Error::Direction);
        }
        let viewer = viewer.map(|v| v.connect(link.clone())).transpose()?;
        // A WebView may retain the session after the service task is
        // cancelled. Clear its connection even on an early return.
        let _serving = Serving(link.context(), viewer.clone());
        _serving.0.try_reserve(|| ())?;
        let routes = if desktop && let Some(bridge) = self.bridge.clone() {
            Some(agents::Routes::online(bridge, remote.id, display_name, &link).await?)
        } else {
            None
        };
        self.dispatch(link, remote.id, viewer, routes.as_ref())
            .await
    }

    async fn dispatch(
        self: Arc<Self>,
        link: Arc<Link>,
        remote: Uuid,
        viewer: Option<Arc<ViewerSession>>,
        routes: Option<&agents::Routes>,
    ) -> Result<(), Error> {
        let context = link.context();
        let screens = super::terminal::Screens::default();
        let mut jobs = JoinSet::new();
        jobs.spawn(self.clone().push(link.clone()));
        if let Some(client) = viewer.clone() {
            jobs.spawn(async move { client.control().await });
        }
        if let Some(routes) = routes
            && link.local() < context.peer()
        {
            let worker = routes.worker();
            let outgoing = link.clone();
            jobs.spawn(async move { worker.run(outgoing.open(Kind::Agents).await?).await });
        }
        let mut incoming = Box::pin(link.accept());
        loop {
            tokio::select! {
                _=context.closed()=>return Err(Error::Retired),
                result=jobs.join_next(),if !jobs.is_empty()=>{
                    match result {
                        Some(Ok(Ok(())))=>{},
                        Some(Ok(Err(error)))=>return Err(error),
                        _=>return Err(Error::Offline),
                    }
                }
                result=&mut incoming=>{
                    incoming=Box::pin(link.accept());
                    let stream=result?;
                    match stream.kind(){
                        Kind::Control=>{jobs.spawn(self.clone().control(stream,remote,context.clone()));}
                        Kind::Projection=>{
                            let client=viewer.clone().ok_or(Error::Direction)?;
                            jobs.spawn(async move{client.projections(stream).await});
                        }
                        Kind::Agents=>{
                            let worker=routes.ok_or(Error::Direction)?.worker();
                            jobs.spawn(worker.run(stream));
                        }
                        Kind::Terminal=>{
                            let open=screens.clone().open(stream,self.id,context.clone(),self.controller.clone());
                            jobs.spawn(async move {let _=open.await; Ok(())});
                        }
                        Kind::History=>{
                            let rows=screens.clone().history(stream);
                            jobs.spawn(async move {let _=rows.await; Ok(())});
                        }
                    }
                }
            }
        }
    }
}
