//! One outbox per grant, one session per admitted connection. A replacement
//! only inherits the ID of a pending operation. It cannot inherit input.
use super::{Outbox, Viewing};
use crate::{
    Command, Status,
    link::{self, DeviceKind, Machine, Request},
};
use device_link::{Channel, Delivery, Error, Kind, Link, PairingId, PeerId, Role};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Notify, watch},
    time::{sleep, timeout},
};
use uuid::Uuid;

#[derive(Default)]
struct State {
    outbox: Outbox,
    connection: Option<Uuid>,
    session: std::sync::Weak<ViewerSession>,
}

pub struct Viewer {
    pairing: PairingId,
    peer: PeerId,
    state: Mutex<State>,
    wake: Notify,
    epoch: watch::Sender<u64>,
    changed: watch::Sender<u64>,
}

impl Viewer {
    pub fn new(pairing: PairingId, peer: PeerId) -> Arc<Self> {
        Arc::new(Self {
            pairing,
            peer,
            state: Mutex::default(),
            wake: Notify::new(),
            epoch: watch::channel(0).0,
            changed: watch::channel(0).0,
        })
    }

    pub fn status(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }
    fn notify(&self) {
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }
    pub fn view(&self) -> Viewing {
        self.state.lock().unwrap().outbox.view.clone()
    }

    pub fn session(&self) -> Option<Arc<ViewerSession>> {
        self.state.lock().unwrap().session.upgrade()
    }

    pub fn offered_run(
        &self,
        owner: Uuid,
        connection: Uuid,
        run: crate::Run,
    ) -> Option<Arc<ViewerSession>> {
        let state = self.state.lock().unwrap();
        let session = state.session.upgrade()?;
        let view = &state.outbox.view;
        let control = view.workspace.as_ref()?.control.as_ref()?;
        (session.owner == owner
            && session.connection == connection
            && view.phase == super::Phase::Online
            && control.connection == connection
            && control.runs.contains(&run))
        .then_some(session)
    }

    pub fn enqueue(&self, command: Command) -> Result<(), &'static str> {
        let mut state = self.state.lock().unwrap();
        if state.connection != Some(command.connection) {
            return Err("Connection changed.");
        }
        state.outbox.enqueue(command)?;
        drop(state);
        self.notify();
        self.wake.notify_one();
        Ok(())
    }

    pub fn suspend(&self) {
        self.state.lock().unwrap().outbox.suspend();
        self.epoch.send_modify(|n| *n = n.wrapping_add(1));
        self.notify();
    }

    /// Connection loss keeps pending operations for lookup. A locally
    /// retired grant can never reconnect, so discard its entire view even
    /// when a window still has a reference to it.
    pub fn clear_retired(&self, grant: &device_link::LinkContext) {
        if grant.pairing() == self.pairing && grant.peer() == self.peer && grant.retired() {
            *self.state.lock().unwrap() = State::default();
            self.epoch.send_modify(|n| *n = n.wrapping_add(1));
            self.notify();
        }
    }

    pub fn connect(self: &Arc<Self>, link: Arc<Link>) -> Result<Arc<ViewerSession>, Error> {
        let context = link.context();
        let remote = Machine::remote(&link).map_err(|_| Error::Policy)?;
        if context.peer() != self.peer
            || context.pairing() != self.pairing
            || remote.kind != DeviceKind::Desktop
            || link.local_role() == Role::AcceptOnly
        {
            return Err(Error::Policy);
        }
        let connection = Uuid::from_bytes(*link.id().as_bytes());
        let mut state = self.state.lock().unwrap();
        context.try_reserve(|| ())?;
        if state.connection == Some(connection) {
            return Err(Error::Deferred);
        }
        state.outbox.offline();
        state.connection = Some(connection);
        let session = Arc::new(ViewerSession {
            viewer: self.clone(),
            link,
            owner: remote.id,
            connection,
            openings: Default::default(),
        });
        state.session = Arc::downgrade(&session);
        drop(state);
        self.notify();
        Ok(session)
    }
}

pub struct ViewerSession {
    pub(super) viewer: Arc<Viewer>,
    pub(super) link: Arc<Link>,
    pub(super) owner: Uuid,
    pub(super) connection: Uuid,
    pub(super) openings: super::terminal::Openings,
}

impl ViewerSession {
    pub(super) fn activity(&self) -> watch::Receiver<u64> {
        self.viewer.epoch.subscribe()
    }
    /// A display hint only. A terminal can end while its connection stays live.
    pub fn connected(&self) -> bool {
        self.link.context().try_reserve(|| ()).is_ok()
    }

    pub fn connection(&self) -> Uuid {
        self.connection
    }
    pub fn owner(&self) -> Uuid {
        self.owner
    }

    fn update<T>(&self, work: impl FnOnce(&mut Outbox) -> T) -> Result<T, Error> {
        let mut state = self.viewer.state.lock().unwrap();
        if state.connection != Some(self.connection) {
            return Err(Error::Retired);
        }
        self.link.context().try_reserve(|| ())?;
        Ok(work(&mut state.outbox))
    }

    pub fn disconnect(&self) {
        self.link.context().disconnect();
        let mut state = self.viewer.state.lock().unwrap();
        if state.connection == Some(self.connection) {
            state.connection = None;
            state.session = std::sync::Weak::new();
            state.outbox.offline();
            drop(state);
            self.viewer.notify();
        }
    }

    pub async fn projections(&self, mut channel: Channel) -> Result<(), Error> {
        if channel.kind() != Kind::Projection {
            return Err(Error::Direction);
        }
        loop {
            let frame = channel.read(link::PROJECTION_BYTES).await?;
            let view = link::read_projection(frame.bytes(), self.owner, self.connection)
                .map_err(|_| Error::Protocol)?;
            self.update(|outbox| outbox.connected(view))?;
            self.viewer.notify();
            self.viewer.wake.notify_one();
        }
    }

    // A local send outcome remains valid after the transport closes. A
    // replacement can only look up this same operation until it resolves.
    fn unsent(&self, operation: Uuid) {
        let mut state = self.viewer.state.lock().unwrap();
        if state.outbox.unsent(self.connection, operation) {
            drop(state);
            self.viewer.notify();
        }
    }

    pub async fn control(&self) -> Result<(), Error> {
        let mut stream = self.link.open(Kind::Control).await?;
        loop {
            let (request, expired) = self.update(Outbox::next)?;
            if expired {
                self.viewer.notify();
            }
            let Some(request) = request else {
                self.viewer.wake.notified().await;
                continue;
            };
            let (mutation, lookup) = match &request {
                Request::Command { request } => (Some(request.operation_id), None),
                Request::GetOperation { operation_id, .. } => (None, Some(*operation_id)),
            };
            let bytes = match link::command(&request) {
                Ok(bytes) => bytes,
                Err(_) => {
                    if let Some(op) = mutation {
                        self.unsent(op);
                    }
                    return Err(Error::Limit);
                }
            };
            if let Err(error) = stream.write(&bytes).await {
                if let (Some(op), Delivery::Unsent(_)) = (mutation, error) {
                    self.unsent(op);
                }
                return Err(Error::Offline);
            }
            drop(request);
            let reply = timeout(Duration::from_secs(15), stream.read(link::CONTROL_BYTES))
                .await
                .map_err(|_| Error::Timeout)??;
            let receipt = link::read_receipt(reply.bytes()).map_err(|_| Error::Protocol)?;
            let pending = receipt.status == Status::Pending;
            if !self.update(|outbox| outbox.accept(lookup, receipt))? {
                return Err(Error::Protocol);
            }
            self.viewer.notify();
            if pending {
                sleep(Duration::from_millis(500)).await;
            }
        }
    }

    /// A phone never registers an owner, directory or incoming command handler.
    pub async fn run_phone(&self) -> Result<(), Error> {
        if self.link.local_role() != Role::DialOnly {
            return Err(Error::Direction);
        }
        let context = self.link.context();
        let result = tokio::select! {
            _=context.closed()=>Err(Error::Offline),
            r=self.control()=>r,
            r=async{let projection=self.link.accept().await?;self.projections(projection).await}=>r,
        };
        self.disconnect();
        result
    }
}

impl Drop for ViewerSession {
    fn drop(&mut self) {
        self.disconnect();
    }
}
