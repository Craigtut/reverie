//! Both desktops compare this channel's code, approve and save the other
//! installation's public key. An old grant can never silently enroll again.
use super::*;
use reverie_peer::wire::{Channel, Pipe, VERSION};
use std::thread;

const FAILED: &str = "Pairing was interrupted. Check SSH access and try again.";
pub(super) const VERSION_ERROR: &str =
    "Different Reverie versions. Update both devices to the same version.";
pub(super) const VERIFY_ERROR: &str =
    "Device identity or pairing changed. Verify both devices before pairing again.";

#[derive(Clone, Serialize)]
#[serde(tag = "phase", rename_all = "camelCase")]
pub(super) enum Setup {
    Waiting,
    Connecting,
    Confirm { name: String, code: String },
    Approved { name: String, code: String },
    Failed { error: &'static str },
}

pub(super) struct Pending {
    pub token: Uuid,
    pub setup: Setup,
    pub route: Option<Route>,
    deadline: reverie_peer::Deadline,
    claimed: bool,
}
impl Pending {
    pub fn new() -> Self {
        Self {
            token: Uuid::new_v4(),
            route: None,
            setup: Setup::Waiting,
            deadline: reverie_peer::Deadline::after(Duration::from_secs(300)),
            claimed: false,
        }
    }
    pub fn connect(&mut self, destination: String) -> Result<(), &'static str> {
        if self.claimed || !matches!(self.setup, Setup::Waiting) {
            return Err("Pairing already in progress.");
        }
        self.route = Some(Route {
            destination,
            windows: false,
        });
        self.setup = Setup::Connecting;
        Ok(())
    }
    pub fn expired(&self) -> bool {
        self.deadline.expired()
    }
    pub fn dial(&mut self) -> Option<(Uuid, Route)> {
        let route = self.route.clone()?;
        if self.claimed || !matches!(self.setup, Setup::Connecting) {
            return None;
        }
        self.claimed = true;
        Some((self.token, route))
    }
    pub fn approve(&mut self, code: &str) -> Result<(), &'static str> {
        let Setup::Confirm {
            name,
            code: expected,
        } = &self.setup
        else {
            return Err("No pairing in progress.");
        };
        if expected != code {
            return Err("Pairing code changed.");
        }
        self.setup = Setup::Approved {
            name: name.clone(),
            code: code.to_owned(),
        };
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Hello {
    pub id: Uuid,
    pub name: String,
    pub version: String,
    pub protocol: u16,
    pub grant: Uuid,
    pub new: bool,
}
impl Hub {
    pub fn hello(&self, grant: Uuid, new: bool) -> Hello {
        Hello {
            id: self.identity.id,
            name: self.identity.name.clone(),
            version: self.identity.version.clone(),
            protocol: VERSION,
            grant,
            new,
        }
    }
    pub fn fail(&self, token: Uuid, error: &'static str) {
        let mut state = self.state.lock().unwrap();
        if let Some(p) = state.pending.as_mut().filter(|p| p.token == token) {
            p.setup = Setup::Failed { error };
        }
    }
    pub fn compatible(&self, hello: &Hello) -> bool {
        hello.protocol == VERSION && hello.version == self.identity.version
    }
    pub fn claim(&self) -> Option<Uuid> {
        let mut state = self.state.lock().unwrap();
        state.expire();
        let pending = state.pending.as_mut()?;
        if pending.claimed || !matches!(pending.setup, Setup::Waiting) {
            return None;
        }
        pending.claimed = true;
        Some(pending.token)
    }

    pub fn enroll<P: Pipe>(
        &self,
        channel: &mut Channel<P>,
        token: Uuid,
        hello: Hello,
        dialer: bool,
    ) -> io::Result<Uuid> {
        let result = self.confirm(channel, token, hello, dialer);
        if let Err(error) = &result {
            self.fail(
                token,
                if error.kind() == io::ErrorKind::Unsupported {
                    VERSION_ERROR
                } else if error.kind() == io::ErrorKind::AlreadyExists {
                    "Already paired. Remove the old device on both computers before pairing again."
                } else {
                    FAILED
                },
            );
        }
        result
    }

    fn confirm<P: Pipe>(
        &self,
        channel: &mut Channel<P>,
        token: Uuid,
        hello: Hello,
        dialer: bool,
    ) -> io::Result<Uuid> {
        if !self.compatible(&hello) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let name = hello.name.trim();
        if !hello.new
            || hello.grant.is_nil()
            || hello.id.is_nil()
            || hello.id == self.identity.id
            || name.is_empty()
            || name.len() > 128
            || name.chars().any(char::is_control)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let duplicate = |state: &State| {
            state
                .peers
                .values()
                .any(|p| p.record.id == hello.id || p.record.key == channel.remote_key)
        };
        let route = {
            let mut state = self.state.lock().unwrap();
            if duplicate(&state) {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            let p = state
                .pending
                .as_mut()
                .filter(|p| p.token == token && !p.expired())
                .ok_or(io::ErrorKind::Interrupted)?;
            p.setup = Setup::Confirm {
                name: name.to_owned(),
                code: channel.comparison.clone(),
            };
            p.route.clone()
        };
        loop {
            let yes = {
                let state = self.state.lock().unwrap();
                let p = state
                    .pending
                    .as_ref()
                    .filter(|p| p.token == token && !p.expired())
                    .ok_or(io::ErrorKind::Interrupted)?;
                matches!(p.setup, Setup::Approved { .. })
            };
            let other: bool = exchange(channel, dialer, yes)?;
            if yes && other {
                break;
            }
            if dialer {
                thread::sleep(Duration::from_millis(300))
            }
        }
        let record = Saved {
            id: hello.id,
            name: name.to_owned(),
            key: channel.remote_key,
            grant: hello.grant,
            route,
        };
        let mut state = self.state.lock().unwrap();
        if state.stopped
            || !state
                .pending
                .as_ref()
                .is_some_and(|p| p.token == token && !p.expired())
        {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let mut records = state.records();
        records.push(record.clone());
        self.roster.save(&records)?;
        let mut peer = Peer::new(record);
        // Leave time for the final durable-save acknowledgement before
        // allowing the reconnect loop to start another SSH process.
        peer.retry = Instant::now() + Duration::from_secs(18);
        state.peers.insert(hello.id, peer);
        state.pending = None;
        drop(state);
        // No workspace data until both peers report a durable save.
        let saved: bool = exchange(channel, dialer, true)?;
        if !saved {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(hello.id)
    }
}

fn exchange<P: Pipe>(channel: &mut Channel<P>, dialer: bool, answer: bool) -> io::Result<bool> {
    if dialer {
        channel.send(&answer)?;
        channel.receive(32)
    } else {
        let remote = channel.receive(32)?;
        channel.send(&answer)?;
        Ok(remote)
    }
}
