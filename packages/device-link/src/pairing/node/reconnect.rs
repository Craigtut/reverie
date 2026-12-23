//! At most one outgoing attempt per active peer. Repeat sightings never
//! bypass a pending attempt or repeatedly shorten the same backoff.
use super::super::{
    routes::{Routes, Target},
    trust::Trust,
};
use crate::{
    LinkContext, PairingId, PeerId, Role,
    driver::{Error, Result, policy::Direction},
    wire,
};
use std::{collections::HashMap, net::SocketAddr, time::Duration};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(super) struct Reconnect {
    peers: HashMap<PeerId, Plan>,
    id: u64,
}

#[derive(Default)]
struct Plan {
    // Let the preferred dial arrive before starting the opposite dial.
    // No role depends on this delay. Admission still arbitrates collisions.
    grace: Duration,
    active: Option<LinkContext>,
    incompatible: Option<PairingId>,
    pending: Option<(u64, CancellationToken)>,
    due: Option<Instant>,
    failures: u8,
    tried: Vec<SocketAddr>,
    retry: Option<SocketAddr>,
}

impl Drop for Plan {
    fn drop(&mut self) {
        if let Some((_, token)) = &self.pending {
            token.cancel();
        }
    }
}

impl Plan {
    fn connected(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|c| c.try_reserve(|| ()).is_ok())
    }

    fn schedule(&mut self) {
        let jitter = u16::from_be_bytes(wire::random().map_or([0; 2], |b| *b)) % 750;
        // Give each distinct route a turn before increasing the backoff.
        // Even a full list can then be tried inside the hint lifetime.
        let delay = if self.tried.is_empty() && self.retry.is_none() {
            let delay = (1u64 << self.failures.min(6)).min(60);
            self.failures = self.failures.saturating_add(1);
            delay
        } else {
            1
        };
        self.due = Some(Instant::now() + Duration::from_millis(1000 * delay + jitter as u64));
    }

    fn next_route(&mut self, candidates: &[SocketAddr]) -> Option<SocketAddr> {
        if let Some(route) = self.retry {
            if candidates.contains(&route) {
                return Some(route);
            }
            self.retry = None;
        }
        let first = *candidates.first()?;
        let next = candidates
            .iter()
            .find(|a| !self.tried.contains(a))
            .copied()
            .unwrap_or_else(|| {
                self.tried.clear();
                first
            });
        self.tried.push(next);
        if self.tried.len() >= super::super::routes::MAX_ROUTES
            || candidates.iter().all(|a| self.tried.contains(a))
        {
            self.tried.clear();
        }
        Some(next)
    }
}

pub(super) struct Outbound {
    pub(super) request: u64,
    pub(super) target: Target,
    pub(super) route: SocketAddr,
    pub(super) batch: Vec<SocketAddr>,
    pub(super) deferred: bool,
    pub(super) cancel: CancellationToken,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Progress {
    Connecting,
    Waiting,
}

impl Reconnect {
    pub(super) fn synchronize(&mut self, trust: &Trust, local: PeerId, role: Role) {
        self.peers.retain(|peer, _| trust.grant(*peer).is_ok());
        for (peer, remote) in trust.pins() {
            let plan = self.peers.entry(peer).or_default();
            plan.grace = if peer < local
                && role.permits(Direction::Accept)
                && remote.permits(Direction::Dial)
            {
                // Leave room for the first native retransmission, as the
                // peer may just have finished pairing on this source.
                Duration::from_secs(2)
            } else {
                Duration::ZERO
            };
        }
    }

    // Display only. Include the initial arbitration delay, but distinguish
    // waiting after a failed attempt so the UI can offer an explicit retry.
    pub(super) fn progress(&self, peer: PeerId) -> Option<Progress> {
        let plan = self.peers.get(&peer)?;
        if plan.connected() {
            return None;
        }
        if plan.pending.is_some() {
            return Some(Progress::Connecting);
        }
        plan.due.map(|_| {
            if plan.failures > 0 || !plan.tried.is_empty() || plan.retry.is_some() {
                Progress::Waiting
            } else {
                Progress::Connecting
            }
        })
    }

    pub(super) fn connected(&self) -> Vec<PairingId> {
        let mut active: Vec<_> = self
            .peers
            .values()
            .filter(|plan| plan.connected())
            .filter_map(|plan| plan.active.as_ref())
            .map(LinkContext::pairing)
            .collect();
        active.sort_unstable();
        active
    }

    pub(super) fn incompatible(&self) -> Vec<PairingId> {
        let mut ids: Vec<_> = self
            .peers
            .values()
            .filter_map(|plan| plan.incompatible)
            .collect();
        ids.sort_unstable();
        ids
    }

    pub(super) fn version_mismatch(&mut self, target: &Target) {
        if let Some(plan) = self.peers.get_mut(&target.peer)
            && !plan.connected()
        {
            plan.incompatible = Some(target.pairing);
        }
    }

    pub(super) fn wake(&mut self) {
        let now = Instant::now();
        for plan in self.peers.values_mut() {
            // A pre-sleep dial may still be pending. Keep one prompt
            // deadline behind it. Successful delivery clears that deadline.
            if !plan.connected() {
                let prompt = now + plan.grace;
                plan.due = Some(plan.due.map_or(prompt, |due| due.min(prompt)));
            }
        }
    }

    pub(super) fn invalidate(&mut self) {
        for plan in self.peers.values_mut() {
            if let Some((_, token)) = plan.pending.take() {
                token.cancel();
            }
            plan.incompatible = None;
            plan.due = None;
            plan.failures = 0;
            plan.tried.clear();
            plan.retry = None;
        }
    }

    pub(super) fn delivered(&mut self, context: LinkContext) {
        if let Some(plan) = self.peers.get_mut(&context.peer()) {
            // Stop outstanding native dials when a reverse connection is
            // already usable. A candidate already in admission must finish
            // through the winner gate, which orders simultaneous links.
            if let Some((_, cancel)) = &plan.pending {
                cancel.cancel();
            }
            plan.active = Some(context);
            plan.incompatible = None;
            plan.due = None;
            plan.failures = 0;
            plan.tried.clear();
            plan.retry = None;
        }
    }

    pub(super) fn prompt(&mut self, peer: PeerId, explicit: bool) -> Result<()> {
        let plan = self.peers.get_mut(&peer).ok_or(Error::UnknownPeer)?;
        if !plan.connected() && plan.pending.is_none() && (plan.due.is_none() || explicit) {
            plan.due = Some(Instant::now() + if explicit { Duration::ZERO } else { plan.grace });
        }
        Ok(())
    }

    pub(super) fn due(&mut self, role: Role, trust: &Trust, routes: &Routes) -> Option<Outbound> {
        if !role.permits(Direction::Dial) {
            return None;
        }
        let now = Instant::now();
        for (&peer, plan) in &mut self.peers {
            if plan.connected() || plan.pending.is_some() {
                continue;
            }
            if plan.active.take().is_some() && plan.due.is_none() {
                plan.schedule();
                plan.due = plan.due.map(|when| when + plan.grace);
            }
            if !plan.due.is_some_and(|deadline| deadline <= now) {
                continue;
            }
            plan.due = None;
            let Ok(grant) = trust.grant(peer) else {
                continue;
            };
            if !grant.record.role.permits(Direction::Accept) {
                continue;
            }
            let Ok(addresses) = routes.candidates(trust, peer) else {
                continue;
            };
            let Some(route) = plan.next_route(&addresses) else {
                continue;
            };
            let Ok(target) = routes.target(trust, peer) else {
                continue;
            };
            self.id = self.id.wrapping_add(1);
            let cancel = CancellationToken::new();
            plan.pending = Some((self.id, cancel.clone()));
            return Some(Outbound {
                request: self.id,
                target,
                route,
                // Rotate the first candidate across attempts even if the driver is busy.
                batch: addresses
                    .iter()
                    .copied()
                    .cycle()
                    .skip_while(|a| *a != route)
                    .take(addresses.len().min(super::join::PARALLEL))
                    .collect(),
                deferred: false,
                cancel,
            });
        }
        None
    }

    pub(super) fn finished(&mut self, dial: &Outbound) -> bool {
        let Some(plan) = self.peers.get_mut(&dial.target.peer) else {
            return false;
        };
        if !matches!(&plan.pending,Some((id,_)) if *id==dial.request) {
            return false;
        }
        plan.pending = None;
        if !plan.connected() {
            // The driver had no capacity to start a dial. Retry once at
            // the normal pace so a busy source cannot block other routes.
            plan.retry = (dial.deferred && plan.retry.is_none()).then_some(dial.route);
            let wake = plan.due;
            plan.schedule();
            if let Some(prompt) = wake {
                plan.due = plan.due.map(|due| due.min(prompt));
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
