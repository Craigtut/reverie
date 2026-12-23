//! Reserve before accepting or dialing. Every reservation lives through
//! draining. Only the endpoint owner resets the mapping ledger, after close.
use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use super::{Error, Result, policy::MAX_PEERS};
use crate::PeerId;
use tokio::time::Instant;

pub(super) const HANDSHAKES: usize = 32;
const PER_SOURCE: usize = 4;
const RESERVED: usize = 4;
const SOURCES: usize = 256;
pub(super) const REPLACE_AT: usize = 128;
pub(super) const MAX_UNTRUSTED: usize = 256;
pub(super) const COOLDOWN: Duration = Duration::from_secs(600);
pub(super) const DEADLINE: Duration = Duration::from_secs(10);
pub(super) const MAX_FRAME: usize = 8 << 20;
const PEER_BYTES: usize = 16 << 20;
const TOTAL_BYTES: usize = 64 << 20;

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Counts {
    pub(crate) unadmitted: usize,
    pub(crate) active: usize,
    pub(crate) draining: usize,
    pub(crate) rejected_keys: usize,
    pub(crate) uncertain: usize,
    pub(crate) buffered: usize,
    pub(crate) refused: u64,
}

struct Bucket {
    credit: Duration,
    last: Instant,
    interval: Duration,
    burst: u32,
}

impl Bucket {
    fn new(rate: u32, burst: u32) -> Self {
        let interval = Duration::from_secs(1) / rate;
        Self {
            credit: interval * burst,
            last: Instant::now(),
            interval,
            burst,
        }
    }

    fn take(&mut self, now: Instant) -> Result<()> {
        self.credit = (self.credit + now.saturating_duration_since(self.last))
            .min(self.interval * self.burst);
        self.last = now;
        self.credit = self
            .credit
            .checked_sub(self.interval)
            .ok_or(Error::Deferred)?;
        Ok(())
    }
}

// Pinned outgoing retries and other handshakes share the total, but
// neither class can fill it alone. Keep the charge through native drain.
#[derive(Default)]
struct Slots {
    pinned: usize,
    other: usize,
}

impl Slots {
    fn full(&self, pinned: bool, limit: usize, reserve: usize) -> bool {
        let used = if pinned { self.pinned } else { self.other };
        self.pinned + self.other >= limit || used >= limit - reserve
    }

    fn class(&mut self, pinned: bool) -> &mut usize {
        if pinned {
            &mut self.pinned
        } else {
            &mut self.other
        }
    }
}

struct Source {
    bucket: Bucket,
    slots: Slots,
}

struct Ledger {
    incoming: Bucket,
    sources: HashMap<IpAddr, Source>,
    slots: Slots,
    // Keep the original pins separate. Later grants cannot free the
    // mappings of retired identities until the native endpoint is gone.
    pins: HashSet<PeerId>,
    others: HashSet<PeerId>,
    rejected: HashSet<PeerId>,
    pending: usize,
    bytes: HashMap<PeerId, usize>,
    counts: Counts,
}

impl Ledger {
    fn make_room(&mut self, ip: IpAddr, reserved: bool, now: Instant) -> Result<()> {
        let cap = if reserved {
            SOURCES
        } else {
            SOURCES - RESERVED
        };
        if self.sources.len() < cap || self.sources.contains_key(&ip) {
            return Ok(());
        }
        self.sources.retain(|_, row| {
            row.slots.pinned != 0
                || row.slots.other != 0
                || now.saturating_duration_since(row.bucket.last) < Duration::from_secs(2)
        });
        (self.sources.len() < cap)
            .then_some(())
            .ok_or(Error::Deferred)
    }
}

#[derive(Clone)]
pub(super) struct Budget(Arc<Mutex<Ledger>>);

impl Default for Budget {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Ledger {
            incoming: Bucket::new(8, 16),
            sources: HashMap::new(),
            slots: Slots::default(),
            pins: HashSet::new(),
            others: HashSet::new(),
            rejected: HashSet::new(),
            pending: 0,
            bytes: HashMap::new(),
            counts: Counts::default(),
        })))
    }
}

impl Budget {
    pub(super) fn snapshot(&self) -> Counts {
        self.0.lock().unwrap().counts
    }

    pub(super) fn refusal(&self) {
        let mut book = self.0.lock().unwrap();
        book.counts.refused = book.counts.refused.saturating_add(1);
    }

    pub(super) fn reset_mappings(&self) {
        let mut book = self.0.lock().unwrap();
        debug_assert_eq!(
            book.pending + book.counts.unadmitted + book.counts.active + book.counts.draining,
            0
        );
        book.pins.clear();
        book.others.clear();
        book.rejected.clear();
        book.counts.rejected_keys = 0;
        book.counts.uncertain = 0;
    }

    pub(super) fn replacement_due(&self) -> bool {
        let book = self.0.lock().unwrap();
        let mappings = book.others.len() + book.counts.uncertain;
        // Only the supervisor starts handshakes. Excluding pending work
        // also prevents promotion between an idle check and retirement.
        let idle = book.counts.active == 0 && book.counts.unadmitted == 0;
        mappings >= MAX_UNTRUSTED || (mappings >= REPLACE_AT && idle)
    }

    /// Rate-limit both the first packet and the validated retry.
    pub(super) fn incoming(&self, ip: IpAddr) -> Result<()> {
        let mut book = self.0.lock().unwrap();
        let now = Instant::now();
        book.incoming.take(now)?;
        book.make_room(ip, false, now)?;
        book.sources
            .entry(ip)
            .or_insert_with(Source::new)
            .bucket
            .take(now)
    }

    /// A remote key is unknown until TLS completes, even at a familiar IP.
    /// Reserve four global places and one per IP for each class. Otherwise
    /// retries to a sleeping device can block its own dial on return.
    pub(super) fn reserve(&self, ip: IpAddr, pinned_dial: Option<PeerId>) -> Result<Permit> {
        let mut book = self.0.lock().unwrap();
        let reserved = pinned_dial.is_some();
        if book.slots.full(reserved, HANDSHAKES, RESERVED)
            || book
                .sources
                .get(&ip)
                .is_some_and(|s| s.slots.full(reserved, PER_SOURCE, 1))
        {
            return Err(Error::Deferred);
        }
        book.make_room(ip, reserved, Instant::now())?;
        let unknown = match pinned_dial {
            Some(peer) if book.others.contains(&peer) || book.pins.contains(&peer) => false,
            Some(peer) if book.pins.len() < MAX_PEERS => {
                book.pins.insert(peer);
                false
            }
            _ => true,
        };
        if unknown {
            if book.others.len() + book.pending + book.counts.uncertain >= MAX_UNTRUSTED {
                return Err(Error::Deferred);
            }
            book.pending += 1;
        }
        *book.slots.class(reserved) += 1;
        *book
            .sources
            .entry(ip)
            .or_insert_with(Source::new)
            .slots
            .class(reserved) += 1;
        book.counts.unadmitted += 1;
        Ok(Permit {
            budget: self.clone(),
            ip,
            stage: Stage::Pending,
            pinned: reserved,
            unknown,
            peer: None,
        })
    }

    pub(super) fn charge(&self, peer: PeerId, bytes: usize) -> Result<Charge> {
        if bytes == 0 || bytes > MAX_FRAME {
            return Err(Error::Limit);
        }
        let mut book = self.0.lock().unwrap();
        if book.counts.buffered > TOTAL_BYTES - bytes
            || book.bytes.get(&peer).copied().unwrap_or_default() > PEER_BYTES - bytes
            || (!book.bytes.contains_key(&peer) && book.bytes.len() >= MAX_UNTRUSTED + MAX_PEERS)
        {
            return Err(Error::Limit);
        }
        *book.bytes.entry(peer).or_default() += bytes;
        book.counts.buffered += bytes;
        Ok(Charge {
            budget: self.clone(),
            peer,
            bytes,
        })
    }
}

impl Source {
    fn new() -> Self {
        Self {
            bucket: Bucket::new(2, 4),
            slots: Slots::default(),
        }
    }
}

pub(super) struct Charge {
    budget: Budget,
    peer: PeerId,
    bytes: usize,
}

impl Drop for Charge {
    fn drop(&mut self) {
        let mut book = self.budget.0.lock().unwrap();
        book.counts.buffered -= self.bytes;
        let remaining = book.bytes.get_mut(&self.peer).unwrap();
        *remaining -= self.bytes;
        if *remaining == 0 {
            book.bytes.remove(&self.peer);
        }
    }
}

enum Stage {
    Pending,
    Active,
    Draining,
}

pub(super) struct Permit {
    budget: Budget,
    ip: IpAddr,
    stage: Stage,
    pinned: bool,
    unknown: bool,
    peer: Option<PeerId>,
}

impl Permit {
    pub(super) fn identified(&mut self, peer: PeerId) {
        let mut book = self.budget.0.lock().unwrap();
        if self.unknown {
            self.unknown = false;
            book.pending -= 1;
            if !book.pins.contains(&peer) {
                book.others.insert(peer);
            }
        }
        self.peer = Some(peer);
    }

    pub(super) fn activate(&mut self) -> Result<()> {
        let mut book = self.budget.0.lock().unwrap();
        if !matches!(self.stage, Stage::Pending) || book.counts.active >= MAX_PEERS {
            return Err(Error::Deferred);
        }
        book.counts.unadmitted -= 1;
        book.counts.active += 1;
        self.stage = Stage::Active;
        Ok(())
    }

    pub(super) fn drain(&mut self) {
        let mut book = self.budget.0.lock().unwrap();
        match self.stage {
            Stage::Pending => {
                book.counts.unadmitted -= 1;
                if let Some(peer) = self.peer {
                    book.rejected.insert(peer);
                    book.counts.rejected_keys = book.rejected.len();
                }
            }
            Stage::Active => book.counts.active -= 1,
            Stage::Draining => return,
        }
        book.counts.draining += 1;
        self.stage = Stage::Draining;
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut book = self.budget.0.lock().unwrap();
        if self.unknown {
            // Cancellation can race native registration. Never return this
            // potential mapping to the pool before replacing the endpoint.
            book.pending -= 1;
            book.counts.uncertain += 1;
        }
        match self.stage {
            Stage::Pending => book.counts.unadmitted -= 1,
            Stage::Active => book.counts.active -= 1,
            Stage::Draining => book.counts.draining -= 1,
        }
        *book.slots.class(self.pinned) -= 1;
        *book
            .sources
            .get_mut(&self.ip)
            .unwrap()
            .slots
            .class(self.pinned) -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn ip(n: u8) -> IpAddr {
        Ipv4Addr::new(10, 0, 0, n).into()
    }

    #[test]
    fn i9_generation_keeps_distinct_keys_until_verified_replacement() {
        let budget = Budget::default();
        let peer = PeerId([1; 32]);
        let bytes = budget.charge(peer, 64).unwrap();
        for i in 0..MAX_UNTRUSTED {
            // After the last slot, even a repeated inbound key costs a
            // reservation until TLS reveals which peer it is.
            let repeats = if i + 1 == MAX_UNTRUSTED { 1 } else { 2 };
            for _ in 0..repeats {
                let mut slot = budget.reserve(ip(1), None).unwrap();
                slot.identified(PeerId([i as u8; 32]));
                slot.drain();
            }
            assert_eq!(budget.snapshot().rejected_keys, i + 1);
            assert_eq!(budget.replacement_due(), i + 1 >= REPLACE_AT);
            if i + 1 == REPLACE_AT {
                let mut pending = budget.reserve(ip(1), Some(peer)).unwrap();
                assert!(!budget.replacement_due());
                pending.activate().unwrap();
                assert!(!budget.replacement_due());
                pending.drain();
                assert!(budget.replacement_due());
            }
        }
        assert!(budget.reserve(ip(1), None).is_err());
        assert!(
            budget
                .reserve(ip(1), Some(PeerId(std::array::from_fn(|i| i as u8))))
                .is_ok()
        );
        budget.reset_mappings();
        assert_eq!(budget.snapshot().buffered, 64);
        assert_eq!(budget.snapshot().rejected_keys, 0);
        assert!(budget.reserve(ip(1), None).is_ok());
        assert_eq!(budget.snapshot().uncertain, 1);
        drop(bytes);
        assert_eq!(budget.snapshot().buffered, 0);
    }

    #[test]
    fn i9_per_ip_and_global_capacity_include_drain_and_reserved_dials() {
        let budget = Budget::default();
        let mut pending = Vec::new();
        for i in 0..HANDSHAKES - RESERVED {
            let mut slot = budget.reserve(ip((i / 3) as u8), None).unwrap();
            if i % 2 == 0 {
                slot.drain();
            }
            pending.push(slot);
            if i == 2 {
                assert!(budget.reserve(ip(0), None).is_err());
            }
        }
        assert!(budget.reserve(ip(100), None).is_err());
        for i in 0..RESERVED as u8 {
            pending.push(budget.reserve(ip(i), Some(PeerId([i; 32]))).unwrap());
            assert!(budget.reserve(ip(i), Some(PeerId([i; 32]))).is_err());
        }
        assert!(budget.reserve(ip(101), Some(PeerId([100; 32]))).is_err());
        let stats = budget.snapshot();
        assert_eq!(stats.unadmitted + stats.draining, HANDSHAKES);
        drop(pending);
        let stats = budget.snapshot();
        assert_eq!(stats.unadmitted + stats.draining, 0);
    }

    #[test]
    fn i9_pinned_dials_leave_space_for_returning_devices() {
        let budget = Budget::default();
        let peer = PeerId([1; 32]);
        let mut held = Vec::new();
        for i in 0..HANDSHAKES - RESERVED {
            let mut permit = budget.reserve(ip((i / 3) as u8), Some(peer)).unwrap();
            permit.identified(peer);
            permit.drain();
            held.push(permit);
            if i == 2 {
                assert!(budget.reserve(ip(0), Some(peer)).is_err());
                assert!(budget.reserve(ip(0), None).is_ok());
            }
        }
        assert!(budget.reserve(ip(100), Some(peer)).is_err());
        for i in 0..RESERVED as u8 {
            held.push(budget.reserve(ip(i), None).unwrap());
            assert!(budget.reserve(ip(i), None).is_err());
        }
        assert!(budget.reserve(ip(100), None).is_err());
        drop(held);
        assert!(budget.reserve(ip(0), Some(peer)).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn i9_rate_buckets_refill_without_forgetting_busy_sources() {
        let budget = Budget::default();
        for _ in 0..4 {
            budget.incoming(ip(0)).unwrap();
        }
        assert!(budget.incoming(ip(0)).is_err());
        for i in 1..=11 {
            budget.incoming(ip(i)).unwrap();
        }
        assert!(budget.incoming(ip(12)).is_err());
        tokio::time::advance(Duration::from_millis(125)).await;
        assert!(budget.incoming(ip(0)).is_err());
        tokio::time::advance(Duration::from_millis(375)).await;
        assert!(budget.incoming(ip(0)).is_ok());
        assert!(budget.incoming(ip(0)).is_err());
        // A rotating set of source claims cannot expand the table.
        for i in 0..(SOURCES - RESERVED) {
            drop(budget.reserve(ip(i as u8), Some(PeerId([1; 32]))).unwrap());
        }
        assert!(budget.incoming(ip(253)).is_err());
        let held = budget.reserve(ip(254), Some(PeerId([1; 32]))).unwrap();
        tokio::time::advance(Duration::from_secs(2)).await;
        budget.incoming(ip(253)).unwrap();
        assert!(budget.0.lock().unwrap().sources.contains_key(&ip(254)));
        drop(held);
    }

    #[test]
    fn i9_global_and_peer_byte_caps_are_checked_before_allocating() {
        let budget = Budget::default();
        let mut held = Vec::new();
        assert!(budget.charge(PeerId([0; 32]), usize::MAX).is_err());
        for n in 0..4 {
            let id = PeerId([n; 32]);
            held.push(budget.charge(id, MAX_FRAME).unwrap());
            held.push(budget.charge(id, MAX_FRAME).unwrap());
            assert!(budget.charge(id, 1).is_err());
        }
        assert_eq!(budget.snapshot().buffered, TOTAL_BYTES);
        assert!(budget.charge(PeerId([5; 32]), 1).is_err());
        drop(held);
        assert_eq!(budget.snapshot().buffered, 0);
    }
}
