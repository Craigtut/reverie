//! The desktop installation: the shared device-link installation plus the
//! launch item, a separate secret with its own lifetime. Only a local pairing
//! action can provision a device identity. Reopening never replaces it.
use super::super::vault::Store;
use device_link::{Config, Discovery, Error, ReleaseChannel};
use reverie_core::peer::LaunchGrant;
use reverie_link::installation::{self as shared, Local, load_or_create};
use reverie_peer::link::{DeviceKind, Machine};
use std::path::Path;

pub(super) use reverie_link::installation::Recovery;
#[cfg(all(test, feature = "device-link-loopback"))]
pub(super) use reverie_link::installation::machine_id;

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
            grant: LaunchGrant::new(&launch),
            routes: reverie_link::SavedRoutes::open(root),
            config: installation.config,
        })))
    }
}
