//! The task owning the connection also owns all native stream tasks.
//! Callers keep bounded channel handles only, including after replacement.
use std::{
    net::SocketAddr,
    sync::{Arc, RwLock},
};

use iroh::endpoint::Connection;
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinSet,
    time::{Instant, sleep_until},
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::{
    Error, Result,
    budget::{Budget, Permit},
    frame::{self, Stream},
    gate::{Admission, Epoch, Lease, Revoker},
    policy::{Direction, Network, Purpose},
};
use crate::{ConnectionId, PairingId, PeerId};

const MAX_STREAMS: usize = 32;
// 1 MiB of receive credit per admitted connection. Even charging this
// across all 32 transport slots is 32 MiB, separate from frame charges.
// The active peer limit is 16. Credit does not bound native heap overhead.
const ACTIVE_WINDOW: u32 = super::factory::STREAM_WINDOW * MAX_STREAMS as u32;

enum Authority {
    Endpoint,
    Negotiating(Admission),
    Selected(Lease),
}

pub(super) struct Access {
    epoch: Epoch,
    stopped: CancellationToken,
    until: RwLock<Instant>,
    authority: RwLock<Authority>,
}

impl Access {
    pub(super) fn admitted(&self) -> bool {
        self.authority
            .read()
            .is_ok_and(|state| matches!(*state, Authority::Selected(_)))
    }
    fn deadline(&self) -> Instant {
        *self.until.read().unwrap()
    }

    pub(super) fn check(&self) -> Result<()> {
        self.reserve(|| ())
    }

    pub(super) fn reserve<T>(&self, step: impl FnOnce() -> T) -> Result<T> {
        let authority = self.authority.read().map_err(|_| Error::Retired)?;
        if let Authority::Selected(lease) = &*authority {
            return lease.try_reserve(step);
        }
        self.epoch.reserve(|| {
            if self.stopped.is_cancelled() {
                Err(Error::Retired)
            } else if Instant::now() >= self.deadline() {
                Err(Error::Timeout)
            } else if let Authority::Negotiating(admission) = &*authority {
                admission.reserve(step)
            } else {
                Ok(step())
            }
        })
    }
}

enum Request {
    Stream {
        open: bool,
        priority: i32,
        reply: oneshot::Sender<Result<Stream>>,
    },
    Export {
        label: &'static [u8],
        context: [u8; 32],
        reply: oneshot::Sender<Result<Zeroizing<[u8; 32]>>>,
    },
    Activate(oneshot::Sender<Result<Option<SocketAddr>>>),
    Review(Instant, oneshot::Sender<Result<()>>),
}

struct Handle {
    tx: mpsc::Sender<Request>,
    access: Arc<Access>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.access.stopped.cancel();
    }
}

impl Handle {
    async fn request<T>(
        &self,
        make: impl FnOnce(oneshot::Sender<Result<T>>) -> Request,
    ) -> Result<T> {
        self.access.check()?;
        let (tx, rx) = oneshot::channel();
        self.tx.try_send(make(tx)).map_err(|_| Error::Deferred)?;
        let item = rx.await.map_err(|_| Error::Retired)??;
        self.access.check()?;
        Ok(item)
    }
}

pub(crate) struct Pair;
pub(crate) struct Link(Epoch);
pub(crate) enum Candidate {
    Pair(Negotiation<Pair>),
    Link(Negotiation<Link>),
}

/// Only the dialer opens the sole negotiation stream. Its byte cap lasts
/// for the entire connection, even across the transition to a live link.
pub(crate) struct Negotiation<P> {
    pub(crate) peer: PeerId,
    pub(crate) direction: Direction,
    handle: Handle,
    control_taken: bool,
    purpose: P,
}

impl<P> Negotiation<P> {
    pub(crate) fn cancellation(&self) -> CancellationToken {
        self.handle.access.stopped.child_token()
    }

    pub(crate) async fn control(&mut self) -> Result<Stream> {
        if std::mem::replace(&mut self.control_taken, true) {
            return Err(Error::Protocol);
        }
        self.handle
            .request(|reply| Request::Stream {
                open: self.direction == Direction::Dial,
                priority: 10,
                reply,
            })
            .await
    }

    pub(crate) async fn export(
        &self,
        label: &'static [u8],
        context: [u8; 32],
    ) -> Result<Zeroizing<[u8; 32]>> {
        self.handle
            .request(|reply| Request::Export {
                label,
                context,
                reply,
            })
            .await
    }
}

#[cfg(test)]
impl<P> Negotiation<P> {
    /// Test peers only. Either side may open the one stream its peer's
    /// transport credit allows before admission. Product code never does.
    pub(crate) async fn early_stream(&self) -> Result<Stream> {
        self.handle
            .request(|reply| Request::Stream {
                open: true,
                priority: 0,
                reply,
            })
            .await
    }
}

impl Negotiation<Pair> {
    /// The exchange has verified the invitation proof. Only the original
    /// local attempt deadline may now replace the shorter handshake timer.
    pub(crate) async fn review_until(&self, deadline: Instant) -> Result<()> {
        self.handle
            .request(|reply| Request::Review(deadline, reply))
            .await
    }
}

impl Negotiation<Link> {
    /// Bind every native control write, including retries after a pending
    /// poll, to the live grant and the network that began this handshake.
    pub(crate) fn contend(
        &mut self,
        gate: &Revoker,
        pairing: PairingId,
        preferred: bool,
    ) -> Result<()> {
        if self.control_taken {
            return Err(Error::Protocol);
        }
        let admission = gate.contend(pairing, preferred, self.purpose.0.clone())?;
        *self
            .handle
            .access
            .authority
            .write()
            .map_err(|_| Error::Retired)? = Authority::Negotiating(admission);
        Ok(())
    }

    /// Called exclusively by pairing after validating both acceptances.
    pub(crate) async fn admit(self, id: ConnectionId) -> Result<Live> {
        if !self.control_taken {
            return Err(Error::Protocol);
        }
        let observed_route = self.handle.request(Request::Activate).await?;
        let access = &self.handle.access;
        let lease = {
            let mut authority = access.authority.write().map_err(|_| Error::Retired)?;
            if Instant::now() >= access.deadline() {
                return Err(Error::Timeout);
            }
            let Authority::Negotiating(admission) = &*authority else {
                return Err(Error::Protocol);
            };
            let lease = admission.select(id, access.epoch.clone(), access.stopped.clone())?;
            *authority = Authority::Selected(lease.clone());
            lease
        };
        Ok(Live {
            observed_route,
            handle: self.handle,
            lease,
        })
    }
}

pub(crate) struct Live {
    pub(crate) observed_route: Option<SocketAddr>,
    handle: Handle,
    pub(crate) lease: Lease,
}

impl Live {
    pub(crate) async fn stream(&self, open: bool, priority: i32) -> Result<Stream> {
        self.lease.try_reserve(|| ())?;
        self.handle
            .request(|reply| Request::Stream {
                open,
                priority,
                reply,
            })
            .await
    }
}

pub(super) struct Session {
    access: Arc<Access>,
    rx: mpsc::Receiver<Request>,
    limits: frame::Limits,
    purpose: Purpose,
}

impl Session {
    pub(super) fn new(
        peer: PeerId,
        direction: Direction,
        (purpose, generation): (Purpose, Epoch),
        budget: Budget,
        epoch: Epoch,
        stopped: CancellationToken,
        until: Instant,
    ) -> (Candidate, Self) {
        let (tx, rx) = mpsc::channel(MAX_STREAMS);
        let access = Arc::new(Access {
            epoch,
            stopped,
            until: RwLock::new(until),
            authority: RwLock::new(Authority::Endpoint),
        });
        let handle = Handle {
            tx,
            access: access.clone(),
        };
        let candidate = match purpose {
            Purpose::Pair => Candidate::Pair(Negotiation {
                peer,
                direction,
                handle,
                control_taken: false,
                purpose: Pair,
            }),
            Purpose::Link => Candidate::Link(Negotiation {
                peer,
                direction,
                handle,
                control_taken: false,
                purpose: Link(generation),
            }),
        };
        let limits = frame::Limits {
            peer,
            budget,
            access: access.clone(),
            control: true,
        };
        (
            candidate,
            Self {
                access,
                rx,
                limits,
                purpose,
            },
        )
    }

    pub(super) async fn run(mut self, conn: &Connection, permit: &mut Permit, network: Network) {
        let mut streams = JoinSet::new();
        let mut active = false;
        let mut reviewing = false;
        loop {
            let request = tokio::select! {
                biased;
                _ = self.access.stopped.cancelled() => break,
                _ = conn.closed() => break,
                _ = sleep_until(self.access.deadline()), if !active => break,
                result = streams.join_next(), if !streams.is_empty() => {
                    if matches!(result, Some(Err(_))) { break; }
                    continue;
                }
                item = self.rx.recv() => match item { Some(r) => r, None => break },
            };
            match request {
                Request::Review(deadline, reply) => {
                    let now = Instant::now();
                    if self.purpose != Purpose::Pair
                        || reviewing
                        || self.access.check().is_err()
                        || deadline <= now
                        || deadline > now + std::time::Duration::from_secs(120)
                    {
                        break;
                    }
                    reviewing = true;
                    *self.access.until.write().unwrap() = deadline;
                    let _ = reply.send(Ok(()));
                }
                Request::Activate(reply) => {
                    if active || self.purpose != Purpose::Link || self.access.check().is_err() {
                        break;
                    }
                    if let Err(error) = permit.activate() {
                        let _ = reply.send(Err(error));
                        break;
                    }
                    active = true;
                    // Leave credit for control even when every other stream stalls.
                    conn.set_receive_window(ACTIVE_WINDOW.into());
                    conn.set_max_concurrent_bi_streams((MAX_STREAMS as u32).into());
                    // Iroh may have used a cached address instead of the dial hint.
                    let paths = conn.paths();
                    let route = paths
                        .iter()
                        .find(|p| p.is_selected())
                        .filter(|path| {
                            // A newly selected path might have carried only probes.
                            let stats = path.stats();
                            stats.frame_tx.stream > 0 && stats.frame_rx.stream > 0
                        })
                        .and_then(|path| match path.remote_addr() {
                            iroh::TransportAddr::Ip(addr) => network.route(*addr).ok(),
                            _ => None,
                        });
                    let _ = reply.send(Ok(route));
                }
                Request::Export {
                    label,
                    context,
                    reply,
                } => {
                    let mut bytes = Zeroizing::new([0; 32]);
                    let exported = conn
                        .export_keying_material(&mut bytes[..], label, &context)
                        .map(|()| bytes)
                        .map_err(|_| Error::Authentication);
                    let _ = reply.send(exported);
                }
                Request::Stream {
                    open,
                    priority,
                    reply,
                } => {
                    if streams.len() >= MAX_STREAMS {
                        let _ = reply.send(Err(Error::Deferred));
                        continue;
                    }
                    let mut limits = self.limits.clone();
                    limits.control = !active;
                    streams.spawn(stream_task(conn.clone(), limits, open, priority, reply));
                }
            }
        }
        self.access.stopped.cancel();
        streams.shutdown().await;
    }
}

async fn stream_task(
    conn: Connection,
    limits: frame::Limits,
    open: bool,
    priority: i32,
    mut reply: oneshot::Sender<Result<Stream>>,
) {
    let acquire = async {
        if open {
            conn.open_bi().await
        } else {
            conn.accept_bi().await
        }
    };
    let native = tokio::select! {
        biased;
        _ = reply.closed() => return,
        res = acquire => match res {
            Ok(pair) => pair,
            Err(_) => { let _ = reply.send(Err(Error::Offline)); return; }
        }
    };
    frame::serve(native, priority, limits, reply).await;
}
