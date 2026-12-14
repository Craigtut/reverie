use super::*;
use device_link::{Identity, Role, Validator};
use reverie_peer::link::DeviceKind;
use tempfile::tempdir;

fn fixture(local: PeerId) -> List {
    let machine = Machine {
        id: Uuid::new_v4(),
        kind: DeviceKind::Desktop,
    };
    let owner = Machine {
        id: Uuid::new_v4(),
        kind: DeviceKind::Desktop,
    };
    let peer = Identity::disposable().unwrap().peer();
    let entry = Record {
        local,
        peer,
        pairing: PairingId::from_bytes([5; 16]),
        attempt: AttemptId::from_bytes([6; 16]),
        digest: [7; 32],
        binding: owner
            .enroll(peer, &machine.enrollment("Studio".into()))
            .unwrap(),
        role: Role::Both,
        state: State::Active,
        deadline: None,
        peer_confirmed: false,
    };
    List {
        revision: 4,
        entries: vec![entry],
        ..List::default()
    }
}

#[test]
fn approved_names_stay_with_their_machines_on_reopen() {
    let dir = tempdir().unwrap();
    let local = Identity::disposable().unwrap().peer();
    let mut list = fixture(local);
    let mut second = fixture(local).entries.remove(0);
    second.pairing = PairingId::from_bytes([8; 16]);
    second.attempt = AttemptId::from_bytes([9; 16]);
    let owner = Machine {
        id: Uuid::new_v4(),
        kind: DeviceKind::Desktop,
    };
    let phone = Machine {
        id: Uuid::new_v4(),
        kind: DeviceKind::Phone,
    };
    let label = format!("\"{}\"", "é".repeat(31));
    second.role = phone.kind.role();
    second.binding = owner
        .enroll(second.peer, &phone.enrollment(label.clone()))
        .unwrap();
    list.entries.push(second);
    let path = dir.path().join(LIST);
    let bytes = encode(local, &list).unwrap();
    session_files::replace(&path, &bytes).unwrap();
    let reopened = FileStore::open(dir.path(), local).unwrap().load().unwrap();
    assert!(reopened.entries == list.entries);
    for (entry, expected) in reopened.entries.iter().zip(["Studio", &label]) {
        let (machine, name) = Machine::approved(&entry.binding).unwrap();
        assert_eq!(name, expected);
        assert_eq!(entry.binding.unique, machine.id.as_bytes());
        owner
            .preface(entry.peer, &entry.binding, &machine.preface_bytes())
            .unwrap();
    }

    let mut stored: Stored = serde_json::from_slice(&bytes).unwrap();
    for invalid in [String::new(), "bad\nname".into(), format!("{label}x")] {
        stored.entries[1].name = invalid;
        session_files::replace(&path, &serde_json::to_vec(&stored).unwrap()).unwrap();
        assert!(matches!(
            FileStore::open(dir.path(), local).unwrap().load(),
            Err(StoreError::Corrupt)
        ));
    }
}

#[cfg(unix)]
#[test]
fn i6_i14_restore_does_not_wait_for_an_inherited_descriptor_to_close() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let owner = Ownership::acquire(root).unwrap();
    let inherited = owner.lock.0.try_clone().unwrap();
    let store = owner.bind(Identity::disposable().unwrap().peer());
    assert!(Ownership::acquire(root).is_err());
    drop(store);
    let next = Ownership::acquire(root).unwrap();
    drop(inherited);
    assert!(Ownership::acquire(root).is_err());
    drop(next);
    Ownership::acquire(root).unwrap();
}

#[test]
fn i6_removal_recovery_is_idempotent_before_and_after_list_replacement() {
    for written in [false, true] {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let local = Identity::disposable().unwrap().peer();
        let mut list = fixture(local);
        let id = list.entries[0].pairing;
        let file = FileStore::open(root, local).unwrap();
        assert!(FileStore::open(root, local).is_err());
        session_files::replace(&root.join(LIST), &encode(local, &list).unwrap()).unwrap();
        file.intend(list.revision, id).unwrap();
        if written {
            list.entries.clear();
            list.retired.insert(id);
            list.revision += 1;
            session_files::replace(&root.join(LIST), &encode(local, &list).unwrap()).unwrap();
        }
        drop(file);
        // Inspecting for missing-key recovery must not apply the journal.
        let before = fs::read(root.join(LIST)).unwrap();
        let journal = fs::read(root.join(INTENT)).unwrap();
        Ownership::acquire(root).unwrap().snapshot().unwrap();
        assert_eq!(fs::read(root.join(LIST)).unwrap(), before);
        assert_eq!(fs::read(root.join(INTENT)).unwrap(), journal);
        for _ in 0..2 {
            let recovered = FileStore::open(root, local).unwrap().load().unwrap();
            assert_eq!(recovered.revision, 5);
            assert!(recovered.entries.is_empty() && recovered.retired.contains(&id));
            assert!(!root.join(INTENT).exists());
        }
    }
}

#[test]
fn i4_i6_i9_staging_is_inert_and_an_invalid_store_never_looks_empty() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let local = Identity::disposable().unwrap().peer();
    let list = fixture(local);
    let bytes = encode(local, &list).unwrap();
    let file = FileStore::open(root, local).unwrap();
    session_files::replace(&root.join(STAGED), &bytes).unwrap();
    assert!(file.load().unwrap().entries.is_empty());
    assert!(matches!(
        decode(Identity::disposable().unwrap().peer(), &bytes),
        Err(StoreError::Restored)
    ));
    for prefix in 0..bytes.len() {
        assert!(decode(local, &bytes[..prefix]).is_err());
    }
    session_files::replace(&root.join(LIST), &bytes).unwrap();
    assert!(file.load().unwrap().entries == list.entries);
    file.intend(1, list.entries[0].pairing).unwrap();
    assert!(matches!(file.load(), Err(StoreError::Corrupt)));
    fs::remove_file(root.join(INTENT)).unwrap();
    File::create(root.join(LIST))
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    assert!(matches!(file.load(), Err(StoreError::Corrupt)));
}

#[test]
fn i6_missing_staging_file_after_durable_intent_finishes_removal_on_reopen() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let local = Identity::disposable().unwrap().peer();
    let list = fixture(local);
    let id = list.entries[0].pairing;
    let file = FileStore::open(root, local).unwrap();
    session_files::replace(&root.join(LIST), &encode(local, &list).unwrap()).unwrap();
    let path = root.join(INTENT);
    let staged = session_files::stage(&path, &file.intent(list.revision, id)).unwrap();
    let error = file.install(Some(staged)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(root.join(INTENT).is_file());
    assert!(
        decode(local, &fs::read(root.join(LIST)).unwrap())
            .unwrap()
            .entries
            == list.entries
    );
    drop(file);
    let recovered = FileStore::open(root, local).unwrap().load().unwrap();
    assert_eq!(recovered.revision, list.revision + 1);
    assert!(recovered.entries.is_empty() && recovered.retired.contains(&id));
}

#[cfg(feature = "device-link-loopback")]
#[tokio::test]
async fn i6_removal_fences_access_through_file_failure_and_lost_commit_result() {
    use super::super::{Action, Actions, DesktopLinks, Reply};
    use device_link::{Config, Discovery, Network, PairedNode, ReleaseChannel};
    use std::sync::Arc;

    // The adapter finishes its actual write. Lose only the reply to the
    // trust writer, so the running process must report uncertainty.
    struct LostReply(FileStore);
    impl TrustStore for LostReply {
        fn load(&self) -> Result<List, StoreError> {
            self.0.load()
        }
        fn commit(&self, expected: u64, next: &List, permit: CommitPermit<'_>) -> Outcome {
            assert_eq!(self.0.commit(expected, next, permit), Outcome::Committed);
            Outcome::Unknown
        }
    }

    for (written, blocked) in [(false, STAGED), (false, INTENT), (true, STAGED)] {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let identity = Identity::disposable().unwrap();
        let local = identity.peer();
        let list = fixture(local);
        let id = list.entries[0].pairing;
        let peer = list.entries[0].peer;
        let file = FileStore::open(root, local).unwrap();
        session_files::replace(&root.join(LIST), &encode(local, &list).unwrap()).unwrap();
        let store: Arc<dyn TrustStore> = if written {
            Arc::new(LostReply(file))
        } else {
            // Real filesystem error before intent or list replacement.
            fs::create_dir(root.join(blocked).with_extension("pending")).unwrap();
            Arc::new(file)
        };
        let machine = Machine {
            id: Uuid::new_v4(),
            kind: DeviceKind::Desktop,
        };
        let config = Config {
            app: "reverie".into(),
            channel: ReleaseChannel::Development,
            network: Network::Loopback,
            discovery: Discovery::Off,
            identity,
            enrollment: machine.enrollment("Disposable desktop".into()),
            preface: machine.preface_bytes(),
            validators: Arc::new(machine),
            store,
        };
        let (node, _incoming) = PairedNode::start(&tokio::runtime::Handle::current(), config)
            .await
            .unwrap();
        let desktop = DesktopLinks {
            terminals: crate::peers::links::terminal::Terminals::new(
                tokio::runtime::Handle::current(),
            ),
            node: Arc::new(node),
            routes: tokio::sync::Mutex::new(None),
            sessions: None,
            actions: tokio::sync::Mutex::new(Actions::default()),
        };
        assert!(desktop.node.route_target(peer, id).await.is_ok());
        let pairing = Uuid::from_bytes(*id.as_bytes());
        let Reply::Status { grants, .. } = desktop.perform(Action::Status).await.unwrap() else {
            panic!()
        };
        assert_eq!(grants.len(), 1);
        let saved = &grants[0];
        assert_eq!(saved.name, "Studio");
        assert_eq!(saved.kind, "desktop");
        assert!(!saved.connected && !saved.peer_confirmed && !saved.suspended);
        assert_eq!(saved.pairing, pairing);
        let Reply::Removed {
            durable,
            suspended,
            cleanup_complete,
        } = desktop.perform(Action::Remove { pairing }).await.unwrap()
        else {
            panic!()
        };
        assert_eq!(durable, if written { "unknown" } else { "failed" });
        assert!(suspended && cleanup_complete);
        assert!(desktop.node.route_target(peer, id).await.is_err());
        let Reply::Status {
            grants, uncertain, ..
        } = desktop.perform(Action::Status).await.unwrap()
        else {
            panic!()
        };
        assert_eq!(uncertain, written);
        assert_eq!(grants.len(), 1);
        assert!(grants[0].suspended && grants[0].pairing == pairing);
        assert_eq!(grants[0].name, "Studio");
        assert!(!grants[0].connected);
        if written {
            assert!(matches!(
                desktop.perform(Action::Host).await,
                Err(device_link::Error::Uncertain)
            ));
        }
        if written {
            assert!(desktop.perform(Action::Remove { pairing }).await.is_err());
        } else {
            fs::remove_dir(root.join(blocked).with_extension("pending")).unwrap();
            assert!(matches!(
                desktop.perform(Action::Remove { pairing }).await,
                Ok(Reply::Removed {
                    durable: "committed",
                    suspended: false,
                    ..
                })
            ));
            assert!(desktop.node.route_target(peer, id).await.is_err());
        }
        desktop.node.shutdown().await.unwrap();
        let reopened = FileStore::open(root, local).unwrap().load().unwrap();
        assert!(reopened.retired.contains(&id));
        assert!(reopened.entries.is_empty());
        assert_eq!(reopened.revision, list.revision + 1);
    }
}

#[test]
fn i6_recovery_checks_list_uniqueness_and_journal_consistency() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let local = Identity::disposable().unwrap().peer();
    let mut list = fixture(local);
    list.entries.push(list.entries[0].clone());
    session_files::replace(&root.join(LIST), &encode(local, &list).unwrap()).unwrap();
    assert!(Ownership::acquire(root).unwrap().snapshot().is_err());
    list.entries.pop();
    session_files::replace(&root.join(LIST), &encode(local, &list).unwrap()).unwrap();
    FileStore::open(root, local)
        .unwrap()
        .intend(2, list.entries[0].pairing)
        .unwrap();
    assert!(Ownership::acquire(root).unwrap().snapshot().is_err());
    assert!(root.join(INTENT).is_file());
}

#[test]
fn i6_interrupted_missing_key_reset_preserves_a_retryable_retired_list() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let local = Identity::disposable().unwrap().peer();
    let list = fixture(local);
    let id = list.entries[0].pairing;
    session_files::replace(&root.join(LIST), &encode(local, &list).unwrap()).unwrap();
    FileStore::open(root, local)
        .unwrap()
        .intend(list.revision, id)
        .unwrap();
    let owner = Ownership::acquire(root).unwrap();
    let before = owner.snapshot().unwrap();
    owner.prepare_clear(&before).unwrap();
    drop(owner);
    assert!(!root.join(INTENT).exists());
    let recovered = FileStore::open(root, local).unwrap().load().unwrap();
    assert!(recovered.retired.contains(&id) && recovered.entries.is_empty());
    assert!(
        Ownership::acquire(root)
            .unwrap()
            .clear_if_unchanged(&before)
            .is_err()
    );
    let owner = Ownership::acquire(root).unwrap();
    let renewed = owner.snapshot().unwrap();
    owner.clear_if_unchanged(&renewed).unwrap();
    assert!(!root.join(LIST).exists());
}

#[tokio::test]
async fn i5_saved_route_is_available_after_the_host_is_offline_for_ten_minutes() {
    use device_link::{Config, Discovery, Network, PairedNode, ReleaseChannel};
    use std::{sync::Arc, time::Duration};
    let dir = tempdir().unwrap();
    let root = dir.path();
    let identity = Identity::disposable().unwrap();
    let local = identity.peer();
    let list = fixture(local);
    let peer = list.entries[0].peer;
    let id = Uuid::from_bytes(*list.entries[0].pairing.as_bytes());
    session_files::replace(&root.join(LIST), &encode(local, &list).unwrap()).unwrap();
    let silent = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let saved = serde_json::json!({"version": 1, "routes": [[id, silent.local_addr().unwrap()]]});
    session_files::replace(
        &root.join("link-routes.v1"),
        &serde_json::to_vec(&saved).unwrap(),
    )
    .unwrap();
    let routes = super::super::installation::SavedRoutes::open(root);
    let machine = Machine {
        id: Uuid::new_v4(),
        kind: DeviceKind::Desktop,
    };
    let config = Config {
        app: "reverie".into(),
        channel: ReleaseChannel::Development,
        network: Network::Loopback,
        discovery: Discovery::Off,
        identity,
        enrollment: machine.enrollment("Disposable desktop".into()),
        preface: machine.preface_bytes(),
        validators: Arc::new(machine),
        store: Arc::new(FileStore::open(root, local).unwrap()),
    };
    let (node, _incoming) = PairedNode::start(&tokio::runtime::Handle::current(), config)
        .await
        .unwrap();
    let node = Arc::new(node);
    let dialer = node.clone();
    let task = tokio::spawn(async move {
        routes.follow(&dialer).await;
    });
    tokio::time::timeout(Duration::from_secs(2), async {
        while node.reconnect(peer).await == Err(device_link::Error::Route) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(605)).await;
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    tokio::time::resume();
    assert_eq!(node.reconnect(peer).await, Ok(()));
    node.shutdown().await.unwrap();
    task.await.unwrap();
}

#[test]
fn i4_i10_pre_viewer_v1_phone_binding_reopens_without_changing_approved_identity() {
    let local = Identity::disposable().unwrap().peer();
    let peer = Identity::disposable().unwrap().peer();
    let machine = Uuid::new_v4();
    let grant = Uuid::new_v4();
    let mut binding = vec![2u8];
    binding.extend_from_slice(machine.as_bytes());
    // Historical records store device kind, never a transport role code.
    let legacy = serde_json::json!({"version":1,"local":local.as_bytes(),"revision":9,"retired":[],"entries":[{
        "peer":peer.as_bytes(),"attempt":Uuid::new_v4(),"pairing":grant,"digest":vec![7u8;32],"binding":binding,
        "name":"Pocket","state":"Active","deadline":null,"peer_confirmed":true
    }]});
    let list = decode(local, &serde_json::to_vec(&legacy).unwrap()).unwrap();
    let row = &list.entries[0];
    assert_eq!(row.role, Role::Viewer);
    assert_eq!(row.peer, peer);
    assert_eq!(Machine::approved(&row.binding).unwrap().0.id, machine);
    assert_eq!(row.pairing.as_bytes(), grant.as_bytes());
    assert_eq!(row.digest, [7; 32]);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&encode(local, &list).unwrap()).unwrap(),
        legacy
    );
}
