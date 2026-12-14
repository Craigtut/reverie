//! Registration is a snapshot supplied by pairing. It confers no right to
//! send application data. An actual grant and verified acceptance come later.
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
};

use super::{Error, Result};
use crate::PeerId;

pub(crate) const MAX_PEERS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Development,
    Production,
}

impl Channel {
    pub(super) fn port(self) -> u16 {
        match self {
            Self::Production => 54681,
            Self::Development => 54682,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Dial,
    Accept,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Both,
    DialOnly,
    AcceptOnly,
    /// Both link directions, viewer streams only. Cannot host invitations.
    Viewer,
}

impl Role {
    pub(crate) fn permits(self, direction: Direction) -> bool {
        matches!(
            (self, direction),
            (Role::Both | Role::Viewer, _)
                | (Role::DialOnly, Direction::Dial)
                | (Role::AcceptOnly, Direction::Accept)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    Pair,
    Link,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pairing {
    Closed,
    Host,
    Join(PeerId),
}

#[derive(Clone)]
pub(crate) struct Registration {
    pub(crate) generation: super::gate::Epoch,
    pub(crate) pairing: Pairing,
    pins: HashMap<PeerId, Role>,
}

impl Registration {
    pub(crate) fn new(
        pairing: Pairing,
        pins: impl IntoIterator<Item = (PeerId, Role)>,
    ) -> Result<Self> {
        let mut peers = HashMap::new();
        for (id, role) in pins {
            if peers.len() == MAX_PEERS || peers.insert(id, role).is_some() {
                return Err(Error::Policy);
            }
        }
        Ok(Self {
            generation: Default::default(),
            pairing,
            pins: peers,
        })
    }

    pub(super) fn active(&self) -> bool {
        !self.pins.is_empty() || self.pairing != Pairing::Closed
    }

    pub(super) fn pinned(&self, peer: &PeerId) -> bool {
        self.pins.contains_key(peer)
    }

    pub(super) fn check(&self, purpose: Purpose, direction: Direction, peer: PeerId) -> Result<()> {
        let remote = match direction {
            Direction::Dial => Direction::Accept,
            Direction::Accept => Direction::Dial,
        };
        match purpose {
            Purpose::Pair => match (direction, self.pairing) {
                (Direction::Accept, Pairing::Host) => Ok(()),
                (Direction::Dial, Pairing::Join(id)) if id == peer => Ok(()),
                _ => Err(Error::Policy),
            },
            Purpose::Link => match self.pins.get(&peer) {
                Some(role) if role.permits(remote) => Ok(()),
                Some(_) => Err(Error::Direction),
                None => Err(Error::UnknownPeer),
            },
        }
    }
}

#[derive(Clone)]
pub(crate) struct Protocols {
    pair: Vec<u8>,
    link: Vec<u8>,
    pub(crate) role: Role,
    pub(super) channel: Channel,
}

impl Protocols {
    pub(crate) fn new(app: &str, channel: Channel, role: Role) -> Result<Self> {
        if app.is_empty()
            || app.len() > 48
            || !app
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'))
        {
            return Err(Error::Protocol);
        }
        let name = match channel {
            Channel::Development => "dev",
            Channel::Production => "prod",
        };
        // Pairing v2 requires commitments. Never negotiate a v1 fallback.
        // Admission on a fresh connection has its own unchanged version.
        let prefix = format!("{app}/{name}");
        Ok(Self {
            pair: format!("{prefix}/2/pair").into_bytes(),
            link: format!("{prefix}/1/link").into_bytes(),
            role,
            channel,
        })
    }

    pub(crate) fn alpn(&self, purpose: Purpose) -> &[u8] {
        match purpose {
            Purpose::Pair => &self.pair,
            Purpose::Link => &self.link,
        }
    }

    pub(super) fn accepted(&self) -> Vec<Vec<u8>> {
        if self.role == Role::Viewer {
            vec![self.link.clone()]
        } else if self.role.permits(Direction::Accept) {
            vec![self.pair.clone(), self.link.clone()]
        } else {
            Vec::new()
        }
    }

    pub(super) fn verify(&self, alpn: &[u8], direction: Direction) -> Result<Purpose> {
        if !self.role.permits(direction) {
            return Err(Error::Direction);
        }
        [Purpose::Pair, Purpose::Link]
            .into_iter()
            .find(|&p| self.alpn(p) == alpn)
            .ok_or(Error::Protocol)
    }
}

/// Wildcard binds are local configuration only. All external candidates,
/// including IPv4-mapped addresses, go through the same normalization.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Network {
    Direct,
    #[cfg(any(test, feature = "test-loopback"))]
    Loopback,
}

impl Network {
    pub(crate) fn route(self, addr: SocketAddr) -> Result<SocketAddr> {
        if addr.port() == 0
            || matches!(addr, SocketAddr::V6(v) if v.scope_id() != 0 || v.flowinfo() != 0)
        {
            return Err(Error::Route);
        }
        let ip = addr.ip().to_canonical();
        let allowed = match self {
            Self::Direct => match ip {
                IpAddr::V4(v4) => v4.is_private() || matches!(v4.octets(), [100, 64..=127, _, _]),
                IpAddr::V6(v6) => v6.is_unique_local(),
            },
            #[cfg(any(test, feature = "test-loopback"))]
            Self::Loopback => ip.is_loopback(),
        };
        allowed
            .then(|| SocketAddr::new(ip, addr.port()))
            .ok_or(Error::Route)
    }
}
