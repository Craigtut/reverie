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
    Connecting,
    Confirm {
        name: String,
        code: String,
        incoming: bool,
    },
    Approved {
        name: String,
        code: String,
        incoming: bool,
    },
    Failed {
        error: &'static str,
    },
}

pub(super) struct Pending {
    pub token: Uuid,
    pub setup: Setup,
    pub route: Option<Route>,
    deadline: reverie_peer::Deadline,
    claimed: bool,
}
impl Pending {
    pub fn new(route: Option<Route>) -> Self {
        Self {
            token: Uuid::new_v4(),
            route,
            setup: Setup::Connecting,
            deadline: reverie_peer::Deadline::after(Duration::from_secs(300)),
            claimed: false,
        }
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
            incoming,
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
            incoming: *incoming,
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
            if p.route.is_none() {
                state.pending = None;
            } else {
                p.setup = Setup::Failed { error };
            }
        }
    }
    pub fn compatible(&self, hello: &Hello) -> bool {
        hello.protocol == VERSION && hello.version == self.identity.version
    }
    fn validate_request(&self, hello: &Hello) -> io::Result<()> {
        if !self.compatible(hello) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let name = hello.name.trim();
        if !hello.new
            || hello.grant.is_nil()
            || hello.id.is_nil()
            || hello.id == self.identity.id
            || name.is_empty()
            || name.len() > 128
            || name.chars().any(|c| {
                c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    pub fn claim(&self, hello: &Hello, key: [u8; 32]) -> io::Result<Uuid> {
        self.validate_request(hello)?;
        let mut state = self.state.lock().unwrap();
        state.expire();
        if state.stopped
            || state.pending.is_some()
            || state
                .next_request
                .is_some_and(|until| Instant::now() < until)
            || state
                .peers
                .values()
                .any(|p| p.record.id == hello.id || p.record.key == key)
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let pending = Pending::new(None);
        let token = pending.token;
        state.pending = Some(pending);
        state.next_request = Some(Instant::now() + Duration::from_secs(10));
        Ok(token)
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
        self.validate_request(&hello)?;
        let name = hello.name.trim();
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
                incoming: !dialer,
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
