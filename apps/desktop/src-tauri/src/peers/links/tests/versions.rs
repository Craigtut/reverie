use super::*;

#[tokio::test]
async fn i1_i7_version_warning_requires_an_exact_grant_and_a_local_version_check() {
    for older_host in [false, true] {
        timeout(Duration::from_secs(20), exercise(older_host))
            .await
            .unwrap();
    }
}

async fn exercise(older_host: bool) {
    let current_dir = tempdir().unwrap();
    let old_dir = tempdir().unwrap();
    let (current, mut current_links) = DesktopLinks::start(
        current_dir.path(),
        Identity::disposable().unwrap(),
        machine(),
        "Current".into(),
    )
    .await
    .unwrap();
    let older = machine();
    let mut preface = older.enrollment("Older".into()).data;
    preface.extend_from_slice(b"0.0.1-archived");
    let (old, mut old_links) = DesktopLinks::start_with_preface(
        old_dir.path(),
        Identity::disposable().unwrap(),
        older,
        "Older".into(),
        preface,
    )
    .await
    .unwrap();
    let id = if older_host {
        authorize(&old, &current).await
    } else {
        authorize(&current, &old).await
    };
    let mut changes = current.node().status();
    while !changes.snapshot().version_mismatch(id) {
        changes.changed().await.unwrap();
    }

    // Only the side which checked the incompatible preface has evidence.
    // A closed connection on the other side is ambiguous.
    assert!(!old.node().status().snapshot().version_mismatch(id));
    let visible = serde_json::to_value(current.perform(Action::Status).await.unwrap()).unwrap();
    let saved = &visible["grants"][0];
    assert_eq!(saved["name"], "Older");
    assert_eq!(saved["versionMismatch"], true);
    assert_eq!(saved["connected"], false);
    assert!(!visible.to_string().contains("archived"));
    assert!(
        timeout(Duration::from_millis(150), async {
            tokio::select! {
                delivery = current_links.recv() => delivery,
                delivery = old_links.recv() => delivery,
            }
        })
        .await
        .is_err()
    );
    let pairing = Uuid::from_bytes(*id.as_bytes());
    assert!(matches!(
        current.perform(Action::Remove { pairing }).await.unwrap(),
        Reply::Removed {
            durable: "committed",
            ..
        }
    ));
    let snapshot = current.node().status().snapshot();
    assert!(snapshot.trust.grants.is_empty() && !snapshot.version_mismatch(id));
    current.node().shutdown().await.unwrap();
    old.node().shutdown().await.unwrap();
}
