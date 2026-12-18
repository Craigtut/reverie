//! A phone's half of a link, built the way the mobile app builds it: the
//! shared pairing controller and the phone session service over a viewer
//! node. It pairs with a desktop, sees its workspace and acts on it.
use super::*;
use reverie_link::{Pairing, previews::PreviewCache};
use reverie_peer::PhoneSessions;

struct Phone {
    pairing: Pairing,
    sessions: PhoneSessions,
    machine: Machine,
    task: JoinHandle<()>,
    _root: tempfile::TempDir,
}

impl Phone {
    async fn open() -> Self {
        let machine = Machine {
            id: Uuid::new_v4(),
            kind: DeviceKind::Phone,
        };
        let root = tempdir().unwrap();
        let identity = Identity::disposable().unwrap();
        let local = identity.peer();
        let path = root.path().to_owned();
        let store = tokio::task::spawn_blocking(move || store::FileStore::open(&path, local))
            .await
            .unwrap()
            .unwrap();
        let config = Config {
            app: "reverie".into(),
            channel: ReleaseChannel::Development,
            network: Network::Loopback,
            discovery: Discovery::Off,
            identity,
            enrollment: machine.enrollment("Pocket".into()),
            preface: machine.preface_bytes(),
            validators: Arc::new(machine),
            store: Arc::new(store),
        };
        let (node, links) = PairedNode::start(&tokio::runtime::Handle::current(), config)
            .await
            .unwrap();
        let (sessions, service) = PhoneSessions::bind(&node, links);
        Self {
            pairing: Pairing::new(
                node,
                DeviceKind::Phone,
                PreviewCache::new(root.path().to_owned()),
            ),
            sessions,
            machine,
            task: tokio::spawn(service),
            _root: root,
        }
    }

    async fn wait(&self, phase: Phase) {
        let mut status = self.pairing.node().status();
        timeout(Duration::from_secs(8), async {
            while status.snapshot().attempt.phase != phase {
                status.changed().await.unwrap();
            }
        })
        .await
        .expect("phone did not reach requested phase");
    }

    async fn viewer(&self, id: PairingId) -> Arc<Viewer> {
        timeout(Duration::from_secs(8), async {
            loop {
                if let Some(viewer) = self.sessions.viewer(id) {
                    return viewer;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("phone viewer did not appear")
    }

    async fn close(self) {
        self.pairing.node().shutdown().await.unwrap();
        self.sessions.wait_stopped().await.unwrap();
        self.task.await.unwrap();
    }
}

async fn review(pairing: &Pairing, operation: Uuid) -> (Uuid, String, &'static str, &'static str) {
    let Reply::Review {
        decision,
        number,
        kind,
        access,
        ..
    } = pairing
        .perform(Action::Review { operation }, |_| async { true })
        .await
        .unwrap()
    else {
        panic!()
    };
    (decision, number, kind, access)
}

#[test]
fn a_phone_can_join_again_after_an_attempt_ends() {
    let runtime = crate::crash_log::device_link::runtime().unwrap();
    runtime.block_on(async {
        let task = runtime.spawn(async {
            let desktop = Desktop::open("Studio").await;
            let phone = Phone::open().await;
            for round in 0..3 {
                let Reply::Invitation {
                    operation, text, ..
                } = desktop.links.perform(Action::Host).await.unwrap()
                else {
                    panic!()
                };
                let Reply::Started { .. } = phone
                    .pairing
                    .perform(Action::Join { invitation: text }, |_| async { true })
                    .await
                    .unwrap_or_else(|e| panic!("join in round {round}: {e:?}"))
                else {
                    panic!()
                };
                phone.wait(Phase::Reviewing).await;
                // The computer abandons the attempt. The phone must stay usable.
                desktop
                    .links
                    .perform(Action::Cancel { operation })
                    .await
                    .unwrap();
                timeout(Duration::from_secs(8), async {
                    let mut status = phone.pairing.node().status();
                    while !matches!(
                        status.snapshot().attempt.phase,
                        Phase::Cancelled | Phase::Failed | Phase::Expired
                    ) {
                        status.changed().await.unwrap();
                    }
                })
                .await
                .expect("phone attempt did not end");
            }
            tokio::join!(desktop.close(), phone.close());
        });
        timeout(Duration::from_secs(40), task)
            .await
            .expect("rejoin deadline")
            .unwrap();
    });
}

#[test]
fn a_phone_pairs_with_a_desktop_views_its_workspace_and_acts_on_it() {
    let runtime = crate::crash_log::device_link::runtime().unwrap();
    runtime.block_on(async {
        let task = runtime.spawn(phone_exercise());
        timeout(Duration::from_secs(35), task)
            .await
            .expect("phone session deadline")
            .unwrap();
    });
}

async fn phone_exercise() {
    let desktop = Desktop::open("Studio").await;
    let phone = Phone::open().await;

    // A phone joins, never hosts.
    assert!(
        phone
            .pairing
            .perform(Action::Host, |_| async { true })
            .await
            .is_err()
    );
    let Reply::Invitation {
        operation: hosted,
        text,
        ..
    } = desktop.links.perform(Action::Host).await.unwrap()
    else {
        panic!()
    };
    let Reply::Started { operation: joined } = phone
        .pairing
        .perform(Action::Join { invitation: text }, |_| async { true })
        .await
        .unwrap()
    else {
        panic!()
    };
    wait(&desktop.links, Phase::Reviewing).await;
    phone.wait(Phase::Reviewing).await;
    let (left, number) = displayed(&desktop.links, hosted).await;
    let (right, other, kind, access) = review(&phone.pairing, joined).await;
    assert_eq!(number, other);
    // Each side describes the other device and what this pairing allows.
    assert_eq!(kind, "desktop");
    assert!(access.starts_with("This phone can view the computer"));
    desktop
        .links
        .perform(Action::Approve { decision: left })
        .await
        .unwrap();
    phone
        .pairing
        .perform(Action::Approve { decision: right }, |_| async { true })
        .await
        .unwrap();
    wait(&desktop.links, Phase::Done).await;
    phone.wait(Phase::Done).await;
    let id = phone
        .pairing
        .node()
        .status()
        .snapshot()
        .attempt
        .saved
        .unwrap();

    let viewer = phone.viewer(id).await;
    let workspace = observed(&viewer, |v| v.workspace.is_some())
        .await
        .workspace
        .unwrap();
    assert_eq!(workspace.machine_id, desktop.machine.id);
    assert_eq!(workspace.projects[0].name, "Studio");
    // The desktop only serves a phone. It never opens a viewer of the phone.
    assert!(desktop.sessions.viewer(id).is_none());

    // The phone lists the computer the way the web app reads it.
    let snapshot = || {
        serde_json::to_value(
            phone
                .pairing
                .snapshot(1, "This device".into(), |id| phone.sessions.viewer(id)),
        )
        .unwrap()
    };
    let row = snapshot();
    assert_eq!(row["previews"], serde_json::json!({}));
    assert_eq!(row["devices"].as_array().unwrap().len(), 1);
    assert_eq!(row["devices"][0]["phase"], "online");

    // Reopen the saved list with this real roster before a viewer has
    // delivered a projection. A saved name cannot populate a live workspace.
    let pairing = Uuid::from_bytes(*id.as_bytes());
    let cache = || PreviewCache::new(phone._root.path().to_owned());
    let waiting = reverie_peer::Devices::list(
        "This device".into(),
        &phone.pairing.node().status().snapshot(),
        |_| None,
    );
    let saved = cache().refresh(waiting.views());
    let saved = serde_json::to_value(&saved[&pairing]).unwrap();
    assert_eq!(saved["projects"][0]["name"], "Studio");
    assert!(saved.get("control").is_none());
    assert!(waiting.views().all(|(_, view)| view.workspace.is_none()));

    // Drop the viewer’s candidates and force the desktop to redial.
    // The application roles must survive a change in transport direction.
    let node = desktop.links.node();
    let pocket = phone.pairing.node();
    let mut status = node.status();
    timeout(Duration::from_secs(3), async {
        while !status
            .snapshot()
            .learned_routes(id)
            .is_some_and(|r| r.reported.as_ref().is_some_and(|a| !a.is_empty()))
        {
            status.changed().await.unwrap();
        }
    })
    .await
    .expect("no return address for viewer");
    assert_eq!(node.last_route(pocket.peer()).await, Ok(None));
    pocket.network_changed().await.unwrap();
    let old = viewer.session().unwrap();
    old.disconnect();
    node.reconnect(pocket.peer()).await.unwrap();
    timeout(Duration::from_secs(8), async {
        while !viewer
            .session()
            .is_some_and(|s| s.connection() != old.connection())
        {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("desktop did not reconnect to viewer");
    observed(&viewer, |v| v.workspace.is_some()).await;
    assert!(node.last_route(pocket.peer()).await.unwrap().is_some());
    assert!(desktop.sessions.viewer(id).is_none());

    // A command addressed to the desktop's machine reaches its owner.
    let session = viewer.session().unwrap();
    phone
        .sessions
        .command(Command {
            owner: desktop.machine.id,
            connection: session.connection(),
            operation_id: Uuid::new_v4(),
            action: reverie_peer::Action::CreateTopic {
                project_id: workspace.projects[0].id,
                title: "From the phone".into(),
            },
        })
        .unwrap();
    observed(&viewer, |view| {
        view.workspace
            .as_ref()
            .is_some_and(|w| w.topics.iter().any(|t| t.title == "From the phone"))
    })
    .await;
    // A command for an unknown computer is refused locally.
    assert!(
        phone
            .sessions
            .command(Command {
                owner: phone.machine.id,
                connection: session.connection(),
                operation_id: Uuid::new_v4(),
                action: reverie_peer::Action::CreateTopic {
                    project_id: workspace.projects[0].id,
                    title: "Nowhere".into(),
                },
            })
            .is_err()
    );

    assert_eq!(snapshot()["previews"], serde_json::json!({}));
    assert!(
        serde_json::to_string(&cache().refresh(waiting.views()))
            .unwrap()
            .contains("From the phone")
    );

    // Removing from the phone clears its viewer and the saved names.
    let sessions = phone.sessions.clone();
    let removed = phone
        .pairing
        .perform(Action::Remove { pairing }, |id| async move {
            timeout(Duration::from_secs(3), sessions.wait_removed(id))
                .await
                .unwrap_or(false)
        })
        .await
        .unwrap();
    assert!(matches!(
        removed,
        Reply::Removed {
            durable: "committed",
            cleanup_complete: true,
            ..
        }
    ));
    assert!(cache().refresh(waiting.views()).is_empty());
    assert!(phone.sessions.viewer(id).is_none());
    assert!(viewer.view().workspace.is_none());
    tokio::join!(desktop.close(), phone.close());
}
