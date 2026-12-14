use super::*;
use device_link::TrustStore;
use tempfile::tempdir;
use tokio::time::{Duration, timeout};

async fn wait(links: &DesktopLinks, phase: Phase) {
    let mut status = links.node.status();
    timeout(Duration::from_secs(8), async {
        while status.snapshot().attempt.phase != phase {
            status.changed().await.unwrap();
        }
    })
    .await
    .expect("pairing did not reach requested phase");
}

fn machine() -> Machine {
    Machine {
        id: Uuid::new_v4(),
        kind: DeviceKind::Desktop,
    }
}

#[test]
fn i4_comparison_preserves_leading_zeroes() {
    assert_eq!(comparison(0), "000000");
    assert_eq!(comparison(7), "000007");
    assert_eq!(comparison(999_999), "999999");
}

async fn displayed(links: &DesktopLinks, operation: Uuid) -> (Uuid, String) {
    let reply = links.perform(Action::Review { operation }).await.unwrap();
    let Reply::Review {
        decision, number, ..
    } = reply
    else {
        panic!()
    };
    assert_eq!(number.len(), 6);
    assert!(number.bytes().all(|b| b.is_ascii_digit()));
    (decision, number)
}

#[tokio::test]
async fn i3_i4_i6_i7_desktop_confirm_cancel_remove_and_reopen() {
    let left = tempdir().unwrap();
    let right = tempdir().unwrap();
    let (host, mut host_links) = DesktopLinks::start(
        left.path(),
        Identity::disposable().unwrap(),
        machine(),
        "Desktop A".into(),
    )
    .await
    .unwrap();
    let (joiner, mut joining_links) = DesktopLinks::start(
        right.path(),
        Identity::disposable().unwrap(),
        machine(),
        "Desktop B".into(),
    )
    .await
    .unwrap();
    let Reply::Invitation { operation: old, .. } = host.perform(Action::Host).await.unwrap() else {
        panic!()
    };
    let Reply::Progress { attempt } = host
        .perform(Action::Cancel { operation: old })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(attempt.phase, "cancelled");
    let Reply::Invitation {
        operation: a,
        text,
        qr,
        ..
    } = host.perform(Action::Host).await.unwrap()
    else {
        panic!()
    };
    // Avoid printing either representation on assertion failure.
    assert!(qr::rows(&text).as_ref() == Some(&qr));
    assert!(matches!(
        host.perform(Action::Cancel { operation: old }).await,
        Err(Error::Retired)
    ));
    let Reply::Started { operation: b } = joiner
        .perform(Action::Join {
            invitation: text.clone(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    wait(&host, Phase::Reviewing).await;
    wait(&joiner, Phase::Reviewing).await;
    let (old_decision, _) = displayed(&host, a).await;
    let (approve_a, number_a) = displayed(&host, a).await;
    let (approve_b, number_b) = displayed(&joiner, b).await;
    assert_eq!(number_a, number_b);
    let status = serde_json::to_string(&host.perform(Action::Status).await.unwrap()).unwrap();
    assert!(
        !status.contains(&text)
            && !status.contains(r#""qr""#)
            && !status.contains(&qr[qr.len() / 2])
            && !status.contains("Desktop B")
            && !status.contains("number")
            && !status.contains("decision")
            && !status.contains("peerId")
    );
    assert!(matches!(
        host.perform(Action::Approve {
            decision: old_decision
        })
        .await,
        Err(Error::Retired)
    ));
    // The single-threaded executor cannot service the queued vote during
    // this first poll. Drop the waiter before the node can reply.
    {
        let mut vote = std::pin::pin!(host.perform(Action::Approve {
            decision: approve_a
        }));
        std::future::poll_fn(|cx| {
            assert!(vote.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
    }
    wait(&host, Phase::Approved).await;
    assert!(matches!(
        host.perform(Action::Approve {
            decision: approve_a
        })
        .await,
        Err(Error::Retired)
    ));
    assert_eq!(host.node.status().snapshot().trust.active, 0);
    joiner
        .perform(Action::Approve {
            decision: approve_b,
        })
        .await
        .unwrap();
    wait(&host, Phase::Done).await;
    wait(&joiner, Phase::Done).await;
    let Reply::Status { grants, .. } = host.perform(Action::Status).await.unwrap() else {
        panic!()
    };
    assert_eq!(grants.len(), 1);
    let pairing = grants[0].pairing;
    assert!(grants[0].peer_confirmed);
    let (owner, viewer) = timeout(Duration::from_secs(14), async {
        tokio::join!(host_links.recv(), joining_links.recv())
    })
    .await
    .expect("no fresh admission after pairing");
    let (owner, viewer) = (owner.unwrap(), viewer.unwrap());
    assert!(owner.id() == viewer.id());
    assert_eq!(owner.context().pairing().as_bytes(), pairing.as_bytes());
    let mut status = host.node.status();
    timeout(Duration::from_secs(2), async {
        while !status.snapshot().is_connected(owner.context().pairing()) {
            status.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    let visible = serde_json::to_value(host.perform(Action::Status).await.unwrap()).unwrap();
    let row = &visible["grants"][0];
    assert_eq!(row["name"], "Desktop B");
    assert_eq!(row["kind"], "desktop");
    assert_eq!(row["connected"], true);
    assert_eq!(row["versionMismatch"], false);
    assert_eq!(row["peerConfirmed"], true);
    assert_eq!(row["suspended"], false);
    assert_eq!(visible["cleanupPending"], false);
    for key in [
        "peer",
        "binding",
        "machineId",
        "routes",
        "digest",
        "decision",
        "number",
    ] {
        assert!(row.get(key).is_none());
    }
    assert!(Machine::remote(&owner).is_ok() && Machine::remote(&viewer).is_ok());
    timeout(Duration::from_secs(3), async {
        let mut request = viewer.open(device_link::Kind::Control).await.unwrap();
        let mut response = owner.accept().await.unwrap();
        request.write(b"ping").await.unwrap();
        assert_eq!(response.read(4).await.unwrap().bytes(), b"ping");
    })
    .await
    .expect("desktop control stream");
    let Reply::Invitation {
        operation: later, ..
    } = host.perform(Action::Host).await.unwrap()
    else {
        panic!()
    };
    host.perform(Action::Cancel { operation: later })
        .await
        .unwrap();
    let Reply::Progress { attempt } = host
        .perform(Action::Progress { operation: a })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(attempt.pairing, Some(pairing));
    assert_eq!(attempt.saved, Some(pairing));
    assert_eq!(attempt.attempt, Some(grants[0].attempt));
    let Reply::Progress { attempt: prior } = host
        .perform(Action::Progress { operation: old })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_ne!(attempt.attempt, prior.attempt);
    assert_eq!(prior.phase, "cancelled");
    assert_eq!(prior.saved, None);
    let local = host.node.peer();
    let remote = joiner.node.peer();
    assert!(matches!(
        host.perform(Action::Remove { pairing }).await.unwrap(),
        Reply::Removed {
            durable: "committed",
            suspended: false,
            cleanup_complete: true
        }
    ));
    assert!(owner.context().try_reserve(|| ()).is_err());
    host.node.shutdown().await.unwrap();
    joiner.node.shutdown().await.unwrap();
    let removed = store::FileStore::open(left.path(), local)
        .unwrap()
        .load()
        .unwrap();
    assert!(
        removed.entries.is_empty()
            && removed
                .retired
                .contains(&PairingId::from_bytes(*pairing.as_bytes()))
    );
    let saved = store::FileStore::open(right.path(), remote)
        .unwrap()
        .load()
        .unwrap();
    assert!(saved.entries.len() == 1 && saved.entries[0].peer_confirmed);
}

#[test]
fn i7_private_diagnostics_cover_workers_commands_and_provider_panics() {
    use crate::crash_log::{self, device_link as diagnostics};
    use device_link::{IdentityError, IdentitySource};

    // Hooks and the diagnostic subscriber belong to an isolated child.
    const CHILD: &str = "REVERIE_TEST_LINK_DIAGNOSTICS_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let dir = tempdir().unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(dir.path())
            .env(CHILD, "1")
            .args([
                "--exact",
                "peers::links::tests::i7_private_diagnostics_cover_workers_commands_and_provider_panics",
                "--nocapture",
            ])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        let stderr = String::from_utf8_lossy(&result.stderr);
        let log = std::fs::read_to_string(dir.path().join(if cfg!(debug_assertions) {
            "reverie-dev-crashes.log"
        } else {
            "crash.log"
        }))
        .unwrap();
        assert!(result.status.success(), "diagnostic child failed");
        assert!(stdout.contains("public-before") && stdout.contains("public-after"));
        assert_eq!(stderr.matches("Details withheld").count(), 2);
        assert!(log.contains("Reverie device link panic") && log.contains("location:"));
        for text in [stdout.as_ref(), stderr.as_ref(), log.as_str()] {
            for needle in [
                "fixture-seed",
                "fixture-secret",
                "fixture-invitation",
                "192.0.2.78",
            ] {
                assert!(!text.contains(needle), "private marker reached diagnostics");
            }
        }
        return;
    }

    struct FailingSource;
    impl IdentitySource for FailingSource {
        fn load_into(&self, dst: &mut [u8; 32]) -> Result<(), IdentityError> {
            dst[..12].copy_from_slice(b"fixture-seed");
            tracing::error!(target: "iroh", "192.0.2.78");
            panic!(
                "{} fixture-secret",
                std::str::from_utf8(&dst[..12]).unwrap()
            );
        }
    }

    crash_log::protect_stderr();
    // No file hook is available here, as on a failed app-data lookup.
    let no_sink = diagnostics::runtime().unwrap();
    let failure = no_sink
        .block_on(async { tokio::spawn(async { panic!("fixture-secret before setup") }).await });
    assert!(failure.unwrap_err().is_panic());
    drop(no_sink);
    crash_log::install_dev();
    crash_log::install_release(std::env::current_dir().unwrap(), "diagnostic-test".into());
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .finish(),
    )
    .unwrap();
    tracing::error!(target: "iroh", "public-before");
    let runtime = diagnostics::runtime().unwrap();
    runtime.block_on(async {
        assert!(!diagnostics::private());
        diagnostics::command(async {
            tracing::error!(target: "iroh", "fixture-invitation");
            tokio::task::yield_now().await;
            tracing::error!(target: "noq", "fixture-secret");
        })
        .await;
        assert!(!diagnostics::private());
        let failure = runtime
            .spawn(async {
                tracing::error!(target: "iroh", "fixture-secret");
                let identity = Identity::from_source(
                    Identity::disposable().unwrap().peer(),
                    Arc::new(FailingSource),
                );
                let dir = tempdir().unwrap();
                let (links, _incoming) = DesktopLinks::start(
                    dir.path(),
                    identity,
                    machine(),
                    "Disposable desktop".into(),
                )
                .await
                .unwrap();
                let failure = links.perform(Action::Host).await.err();
                let status =
                    serde_json::to_string(&links.perform(Action::Status).await.unwrap()).unwrap();
                assert!(!status.contains("fixture-"));
                links.node.shutdown().await.unwrap();
                failure
            })
            .await
            .unwrap();
        assert_eq!(failure, Some(Error::Identity(IdentityError::Unavailable)));
    });
    tracing::error!(target: "iroh", "public-after");
}

async fn authorize(a: &DesktopLinks, b: &DesktopLinks) -> PairingId {
    let Reply::Invitation {
        operation: first,
        text,
        ..
    } = a.perform(Action::Host).await.unwrap()
    else {
        panic!()
    };
    let Reply::Started { operation: second } =
        b.perform(Action::Join { invitation: text }).await.unwrap()
    else {
        panic!()
    };
    wait(a, Phase::Reviewing).await;
    wait(b, Phase::Reviewing).await;
    let (left, number) = displayed(a, first).await;
    let (right, other) = displayed(b, second).await;
    assert_eq!(number, other);
    a.perform(Action::Approve { decision: left }).await.unwrap();
    b.perform(Action::Approve { decision: right })
        .await
        .unwrap();
    wait(a, Phase::Done).await;
    wait(b, Phase::Done).await;
    a.node.status().snapshot().attempt.saved.unwrap()
}

mod enrollment;
mod installation;
mod restart;
mod sessions;
mod versions;

#[tokio::test]
async fn i14_stopped_service_cannot_report_a_healthy_device_list() {
    let dir = tempdir().unwrap();
    let (links, incoming) = DesktopLinks::start(
        dir.path(),
        Identity::disposable().unwrap(),
        machine(),
        "Studio".into(),
    )
    .await
    .unwrap();
    drop(incoming);
    let mut status = links.node.status();
    timeout(Duration::from_secs(4), async {
        while status.changed().await.is_ok() {}
    })
    .await
    .unwrap();
    assert!(matches!(
        links.perform(Action::Status).await,
        Err(Error::Offline)
    ));
    links.node.shutdown().await.unwrap();
}
