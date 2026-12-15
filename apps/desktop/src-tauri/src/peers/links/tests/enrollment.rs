//! Three independent desktops, with intentionally repeated application IDs.
//! The original pairing must remain usable after the second request.
use super::*;

#[tokio::test]
async fn i1_i4_machine_uuid_must_differ_from_local_and_existing_desktops() {
    timeout(Duration::from_secs(32), exercise()).await.unwrap();
}

async fn exercise() {
    let owner_root = tempdir().unwrap();
    let peer_root = tempdir().unwrap();
    let local = machine();
    let remote = machine();
    let (owner, mut owner_links) = DesktopLinks::start(
        owner_root.path(),
        Identity::disposable().unwrap(),
        local,
        "Owner".into(),
    )
    .await
    .unwrap();
    let (original, mut original_links) = DesktopLinks::start(
        peer_root.path(),
        Identity::disposable().unwrap(),
        remote,
        "Original".into(),
    )
    .await
    .unwrap();
    let pairing = authorize(&owner, &original).await;
    let (left, right) = tokio::join!(owner_links.recv(), original_links.recv());
    let (left, right) = (left.unwrap(), right.unwrap());
    let before = owner.node().status().snapshot().trust;
    assert_eq!(before.grants.len(), 1);
    for repeated in [local, remote] {
        let root = tempdir().unwrap();
        let (extra, _extra_links) = DesktopLinks::start(
            root.path(),
            Identity::disposable().unwrap(),
            repeated,
            "New desktop".into(),
        )
        .await
        .unwrap();
        assert!(extra.node().peer() != original.node().peer());
        let Reply::Invitation { text, .. } = owner.perform(Action::Host).await.unwrap() else {
            panic!("expected invitation");
        };
        extra
            .perform(Action::Join { invitation: text })
            .await
            .unwrap();
        wait(&owner, Phase::Failed).await;
        assert!(owner.node().review().await.is_err());
        let current = owner.node().status().snapshot();
        assert_eq!(current.trust.revision, before.revision);
        assert_eq!(current.trust.grants.len(), 1);
        assert!(current.trust.grants[0].pairing == pairing);
        assert!(current.trust.grants[0].peer == original.node().peer());
        assert_eq!(extra.node().status().snapshot().trust.revision, 0);
        left.context().try_reserve(|| ()).unwrap();
        right.context().try_reserve(|| ()).unwrap();
        extra.node().shutdown().await.unwrap();
    }
    owner.node().shutdown().await.unwrap();
    original.node().shutdown().await.unwrap();
}
