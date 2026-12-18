//! Single-owner trust storage. Only the blocking trust writer calls this adapter.
//! A durable removal intent contains only an ID to retire. Replaying one can
//! never install a grant, even if the original process died before replacement.
use crate::private_files as session_files;
use device_link::{
    AttemptId, Binding, CommitPermit, List, Outcome, PairingId, PeerId, Record, State, StoreError,
    TrustStore,
};
use reverie_peer::link::Machine;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Mutex,
};
use uuid::Uuid;

const MAX_BYTES: u64 = 3 * 1024 * 1024;
const MAX_GENERATIONS: usize = 65_536;
const LIST: &str = "link-list.v1";
const INTENT: &str = "link-removal.v1";
pub const STAGED: &str = "link-staged.v1";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: u8,
    local: [u8; 32],
    revision: u64,
    entries: Vec<Row>,
    retired: Vec<Uuid>,
}

// The fixed prefix holds the kind and machine UUID. Only the UUID is unique.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    peer: [u8; 32],
    attempt: Uuid,
    pairing: Uuid,
    digest: [u8; 32],
    binding: [u8; 17],
    #[serde(deserialize_with = "read_name")]
    name: String,
    state: Stage,
    deadline: Option<u64>,
    peer_confirmed: bool,
}

#[derive(Serialize, Deserialize)]
enum Stage {
    Pending,
    Committed,
    Active,
}

fn read_name<'de, D: serde::Deserializer<'de>>(input: D) -> Result<String, D::Error> {
    struct Name;
    impl serde::de::Visitor<'_> for Name {
        type Value = String;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a bounded device name")
        }
        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<String, E> {
            if value.len() > Machine::MAX_NAME_BYTES {
                return Err(E::custom("device name too long"));
            }
            Ok(value.to_owned())
        }
    }
    input.deserialize_str(Name)
}

fn check_counts(entries: usize, retired: usize) -> Result<(), StoreError> {
    if entries > 16 || retired > MAX_GENERATIONS - entries {
        return Err(StoreError::Corrupt);
    }
    Ok(())
}

fn encode(local: PeerId, list: &List) -> Result<Vec<u8>, StoreError> {
    check_counts(list.entries.len(), list.retired.len())?;
    let mut entries = Vec::with_capacity(list.entries.len());
    for r in &list.entries {
        let (machine, name) = Machine::approved(&r.binding).map_err(|_| StoreError::Corrupt)?;
        if r.local != local || machine.kind.role() != r.role {
            return Err(StoreError::Corrupt);
        }
        entries.push(Row {
            peer: *r.peer.as_bytes(),
            attempt: Uuid::from_bytes(*r.attempt.as_bytes()),
            pairing: Uuid::from_bytes(*r.pairing.as_bytes()),
            digest: r.digest,
            binding: r.binding.data[..17]
                .try_into()
                .map_err(|_| StoreError::Corrupt)?,
            name: name.to_owned(),
            state: match r.state {
                State::Pending => Stage::Pending,
                State::Committed => Stage::Committed,
                State::Active => Stage::Active,
            },
            deadline: r.deadline,
            peer_confirmed: r.peer_confirmed,
        });
    }
    let bytes = serde_json::to_vec(&Stored {
        version: 1,
        local: *local.as_bytes(),
        revision: list.revision,
        entries,
        retired: list
            .retired
            .iter()
            .map(|id| Uuid::from_bytes(*id.as_bytes()))
            .collect(),
    })
    .map_err(|_| StoreError::Corrupt)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(StoreError::Corrupt);
    }
    Ok(bytes)
}

fn decode(local: PeerId, bytes: &[u8]) -> Result<List, StoreError> {
    let stored: Stored = serde_json::from_slice(bytes).map_err(|_| StoreError::Corrupt)?;
    unpack(local, stored)
}

fn unpack(local: PeerId, stored: Stored) -> Result<List, StoreError> {
    if stored.version != 1 || stored.local != *local.as_bytes() {
        return Err(StoreError::Restored);
    }
    check_counts(stored.entries.len(), stored.retired.len())?;
    let mut list = List {
        revision: stored.revision,
        ..List::default()
    };
    for id in stored.retired {
        if !list.retired.insert(PairingId::from_bytes(*id.as_bytes())) {
            return Err(StoreError::Corrupt);
        }
    }
    for r in stored.entries {
        let state = match r.state {
            Stage::Pending => State::Pending,
            Stage::Committed => State::Committed,
            Stage::Active => State::Active,
        };
        if (state == State::Active) != r.deadline.is_none()
            || (state != State::Active && r.peer_confirmed)
        {
            return Err(StoreError::Corrupt);
        }
        let mut binding = Binding {
            unique: r.binding[1..].to_vec(),
            data: r.binding.to_vec(),
        };
        binding.data.extend_from_slice(r.name.as_bytes());
        let (machine, _) = Machine::approved(&binding).map_err(|_| StoreError::Corrupt)?;
        list.entries.push(Record {
            local,
            peer: PeerId::from_bytes(r.peer).map_err(|_| StoreError::Corrupt)?,
            attempt: AttemptId::from_bytes(*r.attempt.as_bytes()),
            pairing: PairingId::from_bytes(*r.pairing.as_bytes()),
            digest: r.digest,
            // V1 approves the device kind. A phone remains a viewer even
            // when both sides can reconnect. Keep its original digest.
            role: machine.kind.role(),
            binding,
            state,
            deadline: r.deadline,
            peer_confirmed: r.peer_confirmed,
        });
    }
    list.validate(local).map_err(|_| StoreError::Corrupt)?;
    Ok(list)
}

fn read(path: &Path, cap: u64) -> Result<Option<Vec<u8>>, StoreError> {
    let file = match session_files::read(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(StoreError::Unavailable),
    };
    let mut bytes = Vec::new();
    file.take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| StoreError::Unavailable)?;
    if bytes.len() as u64 > cap {
        return Err(StoreError::Corrupt);
    }
    Ok(Some(bytes))
}

// Recovery checks the same journal transition in memory without changing disk.
fn apply_intent(local: PeerId, list: &mut List, bytes: &[u8]) -> Result<bool, StoreError> {
    let intent: [u8; 56] = bytes.try_into().map_err(|_| StoreError::Corrupt)?;
    if intent[..32] != *local.as_bytes() {
        return Err(StoreError::Restored);
    }
    let expected = u64::from_be_bytes(intent[32..40].try_into().unwrap());
    let id = PairingId::from_bytes(intent[40..].try_into().unwrap());
    let next = expected.checked_add(1).ok_or(StoreError::Corrupt)?;
    if list.revision == expected {
        let index = list
            .entries
            .iter()
            .position(|r| r.pairing == id && r.state == State::Active)
            .ok_or(StoreError::Corrupt)?;
        list.entries.remove(index);
        list.retired.insert(id);
        list.revision = next;
        return Ok(true);
    } else if list.revision != next || !list.retired.contains(&id) {
        return Err(StoreError::Corrupt);
    }
    Ok(false)
}

pub struct FileStore {
    root: PathBuf,
    local: PeerId,
    owner: Mutex<OwnerLock>,
}

struct OwnerLock(File);

impl Drop for OwnerLock {
    fn drop(&mut self) {
        // A concurrent child launch can hold a duplicate until exec. Closing
        // our descriptor alone would leave the next restore locked out.
        let _ = self.0.unlock();
    }
}

#[derive(PartialEq)]
pub struct SavedFiles {
    list: Option<Vec<u8>>,
    intent: Option<Vec<u8>>,
    staged: Option<Vec<u8>>,
}

pub struct Ownership {
    root: PathBuf,
    lock: OwnerLock,
}

impl Ownership {
    pub fn acquire(root: &Path) -> io::Result<Self> {
        let lock = session_files::lock_file(&root.join("link-owner.lock"), true)?;
        session_files::try_lock(&lock)?;
        Ok(Self {
            root: root.to_owned(),
            lock: OwnerLock(lock),
        })
    }

    pub fn has_records(&self) -> io::Result<bool> {
        for name in [LIST, INTENT, STAGED] {
            match fs::symlink_metadata(self.root.join(name)) {
                Ok(_) => return Ok(true),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        Ok(false)
    }

    pub fn snapshot(&self) -> Result<SavedFiles, StoreError> {
        let files = SavedFiles {
            list: read(&self.root.join(LIST), MAX_BYTES)?,
            intent: read(&self.root.join(INTENT), 56)?,
            staged: read(&self.root.join(STAGED), MAX_BYTES)?,
        };
        // Only a readable roster can be offered for missing-key reset.
        // STAGED alone is an interrupted write and carries no authority.
        if let Some(bytes) = &files.list {
            let stored: Stored = serde_json::from_slice(bytes).map_err(|_| StoreError::Corrupt)?;
            let local = PeerId::from_bytes(stored.local).map_err(|_| StoreError::Corrupt)?;
            let mut list = unpack(local, stored)?;
            if let Some(intent) = &files.intent {
                apply_intent(local, &mut list, intent)?;
            }
        } else if files.intent.is_some() {
            return Err(StoreError::Corrupt);
        }
        Ok(files)
    }

    fn prepare_clear(&self, expected: &SavedFiles) -> Result<(), StoreError> {
        if self.snapshot()? != *expected {
            return Err(StoreError::Restored);
        }
        // Finish journal recovery before unlinking anything. An interrupted
        // reset must leave a recoverable list with the removal still honored.
        if let Some(intent) = &expected.intent {
            // snapshot already checked the exact journal length and owner.
            let local = PeerId::from_bytes(intent[..32].try_into().unwrap())
                .map_err(|_| StoreError::Corrupt)?;
            read_current(&self.root, local)?;
        }
        Ok(())
    }

    pub fn clear_if_unchanged(self, expected: &SavedFiles) -> Result<(), StoreError> {
        self.prepare_clear(expected)?;
        crate::previews::PreviewCache::clear(&self.root).map_err(|_| StoreError::Unavailable)?;
        for (name, exists) in [
            (STAGED, expected.staged.is_some()),
            (LIST, expected.list.is_some()),
        ] {
            if exists {
                fs::remove_file(self.root.join(name)).map_err(|_| StoreError::Unavailable)?;
                #[cfg(unix)]
                File::open(&self.root)
                    .and_then(|dir| dir.sync_all())
                    .map_err(|_| StoreError::Unavailable)?;
            }
        }
        Ok(())
    }

    pub fn bind(self, local: PeerId) -> FileStore {
        FileStore {
            root: self.root,
            local,
            owner: Mutex::new(self.lock),
        }
    }
}

fn clear_intent(root: &Path) -> io::Result<()> {
    fs::remove_file(root.join(INTENT))?;
    #[cfg(unix)]
    File::open(root)?.sync_all()?;
    Ok(())
}

fn read_current(root: &Path, local: PeerId) -> Result<List, StoreError> {
    let mut list = match read(&root.join(LIST), MAX_BYTES)? {
        None => List::default(),
        Some(bytes) => decode(local, &bytes)?,
    };
    let Some(bytes) = read(&root.join(INTENT), 56)? else {
        return Ok(list);
    };
    if apply_intent(local, &mut list, &bytes)? {
        session_files::replace(&root.join(LIST), &encode(local, &list)?)
            .map_err(|_| StoreError::Unavailable)?;
    }
    clear_intent(root).map_err(|_| StoreError::Unavailable)?;
    Ok(list)
}

impl FileStore {
    /// Open without the startup checks. For tests and fixtures.
    pub fn open(root: &Path, local: PeerId) -> io::Result<Self> {
        Ok(Ownership::acquire(root)?.bind(local))
    }

    fn current(&self) -> Result<List, StoreError> {
        read_current(&self.root, self.local)
    }

    fn intent(&self, revision: u64, pairing: PairingId) -> [u8; 56] {
        let mut bytes = [0; 56];
        bytes[..32].copy_from_slice(self.local.as_bytes());
        bytes[32..40].copy_from_slice(&revision.to_be_bytes());
        bytes[40..].copy_from_slice(pairing.as_bytes());
        bytes
    }

    #[cfg(test)]
    fn intend(&self, revision: u64, pairing: PairingId) -> io::Result<()> {
        session_files::replace(&self.root.join(INTENT), &self.intent(revision, pairing))
    }

    fn install(&self, intent: Option<session_files::Staged<'_>>) -> io::Result<()> {
        let removing = intent.is_some();
        if let Some(staged) = intent {
            staged.publish()?;
        }
        fs::rename(self.root.join(STAGED), self.root.join(LIST))?;
        #[cfg(unix)]
        File::open(&self.root)?.sync_all()?;
        if removing {
            clear_intent(&self.root)?;
        }
        Ok(())
    }
}

impl TrustStore for FileStore {
    fn load(&self) -> Result<List, StoreError> {
        let _guard = self.owner.lock().map_err(|_| StoreError::Unavailable)?;
        let list = self.current()?;
        // A prior rename may have succeeded while its directory sync failed.
        // Reestablish durability before returning visible rows to the writer.
        #[cfg(unix)]
        File::open(&self.root)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| StoreError::Unavailable)?;
        Ok(list)
    }

    fn commit(&self, expected: u64, next: &List, permit: CommitPermit<'_>) -> Outcome {
        let Ok(_guard) = self.owner.lock() else {
            return Outcome::Unknown;
        };
        let Ok(previous) = self.current() else {
            return Outcome::Unknown;
        };
        if previous.revision != expected
            || expected.checked_add(1) != Some(next.revision)
            || !previous.retired.is_subset(&next.retired)
        {
            return Outcome::Failed;
        }
        let removal = previous
            .entries
            .iter()
            .find(|row| row.state == State::Active && next.retired.contains(&row.pairing))
            .map(|row| row.pairing);
        let Ok(bytes) = encode(self.local, next) else {
            return Outcome::Failed;
        };
        // Reversible until the final permission check. Startup never reads STAGED.
        if session_files::replace(&self.root.join(STAGED), &bytes).is_err() {
            return Outcome::Failed;
        }
        let path = self.root.join(INTENT);
        let intent = match removal {
            Some(id) => match session_files::stage(&path, &self.intent(expected, id)) {
                Ok(file) => Some(file),
                Err(_) => return Outcome::Failed,
            },
            None => None,
        };
        // Once publication begins a directory sync can fail after the
        // journal is visible. Recovery must inspect it before another write.
        permit.write(|| match self.install(intent) {
            Ok(()) => Outcome::Committed,
            Err(_) => Outcome::Unknown,
        })
    }
}

#[cfg(test)]
mod tests;
