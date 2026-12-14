//! Candidates can be discarded at any time. This module never receives a
//! store handle and cannot turn a learned route into a grant.
use super::trust::Trust;
use crate::{
    PairingId, PeerId,
    driver::{
        Error, Result,
        gate::Epoch,
        policy::{MAX_PEERS, Network},
    },
};
use std::{collections::HashMap, net::SocketAddr, time::Duration};
use tokio::time::Instant;

pub(super) const MAX_ROUTES: usize = crate::wire::routes::MAX;
const TTL: Duration = Duration::from_secs(600);

/// An exact pairing and the network on which hint collection began.
#[derive(Clone)]
pub struct Target {
    pub(crate) peer: PeerId,
    pub(super) pairing: PairingId,
    generation: Epoch,
}

/// The pairing ID is unknown when a joiner imports the invitation.
/// Keep the original network with the addresses until the save completes.
pub(super) struct InvitationRoutes {
    peer: PeerId,
    generation: Epoch,
    pub(super) addresses: Vec<SocketAddr>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Manual,
    Discovery,
    Saved,
    Peer,
}

struct Hint {
    addr: SocketAddr,
    until: [Option<Instant>; 4],
}
impl Hint {
    fn current(&self, now: Instant) -> bool {
        self.until.iter().flatten().any(|end| *end > now)
    }
}

#[derive(Default)]
struct Candidates {
    successful: Option<SocketAddr>,
    reported: Option<Vec<SocketAddr>>,
    hints: Vec<Hint>,
}

pub(crate) struct Routes {
    network: Network,
    pub(super) generation: Epoch,
    entries: HashMap<PairingId, Candidates>,
}

impl Routes {
    pub(crate) fn new(network: Network) -> Self {
        Self {
            network,
            generation: Epoch::default(),
            entries: HashMap::new(),
        }
    }

    pub(crate) fn change_network(&mut self) {
        self.generation.retire();
        self.generation = Epoch::default();
        self.entries.clear();
    }

    pub(super) fn invitation(&self, peer: PeerId, addresses: Vec<SocketAddr>) -> InvitationRoutes {
        InvitationRoutes {
            peer,
            generation: self.generation.clone(),
            addresses,
        }
    }

    pub(super) fn paired(
        &mut self,
        trust: &Trust,
        id: PairingId,
        routes: InvitationRoutes,
    ) -> Result<Option<PeerId>> {
        let target = Target {
            peer: routes.peer,
            pairing: id,
            generation: routes.generation,
        };
        // A successful save can be followed by removal or a network
        // change before the service collects the invitation routes.
        match self.add(trust, &target, &routes.addresses) {
            Ok(()) => Ok(Some(target.peer)),
            Err(Error::Retired | Error::UnknownPeer) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn target(&self, trust: &Trust, peer: PeerId) -> Result<Target> {
        let pairing = trust.grant(peer)?.record.pairing;
        Ok(Target {
            peer,
            pairing,
            generation: self.generation.clone(),
        })
    }

    pub(super) fn check(&self, trust: &Trust, target: &Target) -> Result<()> {
        if !target.generation.same(&self.generation)
            || self.target(trust, target.peer)?.pairing != target.pairing
        {
            return Err(Error::Retired);
        }
        Ok(())
    }

    pub(crate) fn forget(&mut self, id: PairingId) {
        self.entries.remove(&id);
    }

    pub(crate) fn add(
        &mut self,
        trust: &Trust,
        target: &Target,
        routes: &[SocketAddr],
    ) -> Result<()> {
        self.update(trust, target, routes, Source::Manual)
    }

    /// Each instance update replaces its previous multicast hints. Identical
    /// addresses across interfaces coalesce after policy normalization.
    pub(super) fn discovered(
        &mut self,
        trust: &Trust,
        target: &Target,
        routes: &[SocketAddr],
    ) -> Result<()> {
        self.update(trust, target, routes, Source::Discovery)
    }

    fn update(
        &mut self,
        trust: &Trust,
        target: &Target,
        routes: &[SocketAddr],
        source: Source,
    ) -> Result<()> {
        self.check(trust, target)?;
        if routes.len() > MAX_ROUTES
            || (self.entries.len() >= MAX_PEERS && !self.entries.contains_key(&target.pairing))
        {
            return Err(Error::Limit);
        }
        let normalized = routes
            .iter()
            .map(|&a| self.network.route(a))
            .collect::<Result<Vec<_>>>()?;
        let entry = self.entries.entry(target.pairing).or_default();
        let now = Instant::now();
        // A withdrawal must only remove its own evidence for an address.
        entry.hints.retain_mut(|hint| {
            if source != Source::Manual {
                hint.until[source as usize] = None;
            }
            hint.current(now)
        });
        for route in normalized {
            if entry.successful == Some(route) {
                continue;
            }
            if let Some(hint) = entry.hints.iter_mut().find(|h| h.addr == route) {
                hint.until[source as usize] = Some(now + TTL);
                continue;
            }
            if entry.hints.len() + usize::from(entry.successful.is_some()) == MAX_ROUTES {
                let oldest = entry
                    .hints
                    .iter()
                    .position(|hint| {
                        hint.until[Source::Saved as usize].is_none_or(|end| end <= now)
                    })
                    .unwrap_or(0);
                entry.hints.remove(oldest);
            }
            let mut hint = Hint {
                addr: route,
                until: [None; 4],
            };
            hint.until[source as usize] = Some(now + TTL);
            entry.hints.push(hint);
        }
        Ok(())
    }

    pub(super) fn report(
        &mut self,
        trust: &Trust,
        target: &Target,
        addresses: Vec<SocketAddr>,
    ) -> Result<()> {
        self.update(trust, target, &addresses, Source::Peer)?;
        self.entries.get_mut(&target.pairing).unwrap().reported = Some(addresses);
        Ok(())
    }

    pub(super) fn restore(
        &mut self,
        trust: &Trust,
        target: &Target,
        saved: super::node::LearnedRoutes,
    ) -> Result<()> {
        self.check(trust, target)?;
        // A current report always supersedes an earlier disk snapshot.
        let reported = self
            .entries
            .get(&target.pairing)
            .and_then(|entry| entry.reported.clone())
            .or(saved.reported);
        if let Some(mut routes) = reported {
            routes.retain(|addr| self.network.route(*addr).is_ok());
            self.update(trust, target, &routes, Source::Peer)?;
        }
        if let Some(addr) = saved
            .successful
            .and_then(|addr| self.network.route(addr).ok())
        {
            self.update(trust, target, &[addr], Source::Saved)?;
        }
        Ok(())
    }

    pub(super) fn learned(&self) -> HashMap<PairingId, super::node::LearnedRoutes> {
        self.entries
            .iter()
            .filter(|(_, r)| r.successful.is_some() || r.reported.is_some())
            .map(|(id, r)| {
                (
                    *id,
                    super::node::LearnedRoutes {
                        successful: r.successful,
                        reported: r.reported.clone(),
                    },
                )
            })
            .collect()
    }

    pub(crate) fn succeeded(
        &mut self,
        trust: &Trust,
        target: &Target,
        route: SocketAddr,
    ) -> Result<()> {
        self.add(trust, target, &[route])?;
        let route = self.network.route(route)?;
        let entry = self.entries.get_mut(&target.pairing).unwrap();
        entry.hints.retain(|h| h.addr != route);
        entry.successful = Some(route);
        Ok(())
    }

    /// The route of the last successful outgoing connection on this network.
    pub(crate) fn successful(&self, trust: &Trust, peer: PeerId) -> Result<Option<SocketAddr>> {
        let id = self.target(trust, peer)?.pairing;
        Ok(self.entries.get(&id).and_then(|entry| entry.successful))
    }

    pub(crate) fn candidates(&self, trust: &Trust, peer: PeerId) -> Result<Vec<SocketAddr>> {
        let id = self.target(trust, peer)?.pairing;
        let Some(entry) = self.entries.get(&id) else {
            return Ok(Vec::new());
        };
        let now = Instant::now();
        Ok(entry
            .successful
            .into_iter()
            .chain(
                entry
                    .hints
                    .iter()
                    .rev()
                    .filter_map(|h| h.current(now).then_some(h.addr)),
            )
            .collect())
    }
}
