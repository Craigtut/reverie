//! Only the local controller can install an attempt. Handles are tied to
//! one allocation, so a late reply cannot affect a replacement attempt.
use std::{
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{sync::watch, time::Instant};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroize;

use super::trust::{Binding, Outcome, Record, State as RowState};
use crate::{
    AttemptId, ConnectionId, PairingId, PeerId,
    driver::{Error, Result},
    wire::{
        self,
        invite::{Invitation, LIFETIME},
        profile::Enrollment,
        transcript::{Transcript, verify},
    },
};

pub(super) fn now() -> Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| Error::Timeout)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Open,
    Claimed,
    Reviewing,
    Approved,
    Saving,
    /// The adapter has crossed its commit boundary. Wait for the writer.
    Writing,
    /// Active locally. The original exchange is still finishing.
    Saved,
    /// Inspect the store. A previous successful activation remains in saved.
    Uncertain,
    Done,
    Cancelled,
    Failed,
    Expired,
}

#[derive(Clone, Copy)]
pub struct Status {
    pub revision: u64,
    pub attempt: Option<AttemptId>,
    pub phase: Phase,
    /// Candidate ID, including a write whose durability is unknown.
    pub pairing: Option<PairingId>,
    /// Set only when local activation is known to be durable.
    pub saved: Option<PairingId>,
    /// Durable evidence of the peer's authenticated activation message.
    pub peer_confirmed: bool,
}

/// Stays bound to this specific attempt even when the next one starts.
/// Dropping a receiver has no effect on the ceremony.
#[derive(Clone)]
pub struct AttemptProgress(watch::Receiver<Status>);

impl AttemptProgress {
    pub fn snapshot(&self) -> Status {
        *self.0.borrow()
    }

    pub async fn changed(&mut self) -> Result<Status> {
        self.0.changed().await.map_err(|_| Error::Retired)?;
        Ok(*self.0.borrow_and_update())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Review {
    pub attempt: AttemptId,
    pub peer: PeerId,
    pub enrollment: Enrollment,
    pub binding: Binding,
    pub number: u32,
    pub expires: u64,
    connection: ConnectionId,
    digest: [u8; 32],
    token: [u8; 32],
}

impl Drop for Review {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

struct State {
    phase: Phase,
    interrupted: Option<Phase>,
    invitation: Option<Invitation>,
    review: Option<Review>,
    connection: Option<ConnectionId>,
}

pub(super) struct Attempt {
    pub(super) id: AttemptId,
    pub(super) expires: u64,
    pub(super) until: Instant,
    pub(super) host: PeerId,
    pub(super) stop: CancellationToken,
    stop_io: CancellationToken,
    state: Mutex<State>,
    progress: watch::Sender<Status>,
    changes: watch::Sender<Status>,
}

#[derive(Default)]
struct Slot {
    current: Option<Arc<Attempt>>,
    // Keep only public IDs and deadlines. A delayed cancel must never
    // refer to another import of a still-live invitation.
    used: Vec<(AttemptId, u64)>,
}

pub(crate) struct Attempts {
    slot: Mutex<Slot>,
    changes: watch::Sender<Status>,
}

impl Default for Attempts {
    fn default() -> Self {
        let (changes, _) = watch::channel(Status {
            revision: 0,
            attempt: None,
            phase: Phase::Idle,
            saved: None,
            pairing: None,
            peer_confirmed: false,
        });
        Self {
            slot: Mutex::default(),
            changes,
        }
    }
}

impl Attempts {
    pub(crate) fn status(&self) -> watch::Receiver<Status> {
        self.changes.subscribe()
    }

    /// Includes a just-finished attempt until another local action replaces it.
    pub(super) fn latest(&self, attempt: &Arc<Attempt>) -> bool {
        self.slot
            .lock()
            .unwrap()
            .current
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, attempt))
    }

    pub(super) fn open(&self, invite: Invitation) -> Result<Arc<Attempt>> {
        let mut slot = self.slot.lock().unwrap();
        if let Some(old) = slot.current.as_ref() {
            let mut state = old.state.lock().unwrap();
            if state.phase == Phase::Uncertain {
                return Err(Error::Uncertain);
            }
            if old.valid(&mut state).is_ok() || !old.stop.is_cancelled() {
                return Err(Error::Policy);
            }
        }
        let now = now()?;
        let left = invite.expires.saturating_sub(now);
        if !(1..=LIFETIME).contains(&left) {
            return Err(Error::Timeout);
        }
        slot.used.retain(|(_, expires)| *expires > now);
        if slot.used.iter().any(|(id, _)| *id == invite.attempt) {
            return Err(Error::Retired);
        }
        // These are local Add a device actions, never discovery events.
        if slot.used.len() >= 128 {
            return Err(Error::Deferred);
        }
        slot.used.push((invite.attempt, invite.expires));
        let stop = CancellationToken::new();
        let attempt = Arc::new(Attempt {
            id: invite.attempt,
            expires: invite.expires,
            host: invite.host,
            until: Instant::now() + Duration::from_secs(left),
            stop_io: stop.child_token(),
            stop,
            state: Mutex::new(State {
                phase: Phase::Open,
                interrupted: None,
                invitation: Some(invite),
                review: None,
                connection: None,
            }),
            progress: watch::channel(*self.changes.borrow()).0,
            changes: self.changes.clone(),
        });
        slot.current = Some(attempt.clone());
        attempt.publish(Phase::Open);
        Ok(attempt)
    }

    pub(super) fn current(&self) -> Result<Arc<Attempt>> {
        let attempt = self
            .slot
            .lock()
            .unwrap()
            .current
            .clone()
            .ok_or(Error::Policy)?;
        attempt.check()?;
        Ok(attempt)
    }

    pub(crate) fn cancel(&self, id: AttemptId) -> Result<AttemptProgress> {
        let slot = self.slot.lock().unwrap();
        let current = slot.current.as_ref().ok_or(Error::Retired)?;
        if current.id != id {
            return Err(Error::Retired);
        }
        let mut state = current.state.lock().unwrap();
        if current.stop.is_cancelled()
            && !matches!(state.phase, Phase::Done | Phase::Uncertain | Phase::Failed)
        {
            return Err(Error::Retired);
        }
        current.finish(&mut state, Phase::Cancelled);
        Ok(current.progress())
    }

    pub(crate) fn network_changed(&self) {
        if let Some(current) = self.slot.lock().unwrap().current.as_ref() {
            current.end(Phase::Cancelled, None);
        }
    }

    #[cfg(test)]
    pub(crate) fn review(&self) -> Result<Review> {
        self.review_with_progress().map(|(review, _)| review)
    }

    pub(super) fn review_with_progress(&self) -> Result<(Review, AttemptProgress)> {
        let attempt = self.current()?;
        let mut state = attempt.state.lock().unwrap();
        attempt.valid(&mut state)?;
        let review = state.review.clone().ok_or(Error::Policy)?;
        Ok((review, attempt.progress()))
    }

    pub(crate) fn approve(&self, review: Review) -> Result<AttemptProgress> {
        self.decide(review, true)
    }

    pub(super) fn decide(&self, review: Review, approve: bool) -> Result<AttemptProgress> {
        let attempt = self.current()?;
        let mut state = attempt.state.lock().unwrap();
        attempt.valid(&mut state)?;
        if state.phase != Phase::Reviewing || state.review.as_ref() != Some(&review) {
            return Err(Error::Policy);
        }
        if !approve {
            attempt.finish(&mut state, Phase::Cancelled);
            return Ok(attempt.progress());
        }
        state.review = None;
        state.phase = Phase::Approved;
        attempt.publish(Phase::Approved);
        Ok(attempt.progress())
    }
}

impl Attempt {
    fn progress(&self) -> AttemptProgress {
        AttemptProgress(self.progress.subscribe())
    }

    fn publish(&self, phase: Phase) {
        self.update(phase, |_| {});
    }

    fn update(&self, phase: Phase, change: impl FnOnce(&mut Status)) {
        let mut status = *self.progress.borrow();
        status.revision += 1;
        status.phase = phase;
        status.attempt = Some(self.id);
        if phase == Phase::Open {
            status.pairing = None;
            status.saved = None;
            status.peer_confirmed = false;
        }
        change(&mut status);
        self.progress.send_replace(status);
        self.changes.send_replace(status);
    }

    fn finish(&self, state: &mut State, phase: Phase) {
        if self.stop.is_cancelled() {
            return;
        }
        // Do not release the slot or overwrite a writer's result. During a
        // non-final write this also prevents the next transition.
        if state.phase == Phase::Writing
            || (state.phase == Phase::Saved && matches!(phase, Phase::Cancelled | Phase::Expired))
        {
            state.interrupted.get_or_insert(phase);
            self.stop_io.cancel();
            return;
        }
        state.invitation = None;
        state.review = None;
        state.phase = if state.phase == Phase::Saved {
            Phase::Done
        } else {
            phase
        };
        self.stop.cancel();
        self.publish(state.phase);
    }

    pub(super) fn end(&self, phase: Phase, saved: Option<PairingId>) {
        let mut state = self.state.lock().unwrap();
        debug_assert!(saved.is_none() || self.progress.borrow().saved == saved);
        self.finish(&mut state, phase);
    }

    fn valid(&self, state: &mut State) -> Result<()> {
        if self.stop.is_cancelled() || state.interrupted.is_some() {
            return Err(Error::Cancelled);
        }
        if Instant::now() >= self.until || !now().is_ok_and(|t| t < self.expires) {
            self.finish(state, Phase::Expired);
            return Err(Error::Timeout);
        }
        Ok(())
    }

    pub(super) fn check(&self) -> Result<()> {
        self.valid(&mut self.state.lock().unwrap())
    }

    pub(super) fn display(
        &self,
        protocols: &crate::driver::policy::Protocols,
        network: crate::Network,
    ) -> Result<zeroize::Zeroizing<String>> {
        let mut state = self.state.lock().unwrap();
        self.valid(&mut state)?;
        if state.phase != Phase::Open {
            return Err(Error::Retired);
        }
        state
            .invitation
            .as_ref()
            .ok_or(Error::Retired)?
            .display(protocols, network)
    }

    pub(super) fn join_proof(&self, tx: &Transcript, profile: &[u8]) -> Result<wire::Bytes> {
        let mut state = self.state.lock().unwrap();
        self.valid(&mut state)?;
        let secret = state.invitation.take().ok_or(Error::Policy)?.secret;
        Ok(tx.proof(&secret, profile))
    }

    pub(super) fn claim(
        self: &Arc<Self>,
        tx: &Transcript,
        proof: Option<(&[u8], &[u8])>,
        disconnected: CancellationToken,
    ) -> Result<Guard> {
        let mut state = self.state.lock().unwrap();
        self.valid(&mut state)?;
        if state.phase != Phase::Open || disconnected.is_cancelled() {
            return Err(Error::Policy);
        }
        if let Some((message, profile)) = proof {
            let secret = state.invitation.take().ok_or(Error::Policy)?.secret;
            if verify(message, &tx.proof(&secret, profile)).is_err() {
                self.finish(&mut state, Phase::Failed);
                return Err(Error::Authentication);
            }
        } else if state.invitation.is_some() {
            return Err(Error::Policy);
        }
        state.phase = Phase::Claimed;
        state.connection = Some(tx.connection);
        self.publish(Phase::Claimed);
        Ok(Guard {
            attempt: self.clone(),
            connection: tx.connection,
            disconnected,
        })
    }
}

#[derive(Clone)]
pub(super) struct Guard {
    pub(super) attempt: Arc<Attempt>,
    connection: ConnectionId,
    disconnected: CancellationToken,
}

impl Guard {
    /// Cancel the wait for the other participant, never a trust writer.
    /// The durable outcome must be observed even when the user leaves.
    pub(super) async fn network<T>(&self, io: impl Future<Output = Result<T>>) -> Result<T> {
        tokio::select! {
            biased;
            _ = self.attempt.stop_io.cancelled() => Err(Error::Cancelled),
            _ = tokio::time::sleep_until(self.attempt.until) => {
                self.attempt.end(Phase::Expired, None);
                Err(Error::Timeout)
            }
            result = io => result,
            _ = self.disconnected.cancelled() => Err(Error::Offline),
        }
    }

    pub(super) fn expires(&self) -> u64 {
        self.attempt.expires
    }

    fn verify(&self, state: &mut State, expected: Phase) -> Result<()> {
        self.attempt.valid(state)?;
        if state.phase != expected
            || state.connection != Some(self.connection)
            || self.disconnected.is_cancelled()
        {
            return Err(Error::Retired);
        }
        Ok(())
    }

    /// Called synchronously by the adapter after all reversible preparation.
    /// Only this state transition races cancellation. Never hold the attempt
    /// lock over storage I/O.
    pub(super) fn begin_write(&self, row: &Record, confirming: bool) -> Result<()> {
        let mut state = self.attempt.state.lock().unwrap();
        let expected = if confirming {
            Phase::Saved
        } else {
            Phase::Saving
        };
        let prior = self.attempt.progress.borrow().pairing;
        if (row.state == RowState::Pending && prior.is_some())
            || (row.state != RowState::Pending && prior != Some(row.pairing))
        {
            return Err(Error::Retired);
        }
        self.verify(&mut state, expected)?;
        state.phase = Phase::Writing;
        self.attempt
            .update(Phase::Writing, |s| s.pairing = Some(row.pairing));
        Ok(())
    }

    /// The writer owns publication even when the original waiter is gone.
    pub(super) fn written(&self, row: &Record, outcome: Outcome) {
        let mut state = self.attempt.state.lock().unwrap();
        if self.attempt.stop.is_cancelled() {
            return;
        }
        if outcome == Outcome::Unknown {
            state.phase = Phase::Uncertain;
            state.invitation = None;
            state.review = None;
            self.attempt.stop.cancel();
            self.attempt
                .update(Phase::Uncertain, |s| s.pairing = Some(row.pairing));
        } else if self.attempt.progress.borrow().saved.is_some()
            || (outcome == Outcome::Committed && row.state == RowState::Active)
        {
            state.phase = Phase::Saved;
            self.attempt.update(Phase::Saved, |s| {
                s.saved = Some(row.pairing);
                s.peer_confirmed = outcome == Outcome::Committed && row.peer_confirmed;
            });
        } else {
            state.phase = Phase::Saving;
            if outcome == Outcome::Failed {
                self.attempt.finish(&mut state, Phase::Failed);
            } else if let Some(phase) = state.interrupted {
                self.attempt.finish(&mut state, phase);
            } else {
                self.attempt.publish(Phase::Saving);
            }
        }
    }

    /// Keep the final write alive until normal peer shutdown. Closure is
    /// never evidence of activation. An unresponsive peer cannot extend
    /// the original deadline or hold the slot indefinitely.
    pub(super) async fn drain_notification(&self) {
        let until = self
            .attempt
            .until
            .min(Instant::now() + Duration::from_secs(3));
        tokio::select! {
            _ = self.disconnected.cancelled() => {},
            _ = self.attempt.stop_io.cancelled() => {},
            _ = tokio::time::sleep_until(until) => {},
        }
    }

    pub(super) fn notifying(&self) -> Result<()> {
        self.verify(&mut self.attempt.state.lock().unwrap(), Phase::Saved)
    }

    pub(super) async fn confirm(
        &self,
        peer: PeerId,
        enrollment: Enrollment,
        binding: Binding,
        digest: [u8; 32],
        number: u32,
    ) -> Result<()> {
        let mut changes = self.attempt.changes.subscribe();
        {
            let mut state = self.attempt.state.lock().unwrap();
            self.verify(&mut state, Phase::Claimed)?;
            state.review = Some(Review {
                attempt: self.attempt.id,
                peer,
                enrollment,
                binding,
                number,
                expires: self.expires(),
                connection: self.connection,
                digest,
                token: *wire::random()?,
            });
            state.phase = Phase::Reviewing;
            self.attempt.publish(Phase::Reviewing);
        }
        loop {
            tokio::select! {
                _=self.disconnected.cancelled()=>return Err(Error::Offline),
                _=self.attempt.stop.cancelled()=>return Err(Error::Cancelled),
                _=tokio::time::sleep_until(self.attempt.until)=>return Err(Error::Timeout),
                result=changes.changed()=>result.map_err(|_|Error::Retired)?,
            }
            let mut state = self.attempt.state.lock().unwrap();
            if state.phase != Phase::Reviewing {
                return self.verify(&mut state, Phase::Approved);
            }
            self.verify(&mut state, Phase::Reviewing)?;
        }
    }

    pub(super) fn begin_save(&self) -> Result<()> {
        let mut state = self.attempt.state.lock().unwrap();
        self.verify(&mut state, Phase::Approved)?;
        state.phase = Phase::Saving;
        self.attempt.publish(Phase::Saving);
        Ok(())
    }

    pub(super) fn saving(&self) -> Result<()> {
        self.verify(&mut self.attempt.state.lock().unwrap(), Phase::Saving)
    }
}

#[cfg(test)]
impl Attempt {
    pub(super) fn has_material(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.invitation.is_some() || state.review.is_some()
    }
}
