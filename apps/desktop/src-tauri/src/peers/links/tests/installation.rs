//! Verify persisted startup without ever selecting a platform backend.
use super::*;
use crate::peers::{
    links::installation::{Installation, Opened, Recovery},
    vault::Store,
};
use device_link::IdentityError;
use std::sync::Mutex as Lock;

#[derive(Default, Clone)]
pub(super) struct Item(Arc<Lock<Slot>>);

#[derive(Default)]
struct Slot {
    value: Option<(Uuid, [u8; 32])>,
    reads: usize,
    inserts: usize,
    locked: bool,
}

impl Store for Item {
    fn load(&self, id: Uuid) -> anyhow::Result<Option<[u8; 32]>> {
        let mut slot = self.0.lock().unwrap();
        slot.reads += 1;
        anyhow::ensure!(!slot.locked, "locked");
        Ok(slot
            .value
            .filter(|(owner, _)| *owner == id)
            .map(|(_, value)| value))
    }
    fn insert(&self, id: Uuid, key: &[u8; 32]) -> anyhow::Result<()> {
        let mut slot = self.0.lock().unwrap();
        anyhow::ensure!(!slot.locked && slot.value.is_none(), "duplicate");
        slot.inserts += 1;
        slot.value = Some((id, *key));
        Ok(())
    }
}

#[derive(Default)]
struct Vault {
    identity: Item,
    launch: Item,
}

impl Vault {
    fn open(&self, path: &Path, initiated: bool) -> Result<Option<Installation>, Error> {
        match Installation::open(
            path,
            initiated,
            ReleaseChannel::Development,
            "Studio".into(),
            self.identity.clone(),
            self.launch.clone(),
        )? {
            Opened::Ready(data) => Ok(Some(*data)),
            Opened::Idle => Ok(None),
            Opened::Missing(_) => Err(Error::Identity(IdentityError::Missing)),
        }
    }
    fn missing(&self, path: &Path) -> Recovery {
        let Opened::Missing(recovery) = Installation::open(
            path,
            false,
            ReleaseChannel::Development,
            "Studio".into(),
            self.identity.clone(),
            self.launch.clone(),
        )
        .unwrap() else {
            panic!("expected missing item")
        };
        recovery
    }
}

fn digest(installed: &Installation) -> Vec<u8> {
    installed
        .grant
        .digest(&reverie_peer::Action::CreateTopic {
            project_id: installed.machine.id,
            title: "Fixture".into(),
        })
        .unwrap()
}

#[test]
fn i7_first_run_is_idle_and_secrets_have_independent_lifetimes() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let vault = Vault::default();
    assert!(vault.open(root, false).unwrap().is_none());
    assert!(!root.join("machine.id").exists());
    for item in [&vault.identity, &vault.launch] {
        let slot = item.0.lock().unwrap();
        assert_eq!((slot.reads, slot.inserts), (0, 0));
    }
    let first = vault.open(root, true).unwrap().unwrap();
    let peer = first.config.identity.peer();
    let machine = first.machine.id;
    let initial = digest(&first);
    assert!(matches!(first.config.network, Network::Direct));
    assert!(matches!(first.config.discovery, Discovery::Local));
    assert!(vault.identity.0.lock().unwrap().value != vault.launch.0.lock().unwrap().value);
    assert!(vault.open(root, true).is_err());
    drop(first);
    let next = vault.open(root, true).unwrap().unwrap();
    assert!(next.config.identity.peer() == peer && next.machine.id == machine);
    assert!(digest(&next) == initial);
    drop(next);
    vault.identity.0.lock().unwrap().locked = true;
    assert!(matches!(
        vault.open(root, true),
        Err(Error::Identity(IdentityError::Unavailable))
    ));
    assert_eq!(vault.identity.0.lock().unwrap().inserts, 1);
}

#[tokio::test]
async fn i1_i4_i6_i7_saved_installation_requires_original_identity_but_survives_launch_rotation() {
    timeout(Duration::from_secs(25), async {
        let dir = tempdir().unwrap();
        let other = tempdir().unwrap();
        let vault = Vault::default();
        let root = dir.path();
        let mut first = vault.open(root, true).unwrap().unwrap();
        let peer = first.config.identity.peer();
        let initial = digest(&first);
        first.config.network = Network::Loopback;
        first.config.discovery = Discovery::Off;
        let (left, mut a) = DesktopLinks::bind(first.config, first.previews)
            .await
            .unwrap();
        let (right, mut b) = DesktopLinks::start(
            other.path(),
            Identity::disposable().unwrap(),
            machine(),
            "Laptop".into(),
        )
        .await
        .unwrap();
        let id = authorize(&left, &right).await;
        let (x, y) = tokio::join!(a.recv(), b.recv());
        assert!(x.unwrap().context().pairing() == id && y.unwrap().context().pairing() == id);
        left.node().shutdown().await.unwrap();
        drop((left, a));
        let bytes = std::fs::read(root.join("link-list.v1")).unwrap();
        let original = vault.identity.0.lock().unwrap().value.take().unwrap();
        for initiated in [false, true] {
            assert!(matches!(
                vault.open(root, initiated),
                Err(Error::Identity(IdentityError::Missing))
            ));
        }
        assert_eq!(vault.identity.0.lock().unwrap().inserts, 1);
        vault.identity.0.lock().unwrap().value = Some((original.0, [7; 32]));
        assert!(matches!(vault.open(root, true), Err(Error::Store)));
        vault.identity.0.lock().unwrap().value = Some(original);
        vault.launch.0.lock().unwrap().value = None;
        let mut reopened = vault.open(root, false).unwrap().unwrap();
        assert!(reopened.config.identity.peer() == peer && digest(&reopened) != initial);
        assert_eq!(vault.launch.0.lock().unwrap().inserts, 2);
        assert!(std::fs::read(root.join("link-list.v1")).unwrap() == bytes);
        reopened.config.network = Network::Loopback;
        reopened.config.discovery = Discovery::Off;
        let (again, mut incoming) = DesktopLinks::bind(reopened.config, reopened.previews)
            .await
            .unwrap();
        let Reply::Invitation { text, .. } = right.perform(Action::Host).await.unwrap() else {
            panic!()
        };
        assert!(matches!(
            again.perform(Action::Join { invitation: text }).await,
            Ok(Reply::Refreshed)
        ));
        let (x, y) = tokio::join!(incoming.recv(), b.recv());
        assert!(x.unwrap().context().pairing() == id && y.unwrap().context().pairing() == id);
        again.stop_node().await.unwrap();
        right.node().shutdown().await.unwrap();
    })
    .await
    .expect("installation test timeout");
}

#[test]
fn i6_reset_is_specific_to_the_confirmed_missing_device_installation() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let vault = Vault::default();
    let id = vault.open(root, true).unwrap().unwrap().machine.id;
    let original = vault.identity.0.lock().unwrap().value.take();
    let staged = root.join("link-staged.v1");
    let legacy = root.join("devices.v2");
    std::fs::write(&legacy, b"legacy").unwrap();
    std::fs::write(&staged, b"interrupted").unwrap();
    let reset = vault.missing(root);
    assert!(
        reset
            .reset(root, Uuid::new_v4(), vault.identity.clone())
            .is_err()
    );
    let reset = vault.missing(root);
    let token = reset.token;
    vault.identity.0.lock().unwrap().value = original;
    assert!(reset.reset(root, token, vault.identity.clone()).is_err());
    vault.identity.0.lock().unwrap().value = None;
    let reset = vault.missing(root);
    let token = reset.token;
    std::fs::write(&staged, b"new content").unwrap();
    let preview = root.join(format!("viewer-preview-{}.json", Uuid::new_v4()));
    std::fs::write(&preview, b"replacement").unwrap();
    assert!(reset.reset(root, token, vault.identity.clone()).is_err());
    assert_eq!(std::fs::read(&staged).unwrap(), b"new content");
    assert_eq!(std::fs::read(&preview).unwrap(), b"replacement");
    let reset = vault.missing(root);
    let token = reset.token;
    reset.reset(root, token, vault.identity.clone()).unwrap();
    assert!(!preview.exists());
    assert!(vault.open(root, false).unwrap().is_none());
    assert_eq!(vault.open(root, true).unwrap().unwrap().machine.id, id);
    assert_eq!(std::fs::read(&legacy).unwrap(), b"legacy");
    assert_eq!(vault.identity.0.lock().unwrap().inserts, 2);
    assert_eq!(vault.launch.0.lock().unwrap().inserts, 1);
}

#[test]
fn i6_corrupt_saved_files_only_allow_retry_even_when_the_device_key_is_missing() {
    for name in ["link-list.v1", "link-removal.v1"] {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let vault = Vault::default();
        drop(vault.open(root, true).unwrap());
        vault.identity.0.lock().unwrap().value = None;
        std::fs::write(root.join(name), b"truncated").unwrap();
        assert!(matches!(vault.open(root, false), Err(Error::Store)));
        assert_eq!(std::fs::read(root.join(name)).unwrap(), b"truncated");
        assert_eq!(vault.identity.0.lock().unwrap().inserts, 1);
    }
}

#[tokio::test]
async fn i5_i14_restart_and_network_change_without_discovery_or_invitation() {
    let dir = tempdir().unwrap();
    let other = tempdir().unwrap();
    let vault = Vault::default();
    let open = |initiated| {
        let mut installation = vault.open(dir.path(), initiated).unwrap().unwrap();
        installation.config.network = Network::Loopback;
        installation.config.discovery = Discovery::Off;
        installation
    };
    let (host, mut incoming) = DesktopLinks::start(
        other.path(),
        Identity::disposable().unwrap(),
        machine(),
        "Office".into(),
    )
    .await
    .unwrap();
    let first = open(true);
    let (dialer, mut outgoing) = DesktopLinks::bind(first.config, first.previews)
        .await
        .unwrap();
    dialer.follow_routes(first.routes, &tokio::runtime::Handle::current());
    let id = authorize(&host, &dialer).await;
    let (x, y) = timeout(Duration::from_secs(9), async {
        tokio::join!(incoming.recv(), outgoing.recv())
    })
    .await
    .expect("no initial admitted link");
    let (x, y) = (x.unwrap(), y.unwrap());
    assert!(x.context().pairing() == id && y.context().pairing() == id);
    timeout(Duration::from_secs(3), async {
        while !dir.path().join("link-routes.v1").is_file() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("desktop did not save its admitted route");
    dialer.stop_node().await.unwrap();
    drop((dialer, outgoing, x, y));
    let second = open(false);
    let (again, mut outgoing) = DesktopLinks::bind(second.config, second.previews)
        .await
        .unwrap();
    again.follow_routes(second.routes, &tokio::runtime::Handle::current());
    for network_change in [false, true] {
        let (x, y) = timeout(Duration::from_secs(9), async {
            tokio::join!(incoming.recv(), outgoing.recv())
        })
        .await
        .expect("no reconnect");
        let (x, y) = (x.unwrap(), y.unwrap());
        assert!(x.context().pairing() == id && y.context().pairing() == id);
        if !network_change {
            again.node().network_changed().await.unwrap();
            y.context().disconnect();
        }
    }
    again.node().remove(id).await.unwrap();
    again.stop_node().await.unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("link-routes.v1")).unwrap()).unwrap();
    assert_eq!(saved["routes"], serde_json::json!([]));
    host.node().shutdown().await.unwrap();
}

#[test]
fn restoring_workspace_files_does_not_restore_trust() {
    use crate::peers::links::installation::trust_directory;
    let local = tempdir().unwrap();
    let channel = "com.muselab.reverie.dev";
    let app = local.path().join(channel);
    let old = app.join("session-hosts");
    std::fs::create_dir_all(&old).unwrap();
    // A workspace restore can bring back records from a pre-release app.
    // Even with its vault still present, those records must not be loaded.
    let vault = Vault::default();
    drop(vault.open(&old, true).unwrap().unwrap());
    std::fs::write(old.join("link-list.v1"), b"stale").unwrap();
    let before = vault.identity.0.lock().unwrap().reads;
    let root = trust_directory(local.path(), channel).unwrap();
    assert!(!root.starts_with(&old));
    #[cfg(windows)]
    assert_eq!(root.parent(), Some(local.path()));
    assert!(vault.open(&root, false).unwrap().is_none());
    assert_eq!(vault.identity.0.lock().unwrap().reads, before);
    assert!(!root.join("machine.id").exists());
    assert_eq!(std::fs::read(old.join("link-list.v1")).unwrap(), b"stale");
    let other = "com.muselab.reverie";
    std::fs::create_dir_all(local.path().join(other)).unwrap();
    assert_ne!(trust_directory(local.path(), other).unwrap(), root);
}
