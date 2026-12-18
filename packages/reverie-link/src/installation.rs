//! Provision only from a local pairing action. Reopening a saved installation
//! never replaces the device key, and a missing key with saved pairings is
//! offered as an explicit reset rather than silently replaced.
use crate::previews::PreviewCache;
use crate::store::{Ownership, SavedFiles};
use device_link::{
    Config, Discovery, Error, Identity, IdentityError, IdentitySource, Network, ReleaseChannel,
    TrustStore,
};
use reverie_peer::link::{DeviceKind, Machine};
use std::{io, path::Path, sync::Arc};
use uuid::Uuid;
use zeroize::Zeroizing;

#[cfg(unix)]
mod directory;
#[cfg(unix)]
pub use directory::prepare_directory;

/// A platform credential store: the Keychain, DPAPI or an Android
/// Keystore-wrapped file. A missing key (`Ok(None)`) and an inaccessible
/// store (`Err`) are distinct.
pub trait KeyStore {
    fn load(&self, id: Uuid) -> anyhow::Result<Option<[u8; 32]>>;
    fn insert(&self, id: Uuid, key: &[u8; 32]) -> anyhow::Result<()>;
}

struct Source<S> {
    store: S,
    machine: Uuid,
}

impl<S: KeyStore + Send + Sync + 'static> IdentitySource for Source<S> {
    fn load_into(&self, dest: &mut [u8; 32]) -> Result<(), IdentityError> {
        let key = self
            .store
            .load(self.machine)
            .map_err(|_| IdentityError::Unavailable)?
            .map(Zeroizing::new)
            .ok_or(IdentityError::Missing)?;
        dest.copy_from_slice(&*key);
        Ok(())
    }
}

fn generate(store: &impl KeyStore, machine: Uuid) -> Result<Zeroizing<[u8; 32]>, Error> {
    let mut value = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *value).map_err(|_| Error::Identity(IdentityError::Unavailable))?;
    store
        .insert(machine, &value)
        .map_err(|_| Error::Identity(IdentityError::Unavailable))?;
    Ok(value)
}

/// A secret with its own lifetime beside the device key, such as the
/// desktop's launch item. Created on first use, never replaced.
pub fn load_or_create(store: &impl KeyStore, machine: Uuid) -> Result<Zeroizing<[u8; 32]>, Error> {
    match store.load(machine).map_err(|_| Error::Store)? {
        Some(value) => Ok(Zeroizing::new(value)),
        None => generate(store, machine),
    }
}

pub enum Opened {
    Idle,
    Ready(Box<Installation>),
    Missing(Recovery),
}

pub struct Recovery {
    pub token: Uuid,
    machine: Uuid,
    files: SavedFiles,
}

impl Recovery {
    pub fn reset(
        self,
        root: &Path,
        token: Uuid,
        identity_store: impl KeyStore,
    ) -> Result<(), Error> {
        if self.token != token {
            return Err(Error::Retired);
        }
        let owner = Ownership::acquire(root).map_err(|_| Error::Store)?;
        if machine_id(root, false).map_err(|_| Error::Store)? != self.machine
            || identity_store
                .load(self.machine)
                .map_err(|_| Error::Store)?
                .map(Zeroizing::new)
                .is_some()
        {
            return Err(Error::Retired);
        }
        owner
            .clear_if_unchanged(&self.files)
            .map_err(|_| Error::Store)
    }
}

pub struct Installation {
    pub previews: PreviewCache,
    pub config: Config,
    pub machine: Machine,
}

/// What kind of device this installation is and how it finds its peers.
pub struct Local {
    pub kind: DeviceKind,
    pub channel: ReleaseChannel,
    pub name: String,
    pub discovery: Discovery,
}

impl Installation {
    /// Called on a private blocking worker. No platform prompt while holding
    /// app state, and no automatic provisioning from a network event.
    pub fn open<S: KeyStore + Send + Sync + 'static>(
        root: &Path,
        initiated: bool,
        local: Local,
        identity_store: S,
    ) -> Result<Opened, Error> {
        let owner = Ownership::acquire(root).map_err(|_| Error::Store)?;
        let saved = owner.has_records().map_err(|_| Error::Store)?;
        if !saved && !initiated {
            let _ = PreviewCache::clear(root);
            return Ok(Opened::Idle);
        }
        let id = machine_id(root, !saved).map_err(|_| Error::Store)?;
        let machine = Machine {
            id,
            kind: local.kind,
        };
        let source = Arc::new(Source {
            store: identity_store,
            machine: id,
        });
        let identity = match Identity::resolve(source.clone()) {
            Err(Error::Identity(IdentityError::Missing)) if initiated && !saved => {
                generate(&source.store, id)?;
                Identity::resolve(source)?
            }
            Err(Error::Identity(IdentityError::Missing)) if saved => {
                return Ok(Opened::Missing(Recovery {
                    token: Uuid::new_v4(),
                    machine: id,
                    files: owner.snapshot().map_err(|_| Error::Store)?,
                }));
            }
            result => result?,
        };
        let store = owner.bind(identity.peer());
        // Reject a restored list before anything else is created.
        store.load().map_err(|_| Error::Store)?;
        let name = if local.name.is_empty()
            || local.name.len() > Machine::MAX_NAME_BYTES
            || local.name.chars().any(char::is_control)
        {
            match local.kind {
                DeviceKind::Desktop => "Desktop",
                DeviceKind::Phone => "Phone",
            }
            .to_owned()
        } else {
            local.name
        };
        Ok(Opened::Ready(Box::new(Self {
            machine,
            previews: PreviewCache::new(root.to_owned()),
            config: Config {
                app: "reverie".into(),
                channel: local.channel,
                identity,
                network: Network::Direct,
                discovery: local.discovery,
                enrollment: machine.enrollment(name),
                preface: machine.preface_bytes(),
                validators: Arc::new(machine),
                store: Arc::new(store),
            },
        })))
    }
}

pub fn machine_id(root: &Path, create: bool) -> io::Result<Uuid> {
    let path = root.join("machine.id");
    match crate::private_files::read(&path) {
        Ok(mut file) => {
            use std::io::Read;
            let mut bytes = [0; 16];
            if file.metadata()?.len() != 16 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            file.read_exact(&mut bytes)?;
            let id = Uuid::from_bytes(bytes);
            if id.is_nil() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(id)
        }
        Err(e) if create && e.kind() == io::ErrorKind::NotFound => {
            let id = Uuid::new_v4();
            crate::private_files::replace(&path, id.as_bytes())?;
            Ok(id)
        }
        Err(e) => Err(e),
    }
}
