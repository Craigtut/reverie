//! The SSH initiator is responsible for redial. Both sides own equal
//! application privileges once their saved identities have been checked.
use super::{
    pairing::{Hello, VERIFY_ERROR, VERSION_ERROR},
    *,
};
use crate::{local_ipc::LocalStream, peer_endpoint::Endpoint};
use reverie_peer::{
    Installation,
    wire::{Channel, Pipe},
};
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

const UNREACHABLE: &str =
    "Check the SSH address and make sure Reverie is running on the other computer.";
const OFFLINE: &str = "Offline. Check SSH access and that Reverie is running on both devices.";

fn ssh_message(error: &io::Error) -> Option<&'static str> {
    let failure = error.get_ref()?.downcast_ref::<ssh::Failure>()?;
    Some(match failure {
        ssh::Failure::Login => {
            "SSH key login failed. Check the username and that SSH can sign in without a password prompt."
        }
        ssh::Failure::HostKey => {
            "SSH could not verify this computer. Verify its host key outside Reverie before reconnecting."
        }
        ssh::Failure::Network => {
            "SSH could not reach the computer. Check the address, network and SSH service."
        }
    })
}

fn locator(dev: bool) -> Uuid {
    Uuid::from_u128(if dev {
        0x0619e84cbb824fd2b6f24acfca5f10a3
    } else {
        0xff867f25e07a4e7c84f992336b0c2f81
    })
}

/// Hold the first relay connection while the desktop loads its device key.
/// Only a local, same-user socket or pipe is open before first use.
pub struct Inbox {
    endpoint: Endpoint,
    first: Option<LocalStream>,
}

impl Inbox {
    pub fn bind(dev: bool) -> io::Result<Self> {
        Ok(Self {
            endpoint: Endpoint::bind_owner(locator(dev))?,
            first: None,
        })
    }

    pub fn ready(&mut self) -> bool {
        if self.first.is_none() {
            self.first = self.endpoint.accept().ok();
        }
        self.first.is_some()
    }
}

pub(super) fn start(hub: Arc<Hub>, mut inbox: Inbox) -> io::Result<()> {
    thread::Builder::new()
        .name("device-manager".into())
        .spawn(move || {
            let incoming = Arc::new(AtomicUsize::new(0));
            loop {
                let jobs = {
                    let mut state = hub.state.lock().unwrap();
                    if state.stopped {
                        return;
                    }
                    state.expire();
                    let mut jobs = Vec::new();
                    if let Some((token, route)) = state.pending.as_mut().and_then(Pending::dial) {
                        jobs.push((route, Dial::Pair(token)))
                    }
                    for p in state.peers.values_mut() {
                        if let Some(route) = &p.record.route
                            && !p.dialing
                            && p.active.is_none()
                            && p.outbox.view.phase != Phase::Blocked
                            && Instant::now() >= p.retry
                        {
                            p.dialing = true;
                            if p.failures == 0 {
                                p.outbox.view.phase = Phase::Connecting;
                            }
                            jobs.push((route.clone(), Dial::Resume(p.record.clone())))
                        }
                    }
                    jobs
                };
                for (route, dial) in jobs {
                    let h = hub.clone();
                    thread::spawn(move || h.dial(route, dial));
                }
                if incoming.load(Ordering::Relaxed) < 32
                    && let Some(stream) = inbox
                        .first
                        .take()
                        .or_else(|| hub.poll_listener(&inbox.endpoint))
                {
                    let h = hub.clone();
                    let count = incoming.clone();
                    count.fetch_add(1, Ordering::Relaxed);
                    thread::spawn(move || {
                        let _ = h.incoming(stream);
                        count.fetch_sub(1, Ordering::Relaxed);
                    });
                }
                thread::sleep(Duration::from_millis(150));
            }
        })?;
    Ok(())
}

enum Dial {
    Pair(Uuid),
    Resume(Saved),
}
impl Hub {
    fn poll_listener(&self, endpoint: &Endpoint) -> Option<LocalStream> {
        let result = endpoint.accept();
        // A pending nonblocking accept is healthy. A relay that closed
        // before accept completed also leaves the listener available.
        let unavailable = result.as_ref().is_err_and(|error| {
            !matches!(
                error.kind(),
                io::ErrorKind::WouldBlock
                    | io::ErrorKind::Interrupted
                    | io::ErrorKind::BrokenPipe
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::ConnectionReset
            )
        });
        self.state.lock().unwrap().error =
            unavailable.then_some("Device listener unavailable. Retrying.");
        result.ok()
    }

    fn open_channel(&self, route: &Route, dial: &Dial) -> io::Result<Channel<ssh::Session>> {
        let open = |windows| {
            let target = match (windows, self.identity.dev) {
                (true, true) => Installation::WindowsDev,
                (true, false) => Installation::Windows,
                (false, true) => Installation::MacDev,
                (false, false) => Installation::Mac,
            };
            let pipe = ssh::Session::open(&route.destination, target, locator(self.identity.dev))
                .map_err(io::Error::other)?;
            Channel::open(pipe, &self.identity.private_key, true)
        };
        let result = open(route.windows);
        let Dial::Pair(token) = dial else {
            return result;
        };
        // A fresh pairing tries the fixed Mac path first. Only try the
        // Windows relay before a handshake, never after presenting a code.
        if !matches!(&result, Err(e) if e.kind() == io::ErrorKind::UnexpectedEof) {
            return result;
        }
        {
            let mut state = self.state.lock().unwrap();
            let pending = state
                .pending
                .as_mut()
                .filter(|p| {
                    p.token == *token
                        && !p.expired()
                        && matches!(p.setup, pairing::Setup::Connecting)
                })
                .ok_or(io::ErrorKind::Interrupted)?;
            pending
                .route
                .as_mut()
                .ok_or(io::ErrorKind::Interrupted)?
                .windows = true;
        }
        open(true)
    }

    fn dial(&self, route: Route, dial: Dial) {
        let result = self
            .open_channel(&route, &dial)
            .and_then(|channel| self.outgoing(channel, &dial));
        if let Err(error) = result {
            let mut state = self.state.lock().unwrap();
            match dial {
                Dial::Pair(token) => {
                    if let Some(p) = state.pending.as_mut().filter(|p| {
                        p.token == token && matches!(p.setup, pairing::Setup::Connecting)
                    }) {
                        p.setup = pairing::Setup::Failed {
                            error: if error.kind() == io::ErrorKind::Unsupported {
                                VERSION_ERROR
                            } else {
                                ssh_message(&error).unwrap_or(UNREACHABLE)
                            },
                        }
                    }
                }
                Dial::Resume(saved) => {
                    if let Some(p) = state
                        .peers
                        .get_mut(&saved.id)
                        .filter(|p| p.record.grant == saved.grant && p.dialing)
                    {
                        let (phase, msg) = match error.kind() {
                            io::ErrorKind::Unsupported => (Phase::Incompatible, VERSION_ERROR),
                            io::ErrorKind::PermissionDenied => (Phase::Blocked, VERIFY_ERROR),
                            _ => (Phase::Offline, ssh_message(&error).unwrap_or(OFFLINE)),
                        };
                        p.lost(phase, msg)
                    }
                }
            }
        }
    }

    fn outgoing<P: Pipe>(&self, mut channel: Channel<P>, dial: &Dial) -> io::Result<()> {
        let (grant, new) = match dial {
            Dial::Pair(_) => (Uuid::new_v4(), true),
            Dial::Resume(saved) => {
                if channel.remote_key != saved.key {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                (saved.grant, false)
            }
        };
        channel.send(&self.hello(grant, new))?;
        let hello: Hello = channel.receive(1024)?;
        if !self.compatible(&hello) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        if hello.grant != grant || hello.new != new {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let id = match dial {
            Dial::Pair(token) => self.enroll(&mut channel, *token, hello, true)?,
            Dial::Resume(saved) if saved.id == hello.id => saved.id,
            _ => return Err(io::ErrorKind::PermissionDenied.into()),
        };
        self.serve(channel, id, grant, true)
    }

    fn incoming(&self, stream: LocalStream) -> io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(15)))?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;
        let mut channel = Channel::open(stream, &self.identity.private_key, false)?;
        let hello: Hello = channel.receive(1024)?;
        let id = hello.id;
        let grant = hello.grant;
        if hello.new {
            if !self.compatible(&hello) {
                let mut refusal = self.hello(Uuid::nil(), true);
                refusal.id = Uuid::nil();
                refusal.name.clear();
                channel.send(&refusal)?;
                return Ok(());
            }
            let token = self.claim(&hello, channel.remote_key)?;
            if channel.send(&self.hello(grant, true)).is_err() {
                self.fail(token, OFFLINE);
                return Ok(());
            }
            self.enroll(&mut channel, token, hello, false)?;
        } else {
            let status = {
                let mut state = self.state.lock().unwrap();
                let peer = state.peers.get_mut(&id).filter(|p| {
                    p.record.route.is_none()
                        && p.record.key == channel.remote_key
                        && p.record.grant == grant
                });
                if let Some(peer) = peer {
                    if !self.compatible(&hello) {
                        peer.lost(Phase::Incompatible, VERSION_ERROR);
                        false
                    } else {
                        true
                    }
                } else {
                    drop(state);
                    // Signal a revoked relationship to the former dialer without
                    // identifying this installation to an unrecognized peer.
                    let mut refusal = self.hello(Uuid::nil(), false);
                    refusal.id = Uuid::nil();
                    refusal.name.clear();
                    channel.send(&refusal)?;
                    return Ok(());
                }
            };
            channel.send(&self.hello(grant, false))?;
            if !status {
                return Ok(());
            }
        }
        self.serve(channel, id, grant, false)
    }
}

#[cfg(test)]
mod tests;
