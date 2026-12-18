//! The desktop installation: the shared device-link installation plus the
//! launch item, a separate secret with its own lifetime. Only a local pairing
//! action can provision a device identity. Reopening never replaces it.
use super::super::vault::Store;
use device_link::{Config, Discovery, Error, ReleaseChannel};
use reverie_core::peer::LaunchGrant;
use reverie_link::installation::{self as shared, Local, load_or_create};
use reverie_peer::link::{DeviceKind, Machine};
use std::path::{Path, PathBuf};

pub(super) use reverie_link::installation::Recovery;
#[cfg(all(test, feature = "device-link-loopback"))]
pub(super) use reverie_link::installation::machine_id;

/// Use the validated channel identifier and local application data. Never
/// import a roster from session-hosts, which a workspace restore can replace.
pub(super) fn trust_directory(local_data: &Path, identifier: &str) -> Result<PathBuf, Error> {
    #[cfg(windows)]
    {
        // A private, non-roaming sibling of the DPAPI vault, outside the
        // default File History libraries and Windows Backup folders.
        let dir = local_data.join(format!("{identifier}.device-trust"));
        reverie_core::local_ipc::private_directory(&dir).map_err(|_| Error::Store)?;
        Ok(dir)
    }
    #[cfg(unix)]
    {
        // Workspace startup has already created the app's data directory.
        let dir = local_data.join(identifier).join("device-link");
        shared::prepare_directory(&dir)?;
        Ok(dir)
    }
}

pub(super) enum Opened {
    Idle,
    Ready(Box<Installation>),
    Missing(Recovery),
}

pub(super) struct Installation {
    pub config: Config,
    pub machine: Machine,
    pub grant: LaunchGrant,
    pub routes: reverie_link::SavedRoutes,
    pub previews: reverie_link::previews::PreviewCache,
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
        let local = Local {
            kind: DeviceKind::Desktop,
            channel,
            name,
            discovery: Discovery::Local,
        };
        let installation = match shared::Installation::open(root, initiated, local, identity_store)?
        {
            shared::Opened::Idle => return Ok(Opened::Idle),
            shared::Opened::Missing(recovery) => return Ok(Opened::Missing(recovery)),
            shared::Opened::Ready(installation) => *installation,
        };
        // Once the list is validated, a missing launch item can rotate
        // independently of device identity and trust.
        let launch = load_or_create(&launch_store, installation.machine.id)?;
        Ok(Opened::Ready(Box::new(Self {
            machine: installation.machine,
            previews: installation.previews,
            grant: LaunchGrant::new(&launch),
            routes: reverie_link::SavedRoutes::open(root),
            config: installation.config,
        })))
    }
}
