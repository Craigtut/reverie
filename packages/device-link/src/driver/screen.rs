//! Local admission only. Neither a successful TLS connection nor a registry
//! match exposes an application stream.
use std::{
    any::Any,
    net::SocketAddr,
    sync::{Arc, RwLock},
    time::Duration,
};

use iroh::{
    Endpoint, EndpointAddr,
    endpoint::{
        ConnectingError, Connection, ConnectionError, Incoming, IncomingAddr, Side,
        TransportErrorCode,
    },
};
use noq::crypto::rustls::HandshakeData;
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinSet,
    time::{Instant, sleep, sleep_until},
};
use tokio_util::sync::CancellationToken;

use super::{
    Error, Result,
    budget::{Budget, DEADLINE, Permit},
    factory::GROUP,
    gate::Epoch,
    policy::{Direction, Network, Protocols, Purpose, Registration},
    session::{Candidate, Session},
};
use crate::PeerId;

pub(crate) struct Dial {
    pub(crate) id: u64,
    pub(crate) peer: PeerId,
    pub(crate) purpose: Purpose,
    pub(crate) address: SocketAddr,
    pub(crate) cancelled: CancellationToken,
}

pub(crate) struct DialResult {
    pub(crate) id: u64,
    pub(crate) result: Result<Candidate>,
}

pub(super) struct Attempt {
    pub(super) dial: Dial,
    pub(super) until: Instant,
    pub(super) reply: oneshot::Sender<Result<Candidate>>,
}

#[derive(Clone)]
pub(super) struct Screen {
    pub(super) local: PeerId,
    pub(super) protocols: Protocols,
    pub(super) network: Network,
    pub(super) registration: Arc<RwLock<Registration>>,
    pub(super) budget: Budget,
    pub(super) epoch: Epoch,
    pub(super) stop: CancellationToken,
    pub(super) incoming: mpsc::Sender<Candidate>,
}

struct Target {
    peer: PeerId,
    purpose: Purpose,
    cancelled: CancellationToken,
    reply: oneshot::Sender<Result<Candidate>>,
}

fn group(data: Option<Box<dyn Any>>) -> Result<()> {
    let group = data
        .and_then(|d| d.downcast::<HandshakeData>().ok())
        .and_then(|d| d.negotiated_key_exchange_group);
    (group == Some(GROUP)).then_some(()).ok_or(Error::Group)
}

fn classify(error: ConnectingError) -> Error {
    match error {
        ConnectingError::ConnectionError {
            source: ConnectionError::ConnectionClosed(close),
            ..
        } if close.error_code == TransportErrorCode::CONNECTION_REFUSED => Error::Refused,
        ConnectingError::ConnectionError {
            source: ConnectionError::TimedOut,
            ..
        } => Error::Timeout,
        ConnectingError::ConnectionError {
            source: ConnectionError::TransportError(_),
            ..
        }
        | ConnectingError::HandshakeFailure { .. } => Error::Authentication,
        _ => Error::Offline,
    }
}

impl Screen {
    pub(super) fn incoming(&self, incoming: Incoming, tasks: &mut JoinSet<()>) {
        let address = match incoming.remote_addr() {
            IncomingAddr::Ip(addr) => self.network.route(addr),
            _ => Err(Error::Route),
        };
        let Ok(addr) = address else {
            self.budget.refusal();
            incoming.ignore();
            return;
        };
        if self.budget.incoming(addr.ip()).is_err() {
            self.budget.refusal();
            incoming.ignore();
            return;
        }
        if !self.protocols.role.permits(Direction::Accept) || self.incoming.is_closed() {
            self.budget.refusal();
            incoming.refuse();
            return;
        }
        if !incoming.remote_addr_validated() {
            if let Err(err) = incoming.retry() {
                err.into_incoming().refuse();
            }
            return;
        }
        let Ok(permit) = self.budget.reserve(addr.ip(), None) else {
            self.budget.refusal();
            incoming.refuse();
            return;
        };
        let until = Instant::now() + DEADLINE;
        let generation = self.registration.read().unwrap().generation.clone();
        let screen = self.clone();
        tasks.spawn(async move {
            screen
                .handshake(
                    async { incoming.await.map_err(classify) },
                    permit,
                    None,
                    generation,
                    until,
                )
                .await;
        });
    }

    pub(super) fn dial(&self, endpoint: &Endpoint, attempt: Attempt, tasks: &mut JoinSet<()>) {
        let Attempt { dial, until, reply } = attempt;
        let prepare = || {
            if dial.cancelled.is_cancelled() || reply.is_closed() {
                return Err(Error::Cancelled);
            }
            if until <= Instant::now() {
                return Err(Error::Timeout);
            }
            if !self.protocols.role.permits(Direction::Dial) {
                return Err(Error::Direction);
            }
            if dial.peer == self.local {
                return Err(Error::Policy);
            }
            let address = self.network.route(dial.address)?;
            let registry = self.registration.read().unwrap();
            registry.check(dial.purpose, Direction::Dial, dial.peer)?;
            let id = iroh::EndpointId::from_bytes(dial.peer.as_bytes())
                .map_err(|_| Error::Authentication)?;
            let pinned = registry.pinned(&dial.peer).then_some(dial.peer);
            // Charge the requested destination. Iroh can select a cached path.
            let mut permit = self.budget.reserve(address.ip(), pinned)?;
            // Outgoing address resolution may map a key even on failure.
            permit.identified(dial.peer);
            Ok((EndpointAddr::new(id).with_ip_addr(address), permit))
        };
        let (addr, permit) = match prepare() {
            Ok(pair) => pair,
            Err(error) => {
                let _ = reply.send(Err(error));
                return;
            }
        };
        let target = Target {
            peer: dial.peer,
            purpose: dial.purpose,
            cancelled: dial.cancelled,
            reply,
        };
        let endpoint = endpoint.clone();
        let generation = self.registration.read().unwrap().generation.clone();
        let screen = self.clone();
        tasks.spawn(async move {
            let connect = async {
                let connecting = endpoint
                    .connect_with_opts(
                        addr,
                        screen.protocols.alpn(dial.purpose),
                        Default::default(),
                    )
                    .await
                    .map_err(|_| Error::Offline)?;
                connecting.await.map_err(classify)
            };
            screen
                .handshake(connect, permit, Some(target), generation, until)
                .await;
        });
    }

    async fn handshake(
        &self,
        tls: impl Future<Output = Result<Connection>>,
        mut permit: Permit,
        mut target: Option<Target>,
        generation: Epoch,
        until: Instant,
    ) {
        let connection = tokio::select! {
            biased;
            _ = self.stop.cancelled() => Err(Error::Retired),
            _ = sleep_until(until) => Err(Error::Timeout),
            _ = async {
                if let Some(target) = &mut target {
                    tokio::select! {
                        _ = target.cancelled.cancelled() => {}
                        _ = target.reply.closed() => {}
                    }
                } else {
                    std::future::pending::<()>().await;
                }
            } => Err(Error::Cancelled),
            result = tls => result,
        };
        let conn = match connection {
            Ok(conn) => conn,
            Err(error) => {
                self.budget.refusal();
                if let Some(target) = target {
                    let _ = target.reply.send(Err(error));
                }
                // No native handle on this path. Hold a conservative drain
                // charge through Noq 1.7's maximum three-PTO close interval.
                permit.drain();
                tokio::select! {
                    _ = self.stop.cancelled() => {}
                    _ = sleep(Duration::from_secs(60)) => {}
                }
                return;
            }
        };

        let peer = PeerId(*conn.remote_id().as_bytes());
        permit.identified(peer);
        let verified = self.verify(&conn, target.as_ref(), peer, until);
        match verified {
            Err(error) => {
                self.budget.refusal();
                if let Some(target) = target {
                    let _ = target.reply.send(Err(error));
                }
            }
            Ok((purpose, direction)) => {
                let (candidate, session) = Session::new(
                    peer,
                    direction,
                    (purpose, generation),
                    self.budget.clone(),
                    self.epoch.clone(),
                    self.stop.child_token(),
                    until,
                );
                let delivered = match target {
                    Some(target) => target.reply.send(Ok(candidate)).is_ok(),
                    None => self.incoming.try_send(candidate).is_ok(),
                };
                if delivered {
                    session.run(&conn, &mut permit, self.network).await;
                }
            }
        }
        permit.drain();
        let weak = conn.weak_handle();
        conn.close(0u32.into(), b"");
        drop(conn);
        // The native driver retains its reference until draining finishes.
        while weak.upgrade().is_some() {
            tokio::select! {
                _ = self.stop.cancelled() => break,
                _ = sleep(Duration::from_millis(20)) => {}
            }
        }
    }

    fn verify(
        &self,
        conn: &Connection,
        target: Option<&Target>,
        peer: PeerId,
        until: Instant,
    ) -> Result<(Purpose, Direction)> {
        group(conn.handshake_data())?;
        let direction = if target.is_some() {
            Direction::Dial
        } else {
            Direction::Accept
        };
        if !matches!(
            (direction, conn.side()),
            (Direction::Dial, Side::Client) | (Direction::Accept, Side::Server)
        ) {
            return Err(Error::Direction);
        }
        let purpose = self.protocols.verify(conn.alpn(), direction)?;
        if peer == self.local || conn.max_datagram_size().is_some() {
            return Err(Error::Authentication);
        }
        if let Some(request) = target {
            if request.cancelled.is_cancelled() {
                return Err(Error::Cancelled);
            }
            if request.peer != peer || request.purpose != purpose {
                return Err(Error::Authentication);
            }
        }
        if Instant::now() >= until {
            return Err(Error::Timeout);
        }
        self.registration
            .read()
            .unwrap()
            .check(purpose, direction, peer)?;
        Ok((purpose, direction))
    }
}

#[test]
fn i8_missing_or_unknown_handshake_data_is_rejected() {
    assert_eq!(group(None), Err(Error::Group));
    assert_eq!(group(Some(Box::new(GROUP))), Err(Error::Group));
}
