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
    pub routes: SavedRoutes,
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
            routes: SavedRoutes::open(root),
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

pub(super) use routes::SavedRoutes;

mod routes {
    //! The last address that reached each paired device, kept apart from trust so
    //! a device without discovery (an iPhone, or a link over Tailscale) can dial
    //! again after a restart. A saved route is only a hint: every dial still
    //! proves the peer's key, so a stale or edited file costs a failed dial and
    //! nothing else. Losing the file loses nothing a new invitation can't refresh.
    use crate::session_files as private_files;
    use device_link::{PairedNode, PairingId, PeerId, Snapshot};
    use serde::{Deserialize, Serialize};
    use std::{
        collections::HashMap,
        io::Read,
        net::SocketAddr,
        path::{Path, PathBuf},
        sync::Mutex,
        time::Duration,
    };
    use uuid::Uuid;

    const FILE: &str = "link-routes.v1";
    // A saved address is offered as a fresh candidate at most once per
    // hint lifetime in the absence of a wake or network event. The node
    // retains its per-peer backoff and drops expired discovery hints.
    const RECHECK: Duration = Duration::from_secs(600);
    const MAX_BYTES: u64 = 64 * 1024;

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Stored {
        version: u8,
        routes: Vec<(Uuid, SocketAddr)>,
    }

    pub struct SavedRoutes {
        path: PathBuf,
        saved: Mutex<HashMap<PairingId, SocketAddr>>,
        dirty: std::sync::atomic::AtomicBool,
    }

    impl SavedRoutes {
        /// A missing, oversized or unreadable file starts empty.
        pub fn open(root: &Path) -> Self {
            let path = root.join(FILE);
            let saved = read(&path).unwrap_or_default();
            Self {
                path,
                saved: Mutex::new(saved),
                dirty: Default::default(),
            }
        }

        /// Offer each current grant's saved route to the node, which dials any
        /// device that isn't connected. Call after start and on every wake:
        /// the node lets an unconfirmed hint lapse after ten minutes.
        pub async fn restore(&self, node: &PairedNode) {
            let grants = active(&node.status().snapshot());
            let routes = {
                let saved = self.saved.lock().unwrap();
                grants
                    .into_iter()
                    .filter_map(|(id, peer)| saved.get(&id).map(|&route| (id, peer, route)))
                    .collect::<Vec<_>>()
            };
            for (id, peer, route) in routes {
                if let Ok(target) = node.route_target(peer, id).await {
                    let _ = node.hint(target, &[route]).await;
                }
            }
        }

        /// For hosts whose native callbacks notify the node directly. Subscribe
        /// before restoring so a concurrent network change cannot be missed.
        pub async fn follow(&self, node: &PairedNode) {
            let mut status = node.status();
            let mut restored = None;
            let mut recheck = tokio::time::Instant::now() + RECHECK;
            loop {
                let snapshot = status.snapshot();
                if restored != Some(snapshot.route_refresh)
                    || tokio::time::Instant::now() >= recheck
                {
                    self.restore(node).await;
                    restored = Some(snapshot.route_refresh);
                    recheck = tokio::time::Instant::now() + RECHECK;
                }
                let grants = active(&snapshot);
                let mut learned = Vec::new();
                for &(id, peer) in &grants {
                    if snapshot.is_connected(id)
                        && let Ok(Some(route)) = node.last_route(peer).await
                    {
                        learned.push((id, route));
                    }
                }
                self.update(&grants, learned).await;
                tokio::select! {
                    change = status.changed() => if change.is_err() { return; },
                    _ = tokio::time::sleep_until(recheck) => {}
                }
            }
        }

        // The tracker is the only writer. A concurrent restore may use the
        // in-memory hint while the disk is slow or temporarily unavailable.
        async fn update(
            &self,
            grants: &[(PairingId, PeerId)],
            learned: Vec<(PairingId, SocketAddr)>,
        ) {
            use std::sync::atomic::Ordering::Relaxed;
            let next = {
                let mut saved = self.saved.lock().unwrap();
                let before = saved.clone();
                saved.retain(|id, _| grants.iter().any(|(grant, _)| grant == id));
                saved.extend(learned);
                if *saved == before && !self.dirty.load(Relaxed) {
                    return;
                }
                saved.clone()
            };
            let path = self.path.clone();
            self.dirty.store(true, Relaxed);
            if let Ok(Ok(())) = tokio::task::spawn_blocking(move || write(&path, &next)).await {
                self.dirty.store(false, Relaxed);
            }
        }
    }

    fn active(snapshot: &Snapshot) -> Vec<(PairingId, PeerId)> {
        snapshot
            .trust
            .grants
            .iter()
            .filter(|grant| !grant.suspended)
            .map(|grant| (grant.pairing, grant.peer))
            .collect()
    }

    fn read(path: &Path) -> Option<HashMap<PairingId, SocketAddr>> {
        let mut bytes = Vec::new();
        private_files::read(path)
            .ok()?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > MAX_BYTES {
            return None;
        }
        let stored: Stored = serde_json::from_slice(&bytes).ok()?;
        (stored.version == 1).then(|| {
            stored
                .routes
                .into_iter()
                .map(|(id, route)| (PairingId::from_bytes(*id.as_bytes()), route))
                .collect()
        })
    }

    fn write(path: &Path, saved: &HashMap<PairingId, SocketAddr>) -> std::io::Result<()> {
        let stored = Stored {
            version: 1,
            routes: saved
                .iter()
                .map(|(id, &route)| (Uuid::from_bytes(*id.as_bytes()), route))
                .collect(),
        };
        private_files::replace(path, &serde_json::to_vec(&stored)?)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn id(n: u8) -> PairingId {
            PairingId::from_bytes([n; 16])
        }

        fn peer() -> PeerId {
            device_link::Identity::disposable().unwrap().peer()
        }

        #[tokio::test]
        async fn a_saved_route_survives_reopening_and_follows_the_grants() {
            let dir = tempfile::tempdir().unwrap();
            let routes = SavedRoutes::open(dir.path());
            let a: SocketAddr = "192.168.1.20:47213".parse().unwrap();
            let b: SocketAddr = "[fd7a:115c:a1e0::1]:47213".parse().unwrap();
            routes
                .update(
                    &[(id(1), peer()), (id(2), peer())],
                    vec![(id(1), a), (id(2), b)],
                )
                .await;
            let reopened = SavedRoutes::open(dir.path());
            assert_eq!(reopened.saved.lock().unwrap().get(&id(1)), Some(&a));
            assert_eq!(reopened.saved.lock().unwrap().get(&id(2)), Some(&b));

            reopened.update(&[(id(2), peer())], Vec::new()).await;
            let pruned = SavedRoutes::open(dir.path());
            assert_eq!(pruned.saved.lock().unwrap().len(), 1);
            assert!(pruned.saved.lock().unwrap().contains_key(&id(2)));
        }

        #[tokio::test]
        async fn retry_the_same_route_after_a_temporary_write_failure() {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("offline");
            let routes = SavedRoutes::open(&root);
            let grants = [(id(1), peer())];
            let route = "192.168.1.20:47213".parse().unwrap();
            routes.update(&grants, vec![(id(1), route)]).await;
            std::fs::create_dir(&root).unwrap();
            routes.update(&grants, vec![(id(1), route)]).await;
            assert_eq!(read(&root.join(FILE)).unwrap().get(&id(1)), Some(&route));
        }

        #[test]
        fn an_unreadable_file_starts_empty() {
            let dir = tempfile::tempdir().unwrap();
            for bytes in [&b"not json"[..], br#"{"version":2,"routes":[]}"#] {
                std::fs::write(dir.path().join(FILE), bytes).unwrap();
                assert!(
                    SavedRoutes::open(dir.path())
                        .saved
                        .lock()
                        .unwrap()
                        .is_empty()
                );
            }
            std::fs::write(dir.path().join(FILE), vec![b' '; MAX_BYTES as usize + 1]).unwrap();
            assert!(
                SavedRoutes::open(dir.path())
                    .saved
                    .lock()
                    .unwrap()
                    .is_empty()
            );
        }
    }
}
