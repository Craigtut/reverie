//! One non-clonable revoker per pairing. A new selection cancels previous
//! waiters outside the mutex. No callback can take a permit away with it.
use std::sync::{Arc, Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use super::{Error, Result};
use crate::{ConnectionId, PairingId};

mod slot;

use slot::Slot;

#[derive(Clone, Default)]
pub(crate) struct Epoch(Arc<RwLock<bool>>);

impl Epoch {
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn retire(&self) {
        *self.0.write().unwrap_or_else(|err| err.into_inner()) = true;
    }

    pub(super) fn reserve<T>(&self, step: impl FnOnce() -> Result<T>) -> Result<T> {
        let retired = self.0.read().map_err(|_| Error::Retired)?;
        if *retired {
            return Err(Error::Retired);
        }
        step()
    }
}

struct Winner {
    preferred: bool,
    connection: ConnectionId,
    stopped: CancellationToken,
    epoch: Epoch,
}

/// A contender may exchange control frames but cannot replace a live
/// connection until the entire admission exchange has succeeded.
pub(super) struct Admission {
    slot: Arc<Slot<Arc<Winner>>>,
    network: Epoch,
    preferred: bool,
}

pub(crate) struct Revoker {
    retired: CancellationToken,
    pairing: PairingId,
    slot: Arc<Slot<Arc<Winner>>>,
}

#[derive(Clone)]
pub(crate) struct Lease {
    slot: Arc<Slot<Arc<Winner>>>,
    winner: Arc<Winner>,
}

impl Revoker {
    pub(crate) fn new(pairing: PairingId) -> Self {
        Self {
            pairing,
            retired: CancellationToken::new(),
            slot: Arc::new(Slot::new()),
        }
    }

    pub(super) fn contend(
        &self,
        pairing: PairingId,
        preferred: bool,
        network: Epoch,
    ) -> Result<Admission> {
        if self.pairing != pairing {
            return Err(Error::Retired);
        }
        Ok(Admission {
            slot: self.slot.clone(),
            preferred,
            network,
        })
    }

    pub(crate) async fn retired(&self) {
        self.retired.cancelled().await
    }

    pub(crate) fn revoke(&self) {
        if let Some(winner) = self.slot.retire() {
            winner.stopped.cancel();
        }
        self.retired.cancel();
    }
}

impl Admission {
    fn replaces(&self, current: &Winner) -> bool {
        current.stopped.is_cancelled() || (self.preferred && !current.preferred)
    }

    pub(super) fn reserve<T>(&self, step: impl FnOnce() -> T) -> Result<T> {
        self.network.reserve(|| {
            self.slot
                .reserve(|current| current.is_none_or(|old| self.replaces(old)).then(step))
                .ok_or(Error::Retired)
        })
    }

    pub(super) fn select(
        &self,
        connection: ConnectionId,
        epoch: Epoch,
        stopped: CancellationToken,
    ) -> Result<Lease> {
        let winner = Arc::new(Winner {
            preferred: self.preferred,
            connection,
            stopped,
            epoch,
        });
        // Network invalidation waits only for this synchronous handoff.
        // Established leases outlive network changes.
        let old = winner.epoch.reserve(|| {
            self.network.reserve(|| {
                if winner.stopped.is_cancelled() {
                    return Err(Error::Retired);
                }
                self.slot
                    .install(winner.clone(), |old| self.replaces(old))
                    .map_err(|_| Error::Retired)
            })
        })?;
        if let Some(old) = old {
            old.stopped.cancel();
        }
        Ok(Lease {
            slot: self.slot.clone(),
            winner,
        })
    }
}

impl Drop for Revoker {
    fn drop(&mut self) {
        self.revoke();
    }
}

impl Lease {
    pub(crate) fn retired(&self) -> bool {
        self.slot.reserve(|_| Some(())).is_none()
    }

    pub(crate) fn disconnect(&self) {
        self.winner.stopped.cancel();
    }

    pub(crate) async fn closed(&self) {
        self.winner.stopped.cancelled().await;
    }

    pub(crate) fn connection(&self) -> ConnectionId {
        self.winner.connection
    }

    /// For a single synchronous nonblocking handoff. The epoch lock is
    /// outside the grant lock so replacement can wait for all prior steps.
    pub(crate) fn try_reserve<T>(&self, step: impl FnOnce() -> T) -> Result<T> {
        self.winner.epoch.reserve(|| {
            self.slot
                .reserve(|current| {
                    let current = current?;
                    (Arc::ptr_eq(current, &self.winner) && !current.stopped.is_cancelled())
                        .then(step)
                })
                .ok_or(Error::Retired)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            Barrier,
            atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
        },
        thread,
    };

    const PAIR: PairingId = PairingId([1; 16]);

    #[test]
    fn i6_winner_replacement_and_retirement_are_permanent() {
        let gate = Revoker::new(PAIR);
        let select = |pair, preferred| {
            gate.contend(pair, preferred, Epoch::default())?.select(
                ConnectionId([2; 16]),
                Epoch::default(),
                CancellationToken::new(),
            )
        };
        assert!(select(PairingId([9; 16]), false).is_err());
        let old = select(PAIR, false).unwrap();
        let current = select(PAIR, true).unwrap();
        assert!(old.try_reserve(|| ()).is_err());
        assert!(current.try_reserve(|| ()).is_ok());
        gate.revoke();
        assert!(current.try_reserve(|| ()).is_err());
        assert!(select(PAIR, true).is_err());
    }

    #[test]
    fn i5_stale_preferred_admission_cannot_displace_a_new_winner() {
        let gate = Revoker::new(PAIR);
        let network = Epoch::default();
        let stale = gate.contend(PAIR, true, network.clone()).unwrap();
        stale.reserve(|| ()).unwrap();
        network.retire();
        let winner = gate
            .contend(PAIR, false, Epoch::default())
            .unwrap()
            .select(
                ConnectionId([1; 16]),
                Epoch::default(),
                CancellationToken::new(),
            )
            .unwrap();
        assert_eq!(stale.reserve(|| ()), Err(Error::Retired));
        assert!(
            stale
                .select(
                    ConnectionId([2; 16]),
                    Epoch::default(),
                    CancellationToken::new()
                )
                .is_err()
        );
        winner.try_reserve(|| ()).unwrap();
    }

    #[test]
    fn i6_revoke_joins_in_flight_reservations_and_blocks_new_ones() {
        let gate = Revoker::new(PAIR);
        let lease = gate
            .contend(PAIR, false, Epoch::default())
            .unwrap()
            .select(
                ConnectionId([2; 16]),
                Epoch::default(),
                CancellationToken::new(),
            )
            .unwrap();
        let barrier = Barrier::new(9);
        let running = AtomicUsize::new(0);
        let done = AtomicBool::new(false);
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    barrier.wait();
                    for _ in 0..10_000 {
                        let _ = lease.try_reserve(|| {
                            running.fetch_add(1, SeqCst);
                            assert!(!done.load(SeqCst));
                            running.fetch_sub(1, SeqCst);
                        });
                    }
                });
            }
            barrier.wait();
            thread::yield_now();
            gate.revoke();
            done.store(true, SeqCst);
            assert_eq!(running.load(SeqCst), 0);
        });
    }
}
