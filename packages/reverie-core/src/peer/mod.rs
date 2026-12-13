//! Saved device relationships, one local runtime and one live link per peer.
//! Only this installation's UI can authorize pairing or change the roster.
mod launch;
mod pairing;
mod projection;
mod resume;
mod serve;
mod terminal;
pub use terminal::{Terminal, TerminalError, TerminalResponse};
mod worker;
pub use launch::LaunchGrant;

use crate::{WorkspaceRepository, WorkspaceSnapshot};
use pairing::Pending;
use reverie_peer::{Action, Command, Control, Outbox, Phase, Receipt, Viewing, ssh};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub trait Controller: Send + Sync {
    fn attach(&self, _run: reverie_peer::Run, _cols: u16, _rows: u16) -> Option<Box<dyn Terminal>> {
        None
    }
    fn describe(&self, connection: Uuid, snapshot: &WorkspaceSnapshot) -> Control;
    fn handle(&self, permit: Permit<'_>, operation: Uuid, action: Option<Action>) -> Receipt;
}

pub struct Permit<'a> {
    pub grant: Uuid,
    pub viewer: Uuid,
    connection: Uuid,
    hub: &'a Hub,
}
impl Permit<'_> {
    /// Reserve under the same short barrier as removal. Do not hold it
    /// while waiting for a process, SSH or the lifecycle lock.
    pub fn reserve<T>(&self, write: impl FnOnce() -> T) -> Option<T> {
        let state = self.hub.state.lock().unwrap();
        state.active(self.viewer, self.connection).then(write)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    destination: String,
    windows: bool,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    id: Uuid,
    name: String,
    key: [u8; 32],
    grant: Uuid,
    // Only the machine that established SSH needs login information.
    route: Option<Route>,
}

pub trait Roster: Send + Sync {
    fn save(&self, devices: &[Saved]) -> io::Result<()>;
}

pub struct Identity {
    pub id: Uuid,
    pub name: String,
    pub version: String,
    pub private_key: [u8; 32],
    pub dev: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Devices {
    pub local_name: String,
    devices: Vec<Device>,
    pairing: Option<pairing::Setup>,
    pub error: Option<&'static str>,
}
impl Devices {
    pub fn empty(local_name: String, error: Option<&'static str>) -> Self {
        Self {
            local_name,
            devices: vec![],
            pairing: None,
            error,
        }
    }
}
#[derive(Serialize)]
struct Device {
    id: Uuid,
    name: String,
    #[serde(flatten)]
    view: Viewing,
}
struct Peer {
    record: Saved,
    active: Option<Uuid>,
    outbox: Outbox,
    terminals: terminal::Queue,
    dialing: bool,
    retry: Instant,
    failures: u32,
}
impl Peer {
    fn new(record: Saved) -> Self {
        Self {
            record,
            active: None,
            outbox: Outbox::default(),
            terminals: terminal::Queue::default(),
            dialing: false,
            retry: Instant::now(),
            failures: 0,
        }
    }
    fn lost(&mut self, phase: Phase, message: &'static str) {
        self.terminals = terminal::Queue::default();
        self.outbox.offline();
        self.outbox.view.phase = phase;
        self.outbox.view.error = Some(message);
        self.active = None;
        self.dialing = false;
        self.failures = (self.failures + 1).min(6);
        let seconds = if phase == Phase::Incompatible {
            60
        } else {
            1 << self.failures
        };
        self.retry = Instant::now()
            + Duration::from_secs(seconds)
            + Duration::from_millis((Uuid::new_v4().as_u128() % 750) as u64);
    }
}
#[derive(Default)]
struct State {
    peers: BTreeMap<Uuid, Peer>,
    pending: Option<Pending>,
    stopped: bool,
    error: Option<&'static str>,
}
impl State {
    fn active(&self, id: Uuid, connection: Uuid) -> bool {
        !self.stopped
            && self
                .peers
                .get(&id)
                .is_some_and(|p| p.active == Some(connection))
    }
    fn records(&self) -> Vec<Saved> {
        self.peers.values().map(|p| p.record.clone()).collect()
    }
    fn expire(&mut self) {
        if let Some(pending) = self.pending.as_mut().filter(|p| p.expired()) {
            pending.setup = pairing::Setup::Failed {
                error: "The pairing window expired. Open Add a device on both computers to try again.",
            };
        }
    }
}
struct Hub {
    bridge: Option<Arc<crate::ConnectionService>>,
    identity: Identity,
    repo: Arc<dyn WorkspaceRepository>,
    controller: Arc<dyn Controller>,
    roster: Arc<dyn Roster>,
    state: Mutex<State>,
}
pub struct Network(Arc<Hub>);

impl Network {
    pub fn start(
        identity: Identity,
        repo: Arc<dyn WorkspaceRepository>,
        controller: Arc<dyn Controller>,
        roster: Arc<dyn Roster>,
        saved: Vec<Saved>,
        bridge: Option<Arc<crate::ConnectionService>>,
    ) -> io::Result<Self> {
        let mut state = State::default();
        for record in saved {
            if record.id.is_nil()
                || record.id == identity.id
                || record.grant.is_nil()
                || record
                    .route
                    .as_ref()
                    .is_some_and(|r| !ssh::validate(&r.destination))
                || state.peers.values().any(|p| p.record.key == record.key)
                || state.peers.insert(record.id, Peer::new(record)).is_some()
            {
                return Err(io::Error::other("invalid saved devices"));
            }
        }
        let hub = Arc::new(Hub {
            bridge,
            identity,
            repo,
            controller,
            roster,
            state: Mutex::new(state),
        });
        worker::start(hub.clone())?;
        Ok(Self(hub))
    }
    pub fn state(&self) -> Devices {
        let mut state = self.0.state.lock().unwrap();
        state.expire();
        Devices {
            local_name: self.0.identity.name.clone(),
            devices: state
                .peers
                .values()
                .map(|p| Device {
                    id: p.record.id,
                    name: p.record.name.clone(),
                    view: p.outbox.view.clone(),
                })
                .collect(),
            pairing: state.pending.as_ref().map(|p| p.setup.clone()),
            error: state.error,
        }
    }
    pub fn pair(&self, destination: Option<String>) -> Result<(), &'static str> {
        let mut state = self.0.state.lock().unwrap();
        state.expire();
        if let Some(destination) = destination {
            if !ssh::validate(&destination) {
                return Err("Use a trusted SSH alias, host or user@host.");
            }
            // Switch the open dialog to dialing atomically. An incoming
            // request that already claimed this invitation wins the race.
            let pending = state.pending.as_mut().ok_or("Pairing expired.")?;
            return pending.connect(destination);
        }
        if state
            .pending
            .as_ref()
            .is_some_and(|p| !matches!(p.setup, pairing::Setup::Failed { .. }))
        {
            return Err("Finish the current pairing first.");
        }
        state.pending = Some(Pending::new());
        Ok(())
    }
    pub fn approve(&self, code: &str) -> Result<(), &'static str> {
        let mut state = self.0.state.lock().unwrap();
        state.expire();
        state
            .pending
            .as_mut()
            .ok_or("Pairing expired.")?
            .approve(code)
    }
    pub fn cancel(&self) {
        self.0.state.lock().unwrap().pending = None;
    }
    pub fn remove(&self, id: Uuid) -> Result<(), &'static str> {
        let mut state = self.0.state.lock().unwrap();
        let mut records = state.records();
        records.retain(|p| p.id != id);
        self.0
            .roster
            .save(&records)
            .map_err(|_| "Could not save device removal.")?;
        state.peers.remove(&id);
        if let Some(service) = &self.0.bridge {
            service.agent_remove(id);
        }
        Ok(())
    }
    pub fn retry(&self, id: Uuid) -> Result<(), &'static str> {
        let mut state = self.0.state.lock().unwrap();
        let peer = state.peers.get_mut(&id).ok_or("Device removed.")?;
        if peer.active.is_none() {
            peer.retry = Instant::now();
            peer.failures = 0;
            peer.outbox.view.phase = Phase::Offline;
            peer.outbox.view.error = if peer.record.route.is_none() {
                Some("Waiting for the other device to reconnect over SSH.")
            } else {
                None
            };
        }
        Ok(())
    }
    pub fn command(&self, command: Command) -> Result<(), &'static str> {
        let mut state = self.0.state.lock().unwrap();
        let peer = state
            .peers
            .get_mut(&command.owner)
            .ok_or("Unknown device.")?;
        if peer.active != Some(command.connection) {
            return Err("Device connection changed.");
        }
        peer.outbox.enqueue(command)
    }
}
impl Drop for Network {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap();
        state.stopped = true;
        state.pending = None;
        if let Some(service) = &self.0.bridge {
            for id in state.peers.keys() {
                service.agent_remove(*id);
            }
        }
        state.peers.clear();
    }
}
