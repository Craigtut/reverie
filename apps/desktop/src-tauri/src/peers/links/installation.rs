//! Provision only from a local pairing action. Reopening a saved installation
//! never replaces the device key. The launch item has a separate lifetime.
use super::{
    super::vault::Store,
    store::{Ownership, SavedFiles},
};
use device_link::{
    Config, Discovery, Error, Identity, IdentityError, IdentitySource, Network, ReleaseChannel,
    TrustStore,
};
use reverie_core::peer::LaunchGrant;
use reverie_peer::link::{DeviceKind, Machine};
use std::{io, path::Path, sync::Arc};
use uuid::Uuid;
use zeroize::Zeroizing;

struct Source<S> {
    store: S,
    machine: Uuid,
}

impl<S: Store + Send + Sync + 'static> IdentitySource for Source<S> {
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

fn generate(store: &impl Store, machine: Uuid) -> Result<Zeroizing<[u8; 32]>, Error> {
    let mut value = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *value).map_err(|_| Error::Identity(IdentityError::Unavailable))?;
    store
        .insert(machine, &value)
        .map_err(|_| Error::Identity(IdentityError::Unavailable))?;
    Ok(value)
}

pub(super) enum Opened {
    Idle,
    Ready(Box<Installation>),
    Missing(Recovery),
}

pub(super) struct Recovery {
    pub token: Uuid,
    machine: Uuid,
    files: SavedFiles,
}

impl Recovery {
    pub(super) fn reset(
        self,
        root: &Path,
        token: Uuid,
        identity_store: impl Store,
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

pub(super) struct Installation {
    pub config: Config,
    pub machine: Machine,
    pub grant: LaunchGrant,
}

impl Installation {
    /// Called on a private blocking worker. No platform prompt while holding
    /// desktop state, and no automatic provisioning from a network event.
    pub(super) fn open<S: Store + Send + Sync + 'static>(
        root: &Path,
        initiated: bool,
        channel: ReleaseChannel,
        name: String,
        identity_store: S,
        launch_store: impl Store,
    ) -> Result<Opened, Error> {
        let owner = Ownership::acquire(root).map_err(|_| Error::Store)?;
        let saved = owner.has_records().map_err(|_| Error::Store)?;
        if !saved && !initiated {
            return Ok(Opened::Idle);
        }
        let id = machine_id(root, !saved).map_err(|_| Error::Store)?;
        let machine = Machine {
            id,
            kind: DeviceKind::Desktop,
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
        // Reject a restored list before creating a new launch item.
        store.load().map_err(|_| Error::Store)?;
        let launch = match launch_store.load(id).map_err(|_| Error::Store)? {
            Some(value) => Zeroizing::new(value),
            None => generate(&launch_store, id)?,
        };
        let name = if name.is_empty()
            || name.len() > Machine::MAX_NAME_BYTES
            || name.chars().any(char::is_control)
        {
            "Desktop".to_owned()
        } else {
            name
        };
        Ok(Opened::Ready(Box::new(Self {
            machine,
            grant: LaunchGrant::new(&launch),
            config: Config {
                app: "reverie".into(),
                channel,
                identity,
                network: Network::Direct,
                discovery: Discovery::Local,
                enrollment: machine.enrollment(name),
                preface: machine.preface_bytes(),
                validators: Arc::new(machine),
                store: Arc::new(store),
            },
        })))
    }
}

pub(super) fn machine_id(root: &Path, create: bool) -> io::Result<Uuid> {
    let path = root.join("machine.id");
    match crate::session_files::read(&path) {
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
            crate::session_files::replace(&path, id.as_bytes())?;
            Ok(id)
        }
        Err(e) => Err(e),
    }
}
