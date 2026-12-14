//! The authenticated transcript is ordered by the initiator's role on the
//! connection. The exporter key is discarded when the exchange ends.
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

use super::{Bytes, Secret, concat};
use crate::{
    ConnectionId, PairingId, PeerId,
    driver::{Error, Result, policy::Direction},
};

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for item in parts {
        Digest::update(&mut h, item);
    }
    h.finalize().into()
}

fn mac(key: &[u8], parts: &[&[u8]]) -> Secret<32> {
    let mut h = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    for item in parts {
        Mac::update(&mut h, item);
    }
    let mut digest = h.finalize().into_bytes();
    let mut out = Zeroizing::new([0; 32]);
    out.copy_from_slice(&digest);
    digest.as_mut_slice().zeroize();
    out
}

pub(crate) fn verify(actual: &[u8], expected: &[u8]) -> Result<()> {
    bool::from(actual.ct_eq(expected))
        .then_some(())
        .ok_or(Error::Authentication)
}

pub(crate) fn context(
    alpn: &[u8],
    dialer: PeerId,
    acceptor: PeerId,
    id: &[u8; 16],
    d: &[u8; 32],
    a: &[u8; 32],
) -> [u8; 32] {
    hash(&[
        b"device-link/1",
        &[alpn.len() as u8],
        alpn,
        dialer.as_bytes(),
        acceptor.as_bytes(),
        id,
        d,
        a,
    ])
}

/// One fresh contribution per claimed attempt. Only a verified opening
/// yields the digest used for review, approval and storage.
pub(crate) struct Comparison {
    enrollment: [u8; 32],
    direction: Direction,
    nonce: Secret<32>,
}

impl Comparison {
    pub(crate) fn new(enrollment: [u8; 32], direction: Direction) -> Result<Self> {
        Ok(Self {
            enrollment,
            direction,
            nonce: super::random()?,
        })
    }

    #[cfg(test)]
    pub(super) fn fixture(enrollment: [u8; 32], direction: Direction, nonce: [u8; 32]) -> Self {
        Self {
            enrollment,
            direction,
            nonce: Zeroizing::new(nonce),
        }
    }

    fn commitment_for(&self, sender: Direction, nonce: &[u8; 32]) -> Bytes {
        let (tag, label) = match sender {
            Direction::Dial => (0x20, b"commit/2/d"),
            Direction::Accept => (0x21, b"commit/2/a"),
        };
        let commitment = mac(nonce, &[label, &self.enrollment]);
        concat(&[&[tag], &*commitment])
    }

    pub(crate) fn commitment(&self) -> Bytes {
        self.commitment_for(self.direction, &self.nonce)
    }

    pub(crate) fn bind(self, message: &[u8]) -> Result<Committed> {
        let (peer, tag) = match self.direction {
            Direction::Dial => (Direction::Accept, 0x21),
            Direction::Accept => (Direction::Dial, 0x20),
        };
        if message.len() != 33 || message[0] != tag {
            return Err(Error::Malformed);
        }
        Ok(Committed {
            local: self,
            peer,
            commitment: message.try_into().unwrap(),
        })
    }
}

pub(crate) struct Committed {
    local: Comparison,
    peer: Direction,
    commitment: [u8; 33],
}

impl Committed {
    pub(crate) fn opening(&self) -> Bytes {
        let tag = match self.local.direction {
            Direction::Dial => 0x22,
            Direction::Accept => 0x23,
        };
        concat(&[&[tag], &*self.local.nonce])
    }

    pub(crate) fn finish(self, message: &[u8]) -> Result<[u8; 32]> {
        let tag = match self.peer {
            Direction::Dial => 0x22,
            Direction::Accept => 0x23,
        };
        if message.len() != 33 || message[0] != tag {
            return Err(Error::Malformed);
        }
        let remote: &[u8; 32] = message[1..].try_into().unwrap();
        verify(
            &self.commitment,
            &self.local.commitment_for(self.peer, remote),
        )?;
        let (d, a) = match self.local.direction {
            Direction::Dial => (&*self.local.nonce, remote),
            Direction::Accept => (remote, &*self.local.nonce),
        };
        Ok(hash(&[b"pair/2", &self.local.enrollment, d, a]))
    }
}

pub(crate) struct Transcript {
    context: [u8; 32],
    exporter: Secret<32>,
    pub(crate) connection: ConnectionId,
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Save {
    Pending = 8,
    Stored,
    Commit,
    Receipt,
    Saved,
}

impl Save {
    fn label(self) -> &'static [u8] {
        match self {
            Self::Pending => b"pending",
            Self::Stored => b"stored",
            Self::Commit => b"commit",
            Self::Receipt => b"receipt",
            Self::Saved => b"saved",
        }
    }
}

impl Transcript {
    pub(crate) fn new(context: [u8; 32], exporter: Secret<32>) -> Self {
        let id = mac(&*exporter, &[b"connection", &context]);
        let connection = ConnectionId(id[..16].try_into().unwrap());
        Self {
            context,
            exporter,
            connection,
        }
    }

    fn signed(&self, tag: u8, label: &[u8], digest: &[u8; 32]) -> Bytes {
        let signature = mac(&*self.exporter, &[label, digest]);
        concat(&[&[tag], &*signature])
    }

    pub(crate) fn fresh(&self, sender: Direction) -> Bytes {
        match sender {
            Direction::Dial => self.signed(3, b"fresh/d", &self.context),
            Direction::Accept => self.signed(4, b"fresh/a", &self.context),
        }
    }

    pub(crate) fn proof(&self, secret: &[u8; 16], enrollment: &[u8]) -> Bytes {
        let proof = mac(
            secret,
            &[b"invitation/2", &*self.exporter, &self.context, enrollment],
        );
        concat(&[&[5], enrollment, &*proof])
    }

    pub(crate) fn enrollment_digest(&self, joiner: &[u8], host: &[u8]) -> [u8; 32] {
        hash(&[
            b"enrollment/2",
            &self.context,
            &self.connection.0,
            &[1],
            joiner,
            host,
        ])
    }

    pub(crate) fn host(&self, host: &[u8], digest: &[u8; 32]) -> Bytes {
        let signature = mac(&*self.exporter, &[b"host/2", digest]);
        concat(&[&[6], host, &*signature])
    }

    pub(super) fn number_block(&self, digest: &[u8; 32], i: u32) -> Secret<32> {
        mac(&*self.exporter, &[b"compare", digest, &i.to_be_bytes()])
    }

    pub(crate) fn number(&self, digest: &[u8; 32]) -> Result<u32> {
        Self::reduce_number(|i| {
            let block = self.number_block(digest, i);
            u32::from_be_bytes(block[..4].try_into().unwrap())
        })
    }

    pub(super) fn reduce_number(mut word: impl FnMut(u32) -> u32) -> Result<u32> {
        for i in 0..16u32 {
            let value = word(i);
            if value < 4_294_000_000 {
                return Ok(value % 1_000_000);
            }
        }
        Err(Error::Authentication)
    }

    pub(crate) fn approve(&self, sender: Direction, digest: &[u8; 32]) -> Bytes {
        self.signed(
            7,
            match sender {
                Direction::Dial => b"approve/d",
                Direction::Accept => b"approve/a",
            },
            digest,
        )
    }

    pub(crate) fn save(&self, step: Save, grant: PairingId, digest: &[u8; 32]) -> Bytes {
        let signature = mac(&*self.exporter, &[step.label(), &grant.0, digest]);
        concat(&[&[step as u8], &grant.0, digest, &*signature])
    }

    pub(crate) fn link_digest(&self, dialer: &[u8], acceptor: &[u8]) -> [u8; 32] {
        let fields = hash(&[
            &(dialer.len() as u16).to_be_bytes(),
            dialer,
            &(acceptor.len() as u16).to_be_bytes(),
            acceptor,
        ]);
        hash(&[b"link", &self.context, &self.connection.0, &fields])
    }

    pub(crate) fn accept(&self, sender: Direction, digest: &[u8; 32]) -> Bytes {
        self.signed(
            0x11,
            match sender {
                Direction::Dial => b"accept/d",
                Direction::Accept => b"accept/a",
            },
            digest,
        )
    }
}
