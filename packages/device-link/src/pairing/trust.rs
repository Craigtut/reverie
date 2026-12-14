//! A single writer advances the durable revision. Routing hints are never
//! part of a trust transaction. Readers can only obtain active grant handles.
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, RwLock},
};

use tokio::sync::{mpsc, oneshot, watch};

use super::attempt::Guard;
const MAX_RETIRED: usize = 65_536;
use crate::{
    AttemptId, PairingId, PeerId, Role,
    driver::{Error, Result, gate::Revoker, policy::MAX_PEERS},
};

#[derive(Clone, PartialEq, Eq)]
pub struct Binding {
    pub unique: Vec<u8>,
    pub data: Vec<u8>,
}

impl Binding {
    fn valid(&self) -> bool {
        (1..=256).contains(&self.unique.len()) && self.data.len() <= 256
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Pending,
    Committed,
    Active,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Record {
    pub attempt: AttemptId,
    pub peer_confirmed: bool,
    pub local: PeerId,
    pub peer: PeerId,
    pub pairing: PairingId,
    pub digest: [u8; 32],
    pub role: Role,
    pub binding: Binding,
    pub state: State,
    pub deadline: Option<u64>,
}

#[derive(Clone, Default)]
pub struct List {
    pub revision: u64,
    pub entries: Vec<Record>,
    /// Persisted with removals so even an approved peer cannot reuse an
    /// old ID in a later ceremony. Never evict to make room for pairing.
    pub retired: std::collections::BTreeSet<PairingId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Committed,
    Failed,
    Unknown,
}

/// A single use authorization for the first irreversible storage operation.
/// Prepare and check the revision first. Inside write, start the operation
/// immediately. Never persist anything outside the closure, including a
/// journal that could cause a change to be replayed after a crash.
pub struct CommitPermit<'a> {
    edit: Option<(&'a Guard, &'a Record, bool)>,
    authorized: &'a mut bool,
}

impl CommitPermit<'_> {
    pub fn write(self, write: impl FnOnce() -> Outcome) -> Outcome {
        if let Some((guard, row, confirming)) = self.edit
            && guard.begin_write(row, confirming).is_err()
        {
            return Outcome::Failed;
        }
        *self.authorized = true;
        write()
    }
}

/// The implementation must bound reads, check the expected revision at
/// commit and return Unknown whenever durability is ambiguous. Return
/// permit.write's outcome unchanged. On reopening, load must establish
/// durability before returning a list or fail closed.
pub trait TrustStore: Send + Sync + 'static {
    fn load(&self) -> std::result::Result<List, StoreError>;
    fn commit(&self, expected: u64, next: &List, permit: CommitPermit<'_>) -> Outcome;
}

#[derive(Debug, Clone, Copy)]
pub enum StoreError {
    Restored,
    Unavailable,
    Corrupt,
}

pub(crate) struct Grant {
    pub(super) record: Record,
    pub(super) gate: Revoker,
}

#[derive(Default)]
struct Directory {
    // Only the writer can return an exact fenced ID for another attempt.
    retryable: HashSet<PairingId>,
    grants: HashMap<PeerId, Arc<Grant>>,
}

impl Directory {
    fn publish(&mut self, record: Record) {
        let gate = Revoker::new(record.pairing);
        self.grants
            .insert(record.peer, Arc::new(Grant { record, gate }));
    }
}

#[derive(Clone)]
pub struct SavedGrant {
    pub attempt: AttemptId,
    pub pairing: PairingId,
    pub peer: PeerId,
    pub peer_confirmed: bool,
    pub suspended: bool,
    /// The local application's approved metadata. This snapshot does not
    /// authorize work, even if it predates suspension or removal.
    pub binding: Binding,
}

#[derive(Clone, Default)]
pub struct TrustStatus {
    pub grants: Arc<[SavedGrant]>,
    pub sequence: u64,
    pub revision: u64,
    pub active: usize,
    pub suspended: usize,
    pub uncertain: bool,
    /// Retirement of an incomplete pairing failed. It grants no access.
    pub cleanup_pending: bool,
}

enum Edit {
    Check(PeerId, Binding),
    Pending(Record, Guard),
    Advance(PairingId, State, State, Guard),
    Confirm(PairingId, Guard),
    Retire(PairingId),
    Remove(PairingId),
}

type Reply = oneshot::Sender<Result<Outcome>>;
type Job = (Edit, Reply);

#[derive(Clone)]
pub(crate) struct Trust {
    directory: Arc<RwLock<Directory>>,
    requests: mpsc::Sender<Job>,
    status: watch::Receiver<TrustStatus>,
}

struct Writer {
    store: Arc<dyn TrustStore>,
    local: PeerId,
    list: List,
    uncertain: bool,
    // Only one ceremony may be saving. Keep its cancellation signal, never
    // the invitation or review. A replacement can reach us before the old
    // task gets a turn to enqueue retirement.
    unfinished: Option<(PairingId, tokio_util::sync::CancellationToken)>,
    cleanup_pending: bool,
    directory: Arc<RwLock<Directory>>,
    status: watch::Sender<TrustStatus>,
}

fn unique(local: PeerId, list: &[Record], peer: PeerId, binding: &Binding) -> Result<()> {
    if local == peer
        || !binding.valid()
        || list.len() >= MAX_PEERS
        || list
            .iter()
            .any(|v| v.peer == peer || v.binding.unique == binding.unique)
    {
        return Err(Error::Policy);
    }
    Ok(())
}

impl List {
    /// Check the shape of persisted records without installing any grants.
    /// The caller still needs to verify ownership with the local identity.
    pub fn validate(&self, local: PeerId) -> Result<()> {
        if self.entries.len() > MAX_PEERS
            || self.retired.len().saturating_add(self.entries.len()) > MAX_RETIRED
        {
            return Err(Error::Limit);
        }
        for (index, record) in self.entries.iter().enumerate() {
            let prior = &self.entries[..index];
            unique(local, prior, record.peer, &record.binding)?;
            if record.local != local
                || self.retired.contains(&record.pairing)
                || prior.iter().any(|v| v.pairing == record.pairing)
                || (record.peer_confirmed && record.state != State::Active)
                || (record.state == State::Active) != record.deadline.is_none()
            {
                return Err(Error::Policy);
            }
        }
        Ok(())
    }
}

impl Writer {
    fn initialize(&mut self) -> Result<()> {
        let list = self.store.load().map_err(|_| Error::Store)?;
        list.validate(self.local)?;
        self.list = list;
        let mut surviving = self.list.clone();
        surviving.retired.extend(
            surviving
                .entries
                .iter()
                .filter(|r| r.state != State::Active)
                .map(|r| r.pairing),
        );
        surviving.entries.retain(|r| r.state == State::Active);
        if surviving.entries.len() != self.list.entries.len()
            && self.commit(surviving, None)? != Outcome::Committed
        {
            return Err(Error::Store);
        }
        let mut directory = self.directory.write().unwrap();
        for record in &self.list.entries {
            directory.publish(record.clone());
        }
        Ok(())
    }

    fn commit(&mut self, mut next: List, edit: Option<(&Guard, &Record, bool)>) -> Result<Outcome> {
        if self.uncertain {
            return Err(Error::Uncertain);
        }
        next.revision = self.list.revision.checked_add(1).ok_or(Error::Store)?;
        let mut authorized = false;
        let permit = CommitPermit {
            edit,
            authorized: &mut authorized,
        };
        // A panicking adapter can have completed the write.
        let mut result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.store.commit(self.list.revision, &next, permit)
        }))
        .unwrap_or(Outcome::Unknown);
        if !authorized && result == Outcome::Committed {
            result = Outcome::Unknown;
        }
        match result {
            Outcome::Committed => self.list = next,
            Outcome::Unknown => self.uncertain = true,
            Outcome::Failed => {}
        }
        Ok(result)
    }

    fn retire_incomplete(&mut self, id: PairingId) -> Result<Outcome> {
        let mut next = self.list.clone();
        next.entries
            .retain(|r| r.pairing != id || r.state == State::Active);
        if next.entries.len() == self.list.entries.len() {
            return Ok(Outcome::Committed);
        }
        next.retired.insert(id);
        self.cleanup_pending = true;
        // One retry is safe only when the storage adapter guarantees the
        // first write did not commit. Never retry an unknown outcome.
        let mut result = self.commit(next.clone(), None)?;
        if result == Outcome::Failed {
            result = self.commit(next, None)?;
        }
        if result == Outcome::Committed {
            self.unfinished = None;
            self.cleanup_pending = false;
        }
        Ok(result)
    }

    fn apply(&mut self, edit: Edit) -> Result<Outcome> {
        if let Edit::Retire(id) = edit {
            return self.retire_incomplete(id);
        }
        if matches!(edit, Edit::Check(..) | Edit::Pending(..))
            && let Some((id, stop)) = &self.unfinished
            && stop.is_cancelled()
        {
            match self.retire_incomplete(*id)? {
                Outcome::Committed => {}
                Outcome::Failed => return Err(Error::Store),
                Outcome::Unknown => return Err(Error::Uncertain),
            }
        }
        let mut next = self.list.clone();
        let saving;
        match edit {
            Edit::Check(peer, binding) => {
                if self.uncertain {
                    return Err(Error::Uncertain);
                }
                unique(self.local, &next.entries, peer, &binding)?;
                return Ok(Outcome::Committed);
            }
            Edit::Pending(record, guard) => {
                unique(self.local, &next.entries, record.peer, &record.binding)?;
                if record.local != self.local
                    || record.attempt != guard.attempt.id
                    || record.peer_confirmed
                    || next.retired.contains(&record.pairing)
                    || next.retired.len() + next.entries.len() >= MAX_RETIRED
                    || record.state != State::Pending
                    || record.deadline != Some(guard.expires())
                    || next.entries.iter().any(|v| v.pairing == record.pairing)
                {
                    return Err(Error::Policy);
                }
                guard.saving()?;
                saving = (guard, record.clone(), false);
                next.entries.push(record);
            }
            Edit::Advance(id, from, to, guard) => {
                let row = next
                    .entries
                    .iter_mut()
                    .find(|r| r.pairing == id)
                    .ok_or(Error::Retired)?;
                if row.attempt != guard.attempt.id
                    || row.state != from
                    || !matches!(
                        (from, to),
                        (State::Pending, State::Committed | State::Active)
                            | (State::Committed, State::Active)
                    )
                    || row.deadline != Some(guard.expires())
                {
                    return Err(Error::Policy);
                }
                guard.saving()?;
                row.state = to;
                if to == State::Active {
                    row.deadline = None;
                    row.peer_confirmed = from == State::Committed;
                }
                saving = (guard, row.clone(), false);
            }
            Edit::Confirm(id, guard) => {
                let row = next
                    .entries
                    .iter_mut()
                    .find(|row| {
                        row.pairing == id
                            && row.attempt == guard.attempt.id
                            && row.state == State::Active
                            && !row.peer_confirmed
                    })
                    .ok_or(Error::Retired)?;
                guard.notifying()?;
                row.peer_confirmed = true;
                saving = (guard, row.clone(), true);
            }
            Edit::Retire(_) => unreachable!(),
            Edit::Remove(id) => {
                let index = next
                    .entries
                    .iter()
                    .position(|r| r.pairing == id && r.state == State::Active)
                    .ok_or(Error::Retired)?;
                next.entries.remove(index);
                next.retired.insert(id);
                if self.uncertain {
                    return Ok(Outcome::Unknown);
                }
                let outcome = self.commit(next, None)?;
                if outcome == Outcome::Failed {
                    self.directory.write().unwrap().retryable.insert(id);
                }
                return Ok(outcome);
            }
        }
        let (guard, row, confirming) = saving;
        let outcome = self.commit(next, Some((&guard, &row, confirming)))?;
        if outcome == Outcome::Committed && !confirming {
            if row.state == State::Active {
                self.unfinished = None;
                self.directory.write().unwrap().publish(row.clone());
            } else {
                self.unfinished = Some((row.pairing, guard.attempt.stop.clone()));
            }
        }
        guard.written(&row, outcome);
        Ok(outcome)
    }

    fn publish(&self) {
        let directory = self.directory.read().unwrap();
        let active = directory.grants.len();
        let grants: Arc<[_]> = self
            .list
            .entries
            .iter()
            .filter(|row| row.state == State::Active)
            .map(|row| SavedGrant {
                attempt: row.attempt,
                pairing: row.pairing,
                peer: row.peer,
                peer_confirmed: row.peer_confirmed,
                suspended: !directory.grants.contains_key(&row.peer),
                binding: row.binding.clone(),
            })
            .collect();
        drop(directory);
        self.status.send_modify(|s| {
            s.sequence += 1;
            s.revision = self.list.revision;
            s.active = active;
            s.suspended = grants.len() - active;
            s.grants = grants;
            s.uncertain = self.uncertain;
            s.cleanup_pending = self.cleanup_pending;
        });
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        for (_, grant) in self.directory.write().unwrap().grants.drain() {
            grant.gate.revoke();
        }
    }
}

impl Trust {
    pub(crate) async fn open(
        local: PeerId,
        store: Arc<dyn TrustStore>,
    ) -> Result<(Self, tokio::task::JoinHandle<()>)> {
        let (publish, status) = watch::channel(TrustStatus::default());
        let directory = Arc::new(RwLock::new(Directory::default()));
        let mut writer = Writer {
            store,
            local,
            list: List::default(),
            uncertain: false,
            unfinished: None,
            cleanup_pending: false,
            directory: directory.clone(),
            status: publish,
        };
        let (requests, mut jobs) = mpsc::channel::<Job>(32);
        let (ready, start) = oneshot::channel();
        let task = tokio::spawn(async move {
            let opened = tokio::task::spawn_blocking(move || {
                writer.initialize()?;
                writer.publish();
                Ok::<_, Error>(writer)
            })
            .await;
            let mut writer = match opened {
                Ok(Ok(writer)) => writer,
                Ok(Err(e)) => {
                    let _ = ready.send(Err(e));
                    return;
                }
                Err(_) => return,
            };
            if ready.send(Ok(())).is_err() {
                return;
            }
            while let Some((edit, reply)) = jobs.recv().await {
                let result = tokio::task::spawn_blocking(move || {
                    let outcome = writer.apply(edit);
                    writer.publish();
                    let _ = reply.send(outcome);
                    writer
                })
                .await;
                match result {
                    Ok(w) => writer = w,
                    Err(_) => return,
                }
            }
        });
        start.await.map_err(|_| Error::Store)??;
        Ok((
            Self {
                directory,
                requests,
                status,
            },
            task,
        ))
    }

    pub(crate) fn status(&self) -> watch::Receiver<TrustStatus> {
        self.status.clone()
    }

    pub(super) async fn check_binding(&self, peer: PeerId, binding: &Binding) -> Result<()> {
        if !binding.valid() {
            return Err(Error::Limit);
        }
        self.save(Edit::Check(peer, binding.clone())).await
    }

    pub(super) fn grant(&self, peer: PeerId) -> Result<Arc<Grant>> {
        self.directory
            .read()
            .unwrap()
            .grants
            .get(&peer)
            .cloned()
            .ok_or(Error::UnknownPeer)
    }

    pub(super) fn recheck(&self, grant: &Arc<Grant>) -> Result<()> {
        if Arc::ptr_eq(&self.grant(grant.record.peer)?, grant) {
            Ok(())
        } else {
            Err(Error::Retired)
        }
    }

    pub(crate) fn pins(&self) -> Vec<(PeerId, Role)> {
        self.directory
            .read()
            .unwrap()
            .grants
            .iter()
            .map(|(&id, g)| (id, g.record.role))
            .collect()
    }

    async fn submit(&self, edit: Edit) -> Result<Outcome> {
        let (reply, done) = oneshot::channel();
        self.requests
            .try_send((edit, reply))
            .map_err(|_| Error::Deferred)?;
        done.await.map_err(|_| Error::Uncertain)?
    }

    async fn save(&self, edit: Edit) -> Result<()> {
        match self.submit(edit).await? {
            Outcome::Committed => Ok(()),
            Outcome::Failed => Err(Error::Store),
            Outcome::Unknown => Err(Error::Uncertain),
        }
    }

    pub(super) async fn pending(&self, record: Record, grant: &Guard) -> Result<()> {
        self.save(Edit::Pending(record, grant.clone())).await
    }

    pub(super) async fn advance(
        &self,
        id: PairingId,
        from: State,
        to: State,
        grant: &Guard,
    ) -> Result<()> {
        self.save(Edit::Advance(id, from, to, grant.clone())).await
    }

    pub(super) async fn confirm(&self, id: PairingId, guard: &Guard) -> Result<()> {
        self.save(Edit::Confirm(id, guard.clone())).await
    }

    pub(super) async fn retire(&self, id: PairingId) -> Result<()> {
        self.save(Edit::Retire(id)).await
    }

    pub(crate) async fn remove(&self, id: PairingId) -> Result<Outcome> {
        // Fence before any wait, including a wait for the storage queue.
        // A retry consumes its permit without recreating a grant or gate.
        let grant = {
            let mut directory = self.directory.write().unwrap();
            if directory.retryable.remove(&id) {
                None
            } else {
                let peer = directory
                    .grants
                    .values()
                    .find(|g| g.record.pairing == id)
                    .ok_or(Error::Retired)?
                    .record
                    .peer;
                directory.grants.remove(&peer)
            }
        };
        if let Some(grant) = grant {
            grant.gate.revoke();
        }
        let (reply, done) = oneshot::channel();
        self.requests
            .send((Edit::Remove(id), reply))
            .await
            .map_err(|_| Error::Uncertain)?;
        done.await.map_err(|_| Error::Uncertain)?
    }
}
