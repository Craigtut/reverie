//! Only an exact active grant may install a winner. Each receiver generates
//! an independent stream value after checking the other side's acceptance.
use std::{sync::Arc, time::Duration};

use tokio::time::timeout_at;
use zeroize::Zeroizing;

use super::{Engine, exchange::Control, streams::Streams, trust::Grant};
use crate::{
    ConnectionId, PairingId, PeerId,
    driver::{
        Error, Result,
        gate::Lease,
        policy::{Direction, Purpose},
        session::{self, Live, Negotiation},
    },
    wire::{
        self, Secret,
        profile::{parse_preface, preface},
    },
};

pub struct Link {
    binding: super::trust::Binding,
    pub(crate) peer: PeerId,
    pub(crate) pairing: PairingId,
    pub(super) local: PeerId,
    pub(super) direction: Direction,
    pub(super) live: Live,
    pub(super) control: Option<crate::driver::frame::Stream>,
    pub(super) streams: Streams,
    pub(super) receive: Secret<32>,
    pub(super) send: Secret<32>,
    pub(super) local_role: crate::Role,
    pub(super) remote_role: crate::Role,
}

impl Link {
    pub fn local(&self) -> PeerId {
        self.local
    }
    pub fn local_role(&self) -> crate::Role {
        self.local_role
    }
    pub fn remote_role(&self) -> crate::Role {
        self.remote_role
    }

    pub fn id(&self) -> ConnectionId {
        self.live.lease.connection()
    }
    pub(crate) fn reserve<T>(&self, step: impl FnOnce() -> T) -> Result<T> {
        self.live.lease.try_reserve(step)
    }
}

impl Engine {
    pub(crate) async fn admit(&self, mut session: Negotiation<session::Link>) -> Result<Link> {
        let peer = session.peer;
        let direction = session.direction;
        let grant = self.trust.grant(peer)?;
        let pairing = grant.record.pairing;
        let preferred = (self.local < peer) == (direction == Direction::Dial);
        session.contend(&grant.gate, pairing, preferred)?;
        let lost = session.cancellation();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut rejected = None;
        let handshake = async {
            let mut control = Control::begin(
                &mut session,
                self.local,
                &self.protocols,
                Purpose::Link,
                pairing.0,
            )
            .await?;
            #[cfg(test)]
            {
                control.drop_message = self.drop_message;
            }

            self.trust.recheck(&grant)?;
            let digest = match self.prefaces(&mut control, &grant).await {
                Err(Error::VersionMismatch) => {
                    rejected = Some(control.stream);
                    return Err(Error::VersionMismatch);
                }
                result => result?,
            };
            self.trust.recheck(&grant)?;
            control
                .exchange(
                    &control.tx.accept(Direction::Dial, &digest),
                    &control.tx.accept(Direction::Accept, &digest),
                )
                .await?;
            self.trust.recheck(&grant)?;
            let receive = wire::random::<32>()?;
            let send = values(&mut control, &receive).await?;
            self.trust.recheck(&grant)?;
            Ok((control.tx.connection, send, receive, control.stream))
        };
        let result = tokio::select! {
            biased;
            _=grant.gate.retired()=>return Err(Error::Retired),
            _=lost.cancelled()=>return Err(Error::Offline),
            result=timeout_at(deadline, handshake)=>result.map_err(|_|Error::Timeout)?,
        };
        if let Some(mut stream) = rejected {
            // A queued preface can be lost on immediate close. End our write
            // half and let the peer finish reading within the same deadline.
            // No received bytes can change the local rejection.
            let _ = timeout_at(deadline, async {
                let _ = stream.writer.finish().await;
                let _ = stream.reader.read(33).await;
            })
            .await;
        }
        let (id, send, receive, control) = result?;
        let live = session.admit(id).await?;
        self.trust.recheck(&grant)?;
        Ok(Link {
            binding: grant.record.binding.clone(),
            peer,
            pairing,
            local: self.local,
            direction,
            live,
            control: Some(control),
            streams: Streams::default(),
            receive,
            send,
            local_role: self.protocols.role,
            remote_role: grant.record.role,
        })
    }

    async fn prefaces(&self, c: &mut Control, grant: &Arc<Grant>) -> Result<[u8; 32]> {
        let message = preface(&self.preface)?;
        if c.direction == Direction::Dial {
            c.send(&message).await?;
        }
        let frame = c.stream.reader.read(259).await?;
        let received = parse_preface(frame.bytes())?;
        self.trust.recheck(grant)?;
        let validator = self.validators.clone();
        let record = grant.record.clone();
        let bytes = received.to_vec();
        let validation = self
            .callbacks
            .run(move || validator.preface(record.peer, &record.binding, &bytes))
            .await;
        self.trust.recheck(grant)?;
        // Reply on an explicit version mismatch so the dialer can check
        // its own version. Other policy failures still get no preface.
        if c.direction == Direction::Accept
            && matches!(validation, Ok(()) | Err(Error::VersionMismatch))
        {
            c.send(&message).await?;
        }
        validation?;
        match c.direction {
            Direction::Accept => Ok(c.tx.link_digest(received, &self.preface)),
            Direction::Dial => Ok(c.tx.link_digest(&self.preface, received)),
        }
    }
}

async fn values(c: &mut Control, receive: &[u8; 32]) -> Result<Secret<32>> {
    let outbound = wire::concat(&[&[0x12], receive]);
    if c.direction == Direction::Dial {
        c.send(&outbound).await?;
    }
    let message = c.stream.reader.read(33).await?;
    let bytes = message.bytes();
    if bytes.len() != 33 || bytes[0] != 0x12 {
        return Err(Error::Protocol);
    }
    let mut send = Zeroizing::new([0; 32]);
    send.copy_from_slice(&bytes[1..]);
    if c.direction == Direction::Accept {
        c.send(&outbound).await?;
    }
    Ok(send)
}

/// The approved identity and the exact connection that delivered it.
/// Clones lose authorization together on replacement or removal.
#[derive(Clone)]
pub struct LinkContext {
    peer: PeerId,
    pairing: PairingId,
    binding: super::trust::Binding,
    lease: Lease,
}

impl LinkContext {
    pub fn peer(&self) -> PeerId {
        self.peer
    }
    pub fn pairing(&self) -> PairingId {
        self.pairing
    }
    pub fn connection(&self) -> ConnectionId {
        self.lease.connection()
    }
    pub fn binding(&self) -> &super::trust::Binding {
        &self.binding
    }

    /// Run a single short, synchronous, nonblocking queue handoff. The
    /// closure must never acquire other locks or call back into the link.
    pub fn try_reserve<T>(&self, step: impl FnOnce() -> T) -> Result<T> {
        self.lease.try_reserve(step)
    }

    /// Local grant retirement only. Losing a network connection says
    /// nothing about whether the other side still trusts us.
    pub fn retired(&self) -> bool {
        self.lease.retired()
    }

    /// Stop this connection even if a view still holds a channel. A newer
    /// connection under the same grant is unaffected.
    pub fn disconnect(&self) {
        self.lease.disconnect();
    }

    pub async fn closed(&self) {
        self.lease.closed().await
    }
}

impl Link {
    pub fn context(&self) -> LinkContext {
        LinkContext {
            peer: self.peer,
            pairing: self.pairing,
            binding: self.binding.clone(),
            lease: self.live.lease.clone(),
        }
    }
}
