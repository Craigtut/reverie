use super::*;

async fn interruption(tag: u8, fail_before: bool) {
    let mut a = Node::new(Role::Both, "joiner").await;
    let mut b = Node::new(Role::Both, "host").await;
    let sending = if tag.is_multiple_of(2) {
        &mut b
    } else {
        &mut a
    };
    if fail_before {
        let revision = match tag {
            8 | 9 => 1,
            10 | 11 => 2,
            12 => 3,
            _ => unreachable!(),
        };
        *sending.memory.fail.lock().unwrap() = Some((revision, Outcome::Failed, false));
    } else {
        sending.engine.drop_message = Some(tag);
    }
    let (x, y) = ceremony(&a, &mut b).await;
    let step = tag - u8::from(fail_before);
    let join_active = step >= 11;
    let host_active = step >= 12;
    assert_eq!(
        x.is_ok(),
        join_active,
        "joiner at {tag} before={fail_before}"
    );
    assert_eq!(y.is_ok(), host_active, "host at {tag} before={fail_before}");
    for (node, other, active, confirmed) in
        [(&a, &b, join_active, false), (&b, &a, host_active, true)]
    {
        let list = node.memory.load().unwrap();
        assert_eq!(list.entries.len(), usize::from(active));
        if active {
            let status = *node.engine.attempts.status().borrow();
            assert!(status.saved == Some(list.entries[0].pairing));
            assert_eq!(status.peer_confirmed, confirmed);
            assert_eq!(list.entries[0].peer_confirmed, status.peer_confirmed);
        }
        assert_eq!(node.engine.trust.grant(other.engine.local).is_ok(), active);
        // Reopen every durable prefix as if the process died after the
        // write but before the next instruction. Restart authorizes only
        // a durable active row, never an incomplete one.
        let history = node.memory.history.lock().unwrap().clone();
        for saved in history {
            let store = Arc::new(Memory::default());
            let usable = saved.entries.iter().any(|e| e.state == State::Active);
            let expected = saved.entries.first().filter(|_| usable).cloned();
            *store.list.lock().unwrap() = saved;
            let (trust, writer) = Trust::open(node.engine.local, store.clone()).await.unwrap();
            assert_eq!(trust.grant(other.engine.local).is_ok(), usable);
            if let Some(row) = expected {
                let grant = trust.status().borrow().grants[0].clone();
                assert!(grant.attempt == row.attempt && grant.pairing == row.pairing);
                assert_eq!(grant.peer_confirmed, row.peer_confirmed);
            }
            assert!(
                store
                    .load()
                    .unwrap()
                    .entries
                    .iter()
                    .all(|e| e.state == State::Active)
            );
            drop(trust);
            writer.await.unwrap();
        }
    }
    tokio::join!(a.close(), b.close());
}

#[tokio::test]
async fn i4_drop_each_ordered_message_and_restart_after_each_durable_write() {
    for tag in 8..=12 {
        interruption(tag, false).await;
    }
    interruption(0x8c, false).await; // malformed final notification
}

#[tokio::test]
async fn i4_fail_each_store_before_commit() {
    for tag in 8..=12 {
        interruption(tag, true).await;
    }
}

#[tokio::test]
async fn i1_lost_acceptance_and_preface_rejection_deliver_no_link() {
    for failure in 0..4 {
        let (mut a, mut b, _) = paired((Role::Both, Role::Both)).await;
        match failure {
            0 => a.policy.reject.store(true, SeqCst),
            1 => b.policy.reject.store(true, SeqCst),
            2 => a.engine.drop_message = Some(0x11),
            _ => b.engine.drop_message = Some(0x11),
        }
        let (x, y) = admit(&a, &mut b).await;
        assert!(x.is_err() && y.is_err());
        assert_eq!(b.policy.checked.load(SeqCst), 1);
        assert_eq!(a.policy.checked.load(SeqCst), usize::from(failure != 1));
        tokio::join!(a.close(), b.close());
    }
}

#[tokio::test]
async fn i6_failed_or_unknown_removal_fences_access_and_unknown_blocks_writes() {
    for (outcome, after) in [
        (Outcome::Failed, false),
        (Outcome::Unknown, false),
        (Outcome::Unknown, true),
        (Outcome::Committed, true),
    ] {
        let (a, mut b, id) = paired((Role::Both, Role::Both)).await;
        let (link, peer) = admit(&a, &mut b).await;
        let link = link.unwrap();
        let _peer = peer.unwrap();
        *a.memory.fail.lock().unwrap() = Some((4, outcome, after));
        assert_eq!(a.engine.trust.remove(id).await.unwrap(), outcome);
        assert!(a.engine.trust.pins().is_empty());
        assert!(link.reserve(|| panic!("accepted after removal")).is_err());
        let status = a.engine.trust.status().borrow().clone();
        assert_eq!(status.uncertain, outcome == Outcome::Unknown);
        assert_eq!(status.suspended, usize::from(outcome != Outcome::Committed));
        if status.uncertain {
            assert!(matches!(
                a.engine
                    .trust
                    .check_binding(
                        b.engine.local,
                        &Binding {
                            unique: vec![1],
                            data: vec![]
                        }
                    )
                    .await,
                Err(Error::Uncertain)
            ));
        }
        let store = a.memory.clone();
        let local = a.engine.local;
        tokio::join!(a.close(), b.close());
        let (restarted, writer) = Trust::open(local, store).await.unwrap();
        assert_eq!(restarted.pins().is_empty(), after);
        drop(restarted);
        writer.await.unwrap();
    }
}

#[tokio::test]
async fn i4_unknown_before_and_after_each_pairing_write_requires_inspection() {
    for host in [false, true] {
        for revision in 1..=3 {
            for after in [false, true] {
                let a = Node::new(Role::Both, "joiner").await;
                let mut b = Node::new(Role::Both, "host").await;
                let memory = if host { &b.memory } else { &a.memory };
                *memory.fail.lock().unwrap() = Some((revision, Outcome::Unknown, after));
                let (join, accept) = ceremony(&a, &mut b).await;
                let (node, other, local_result) = if host {
                    (&b, &a, accept)
                } else {
                    (&a, &b, join)
                };
                let status = *node.engine.attempts.status().borrow();
                let confirmation = !host && revision == 3;
                assert_eq!(
                    status.phase,
                    Phase::Uncertain,
                    "host={host} revision={revision} after={after}"
                );
                assert!(status.pairing.is_some() && !status.peer_confirmed);
                assert_eq!(local_result.is_ok(), confirmation);
                assert_eq!(status.saved.is_some(), confirmation);
                let trust = node.engine.trust.status().borrow().clone();
                assert!(trust.uncertain);
                assert_eq!(trust.grants.len(), usize::from(confirmation));
                assert_eq!(
                    node.engine.trust.grant(other.engine.local).is_ok(),
                    confirmation
                );
                let local = node.engine.local;
                let peer = other.engine.local;
                let storage = node.memory.clone();
                tokio::join!(a.close(), b.close());
                let (trust, writer) = Trust::open(local, storage.clone()).await.unwrap();
                let active = confirmation || (after && revision == if host { 3 } else { 2 });
                assert_eq!(trust.grant(peer).is_ok(), active);
                if active {
                    let grant = trust.status().borrow().grants[0].clone();
                    assert!(
                        status.pairing == Some(grant.pairing)
                            && status.attempt == Some(grant.attempt)
                    );
                    assert_eq!(grant.peer_confirmed, host || (confirmation && after));
                    assert_eq!(
                        trust.remove(grant.pairing).await.unwrap(),
                        Outcome::Committed
                    );
                }
                assert!(storage.load().unwrap().entries.is_empty());
                drop(trust);
                writer.await.unwrap();
            }
        }
    }
}

#[tokio::test]
async fn i4_failed_confirmation_leaves_known_activation_unconfirmed() {
    let a = Node::new(Role::Both, "joiner").await;
    let mut b = Node::new(Role::Both, "host").await;
    *a.memory.fail.lock().unwrap() = Some((3, Outcome::Failed, false));
    let (x, y) = ceremony(&a, &mut b).await;
    let id = x.unwrap();
    assert!(id == y.unwrap());
    let status = *a.engine.attempts.status().borrow();
    assert!(status.saved == Some(id) && !status.peer_confirmed);
    assert_eq!(status.phase, Phase::Done);
    assert!(!a.engine.trust.status().borrow().grants[0].peer_confirmed);
    assert!(a.engine.trust.grant(b.engine.local).is_ok());
    assert_eq!(a.engine.trust.remove(id).await.unwrap(), Outcome::Committed);
    tokio::join!(a.close(), b.close());
}

mod recovery;

#[tokio::test]
async fn i6_retry_only_a_definitely_failed_removal_without_reopening_access() {
    let (a, mut b, id) = paired((Role::Both, Role::Both)).await;
    let link = admit(&a, &mut b).await.0.unwrap();
    *a.memory.fail.lock().unwrap() = Some((4, Outcome::Failed, false));
    assert_eq!(a.engine.trust.remove(id).await, Ok(Outcome::Failed));
    assert!(link.reserve(|| ()).is_err());
    assert_eq!(a.engine.trust.remove(id).await, Ok(Outcome::Committed));
    assert!(a.engine.trust.pins().is_empty());
    assert!(link.reserve(|| ()).is_err());
    assert!(a.memory.load().unwrap().retired.contains(&id));
    assert_eq!(a.engine.trust.remove(id).await, Err(Error::Retired));
    tokio::join!(a.close(), b.close());
}
