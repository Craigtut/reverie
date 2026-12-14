use super::*;
use crate::wire::transcript::Transcript;

fn offer(id: u8) -> Invitation {
    Invitation {
        host: disposable_source().0,
        attempt: AttemptId([id; 16]),
        secret: zeroize::Zeroizing::new([7; 16]),
        expires: now().unwrap() + 120,
        routes: vec![],
    }
}

fn transcript(seed: u8) -> Transcript {
    Transcript::new([seed; 32], zeroize::Zeroizing::new([3; 32]))
}

#[tokio::test(start_paused = true)]
async fn i3_expiry_network_change_cancel_and_restart_are_terminal() {
    let local = Attempts::default();
    assert!(local.current().is_err());
    let first = local.open(offer(1)).unwrap();
    assert!(local.open(offer(2)).is_err());
    tokio::time::advance(Duration::from_secs(121)).await;
    assert_eq!(first.check(), Err(Error::Timeout));
    assert_eq!(local.status().borrow().phase, Phase::Expired);
    let second = local.open(offer(2)).unwrap();
    assert!(local.cancel(first.id).is_err());
    local.network_changed();
    assert!(second.check().is_err());
    let third = local.open(offer(3)).unwrap();
    local.cancel(third.id).unwrap();
    assert!(third.check().is_err());
    assert!(Attempts::default().current().is_err());
}

#[test]
fn i3_claim_serializes_racing_joiners_and_wrong_proof_ends_attempt() {
    let local = Attempts::default();
    let attempt = local.open(offer(1)).unwrap();
    let claims = std::sync::Barrier::new(2);
    let successes = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for n in [1, 2] {
            let claims = &claims;
            let successes = &successes;
            let a = attempt.clone();
            s.spawn(move || {
                let tx = transcript(n);
                let proof = tx.proof(&[7; 16], b"enrollment");
                claims.wait();
                if a.claim(&tx, Some((&proof, b"enrollment")), Default::default())
                    .is_ok()
                {
                    successes.fetch_add(1, SeqCst);
                }
                assert!(
                    a.claim(&tx, Some((&proof, b"enrollment")), Default::default())
                        .is_err()
                );
            });
        }
    });
    assert_eq!(successes.load(SeqCst), 1);
    local.cancel(attempt.id).unwrap();
    let next = local.open(offer(2)).unwrap();
    let tx = transcript(2);
    let wrong = tx.proof(&[8; 16], b"x");
    assert!(
        next.claim(&tx, Some((&wrong, b"x")), Default::default())
            .is_err()
    );
    assert_eq!(local.status().borrow().phase, Phase::Failed);
    assert!(local.current().is_err());
}

#[tokio::test]
async fn i3_i4_cancel_review_and_late_approval_cannot_touch_a_new_attempt() {
    let a = Node::new(Role::Both, "joiner").await;
    let mut b = Node::new(Role::Both, "host").await;
    let text = b.offer().await;
    a.join(&text).await;
    let (Candidate::Pair(client), Candidate::Pair(server)) =
        a.candidates(&mut b, Purpose::Pair).await
    else {
        panic!()
    };
    let cancel = async {
        let attempts = &b.engine.attempts;
        attempts
            .status()
            .wait_for(|s| s.phase == Phase::Reviewing)
            .await
            .unwrap();
        let stale = attempts.review().unwrap();
        attempts.cancel(stale.attempt).unwrap();
        let new = attempts.open(offer(8)).unwrap();
        assert!(attempts.approve(stale).is_err());
        assert!(new.check().is_ok());
    };
    let (first, second, ()) = timeout(Duration::from_secs(5), async {
        tokio::join!(a.engine.pair(client), b.engine.pair(server), cancel)
    })
    .await
    .unwrap();
    assert!(first.is_err() && second.is_err());
    assert_eq!(b.engine.attempts.status().borrow().phase, Phase::Open);
    assert!(a.memory.history.lock().unwrap().is_empty());
    assert!(b.memory.history.lock().unwrap().is_empty());
    tokio::join!(a.close(), b.close());
}

#[tokio::test]
async fn i1_i4_bad_storage_self_and_duplicate_application_identity_are_fenced() {
    struct Bad(StoreError);
    impl TrustStore for Bad {
        fn load(&self) -> std::result::Result<List, StoreError> {
            Err(self.0)
        }
        fn commit(&self, _: u64, _: &List, _: crate::CommitPermit<'_>) -> Outcome {
            panic!("invalid read cannot write")
        }
    }
    let local = disposable_source().0;
    for e in [
        StoreError::Restored,
        StoreError::Corrupt,
        StoreError::Unavailable,
    ] {
        assert!(Trust::open(local, Arc::new(Bad(e))).await.is_err());
    }
    let (a, b, _) = paired((Role::Both, Role::Both)).await;
    let binding = &a.memory.load().unwrap().entries[0].binding;
    assert!(
        a.engine
            .trust
            .check_binding(disposable_source().0, binding)
            .await
            .is_err()
    );
    assert!(
        a.engine
            .trust
            .check_binding(
                a.engine.local,
                &Binding {
                    unique: vec![3],
                    data: vec![]
                }
            )
            .await
            .is_err()
    );
    let mut list = a.memory.load().unwrap();
    let mut duplicate = list.entries[0].clone();
    duplicate.peer = disposable_source().0;
    duplicate.pairing = PairingId([1; 16]);
    list.entries.push(duplicate);
    let storage = Arc::new(Memory::default());
    *storage.list.lock().unwrap() = list;
    assert!(Trust::open(a.engine.local, storage).await.is_err());
    tokio::join!(a.close(), b.close());
}

#[tokio::test]
async fn i5_join_finishing_after_network_change_does_not_restore_invitation_routes() {
    use super::super::routes::Routes;
    let a = Node::new(Role::Both, "joiner").await;
    let mut b = Node::new(Role::Both, "host").await;
    let mut routes = Routes::new(Network::Loopback);
    let peer = b.engine.local;
    b.configure(Pairing::Host).await;
    let pending = routes.invitation(peer, vec![b.address().await]);
    let (saved, remote) = ceremony(&a, &mut b).await;
    let id = saved.unwrap();
    assert!(remote.unwrap() == id);
    routes.change_network();
    assert!(a.engine.attempts.status().borrow().saved == Some(id));
    assert!(
        routes
            .paired(&a.engine.trust, id, pending)
            .unwrap()
            .is_none()
    );
    assert!(routes.candidates(&a.engine.trust, peer).unwrap().is_empty());
    tokio::join!(a.close(), b.close());
}

#[tokio::test]
async fn i5_untrusted_routes_and_late_refresh_never_create_or_revive_grants() {
    use super::super::routes::Routes;
    let (a, b, id) = paired((Role::Both, Role::Both)).await;
    let mut routes = Routes::new(Network::Direct);
    let trust = &a.engine.trust;
    let peer = b.engine.local;
    assert!(routes.target(trust, disposable_source().0).is_err());
    let target = routes.target(trust, peer).unwrap();
    let false_address = "192.168.0.10:3".parse().unwrap();
    let verified = "100.64.0.2:9".parse().unwrap();
    let revision = trust.status().borrow().revision;
    routes
        .add(trust, &target, &[false_address, false_address])
        .unwrap();
    routes.succeeded(trust, &target, verified).unwrap();
    assert_eq!(
        routes.candidates(trust, peer).unwrap(),
        vec![verified, false_address]
    );
    assert!(routes.add(trust, &target, &[false_address; 17]).is_err());
    routes.change_network();
    assert!(routes.add(trust, &target, &[false_address]).is_err());
    assert!(routes.candidates(trust, peer).unwrap().is_empty());
    let next = routes.target(trust, peer).unwrap();
    let late_save = routes.invitation(peer, vec![verified]);
    assert_eq!(trust.status().borrow().revision, revision);
    trust.remove(id).await.unwrap();
    routes.forget(id);
    assert!(routes.paired(trust, id, late_save).unwrap().is_none());
    assert!(routes.add(trust, &next, &[verified]).is_err());
    assert!(routes.candidates(trust, peer).is_err());
    assert!(a.memory.load().unwrap().entries.is_empty());
    tokio::join!(a.close(), b.close());
}

#[test]
fn i7_parse_failures_and_status_never_contain_the_secret_or_display_text() {
    let mut invitation = offer(1);
    invitation.secret.copy_from_slice(b"marker-16-secret");
    invitation.routes.push("192.168.1.2:10".parse().unwrap());
    let ns = Protocols::new("example", Channel::Development, Role::Both).unwrap();
    let text = invitation.display(&ns, Network::Direct).unwrap();
    let failure = Invitation::import(&text, &ns, Network::Direct, invitation.host, now().unwrap())
        .err()
        .unwrap();
    let attempts = Attempts::default();
    let active = attempts.open(invitation).unwrap();
    let diagnostics = format!(
        "{failure:?} {:?} {:?}",
        active.host,
        attempts.status().borrow().phase
    );
    assert!(!diagnostics.contains("marker-16-secret") && !diagnostics.contains(text.as_str()));
    attempts.cancel(active.id).unwrap();
    assert!(!active.has_material());
}

#[tokio::test]
async fn i7_subprocess_fails_without_printing_seed_secret_or_invitation() {
    use std::process::Command;
    let timestamp = std::env::var("DEVICE_LINK_TEST_TIMESTAMP").ok();
    let mut invitation = offer(2);
    let mut basepoint = [0x66; 32];
    basepoint[0] = 0x58;
    invitation.host = PeerId::from_bytes(basepoint).unwrap();
    if let Some(value) = &timestamp {
        invitation.expires = value.parse().unwrap();
    }
    invitation.secret.copy_from_slice(b"marker-16-secret");
    invitation.routes.push("192.168.1.2:10".parse().unwrap());
    let ns = Protocols::new("example", Channel::Development, Role::Both).unwrap();
    let text = invitation.display(&ns, Network::Direct).unwrap();
    if timestamp.is_some() {
        seed_panic_fixture(&text).await;
        return;
    }
    let result = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "pairing::tests::attempts::i7_subprocess_fails_without_printing_seed_secret_or_invitation",
            "--nocapture",
        ])
        .env("DEVICE_LINK_TEST_TIMESTAMP", invitation.expires.to_string())
        .output()
        .unwrap();
    assert!(result.status.success());
    let output = String::from_utf8_lossy(&result.stderr);
    assert!(output.contains("intentional provider failure"));
    for stream in [&result.stdout, &result.stderr] {
        let output = String::from_utf8_lossy(stream);
        for needle in [
            "marker-16-secret",
            "seed-32-",
            "6d61726b65722d31362d736563726574",
            "736565642d33322d",
            text.as_str(),
        ] {
            assert!(!output.contains(needle));
        }
    }
}

async fn seed_panic_fixture(text: &str) {
    struct Panicking;
    impl crate::IdentitySource for Panicking {
        fn load_into(&self, dst: &mut [u8; 32]) -> std::result::Result<(), crate::IdentityError> {
            for part in dst.chunks_exact_mut(8) {
                part.copy_from_slice(b"seed-32-");
            }
            panic!("intentional provider failure");
        }
    }
    let ns = Protocols::new("example", Channel::Development, Role::Both).unwrap();
    let id = disposable_source().0;
    let imported = Invitation::import(text, &ns, Network::Direct, id, now().unwrap()).unwrap();
    let attempts = Attempts::default();
    let a = attempts.open(imported).unwrap();
    let (mut driver, _incoming) = Driver::start(
        &Handle::current(),
        Arc::new(Panicking),
        id,
        ns,
        Network::Loopback,
    );
    let error = driver
        .configure(Registration::new(Pairing::Host, []).unwrap())
        .await
        .unwrap_err();
    assert_eq!(error, Error::Identity(crate::IdentityError::Unavailable));
    a.end(Phase::Failed, None);
    eprintln!("{error:?} {:?}", attempts.status().borrow().phase);
    assert!(!a.has_material());
    driver.shutdown().await.unwrap();
}

#[tokio::test]
async fn i5_i9_multicast_replacement_expiry_and_route_budget() {
    use super::super::routes::Routes;
    let (a, b, _) = paired((Role::Both, Role::Both)).await;
    let local = a.engine.local;
    let peer = b.engine.local;
    let saved = a.memory.clone();
    tokio::join!(a.close(), b.close());
    let (trust, writer) = Trust::open(local, saved).await.unwrap();
    tokio::time::pause();
    let mut routes = Routes::new(Network::Direct);
    let target = routes.target(&trust, peer).unwrap();
    let addresses: Vec<SocketAddr> = (1..=18)
        .map(|port| SocketAddr::from(([192, 168, 0, 2], port)))
        .collect();
    let [verified, manual, discovered] = [addresses[0], addresses[1], addresses[2]];
    routes.succeeded(&trust, &target, verified).unwrap();
    routes.add(&trust, &target, &[manual]).unwrap();
    let [lan, overlay] = ["192.168.0.3:1234", "100.64.0.3:1234"].map(|s| s.parse().unwrap());
    routes
        .report(&trust, &target, vec![manual, overlay])
        .unwrap();
    routes.report(&trust, &target, vec![lan]).unwrap();
    assert_eq!(
        routes.candidates(&trust, peer).unwrap(),
        [verified, lan, manual]
    );
    routes.report(&trust, &target, vec![]).unwrap();
    assert_eq!(routes.candidates(&trust, peer).unwrap(), [verified, manual]);
    for published in [vec![lan, overlay], vec![lan], vec![overlay], vec![]] {
        routes.discovered(&trust, &target, &published).unwrap();
        let remaining = routes.candidates(&trust, peer).unwrap();
        assert_eq!(remaining.first(), Some(&verified));
        assert_eq!(remaining.len(), published.len() + 2);
        assert!(remaining.contains(&manual));
        for address in [lan, overlay] {
            assert_eq!(remaining.contains(&address), published.contains(&address));
        }
    }
    routes
        .discovered(&trust, &target, &[manual, discovered, discovered])
        .unwrap();
    assert_eq!(
        routes.candidates(&trust, peer).unwrap(),
        [verified, discovered, manual]
    );
    routes.discovered(&trust, &target, &[]).unwrap();
    assert_eq!(routes.candidates(&trust, peer).unwrap(), [verified, manual]);
    assert_eq!(
        routes.discovered(&trust, &target, &addresses[1..]),
        Err(crate::Error::Limit)
    );
    routes.discovered(&trust, &target, &addresses[2..]).unwrap();
    tokio::time::advance(Duration::from_secs(599)).await;
    assert_eq!(routes.candidates(&trust, peer).unwrap().len(), 16);
    tokio::time::advance(Duration::from_secs(1)).await;
    assert_eq!(routes.candidates(&trust, peer).unwrap(), [verified]);
    routes.change_network();
    assert!(routes.discovered(&trust, &target, &[discovered]).is_err());
    assert!(routes.candidates(&trust, peer).unwrap().is_empty());
    drop(trust);
    writer.await.unwrap();
}

#[test]
fn i3_reimport_cannot_reuse_a_live_cancellation_handle() {
    let local = Attempts::default();
    let first = local.open(offer(1)).unwrap();
    local.cancel(first.id).unwrap();
    let second = local.open(offer(2)).unwrap();
    local.cancel(second.id).unwrap();
    let mut repeated = offer(1);
    repeated.host = first.host;
    assert!(matches!(local.open(repeated), Err(Error::Retired)));
    let fresh = local.open(offer(3)).unwrap();
    assert!(local.cancel(first.id).is_err() && fresh.check().is_ok());
}

#[tokio::test]
async fn i3_completed_dial_cannot_end_the_replacement_join_to_the_same_host() {
    let a = Node::new(Role::Both, "joiner").await;
    let mut b = Node::new(Role::Both, "host").await;
    a.join(&b.offer().await).await;
    let (Candidate::Pair(client), Candidate::Pair(server)) =
        a.candidates(&mut b, Purpose::Pair).await
    else {
        panic!()
    };
    let old = a.engine.attempts.current().unwrap();
    let delayed = a.engine.pair_for(client, old.clone());
    a.engine.attempts.cancel(old.id).unwrap();
    b.engine.attempts.network_changed();
    a.join(&b.offer().await).await;
    let replacement = a.engine.attempts.current().unwrap();
    assert!(!a.engine.attempts.latest(&old));
    assert!(a.engine.attempts.latest(&replacement));
    drop(server);
    assert!(
        timeout(Duration::from_secs(3), delayed)
            .await
            .unwrap()
            .is_err()
    );
    assert!(replacement.check().is_ok());
    assert_eq!(a.engine.attempts.status().borrow().phase, Phase::Open);
    let (Candidate::Pair(client), Candidate::Pair(server)) =
        a.candidates(&mut b, Purpose::Pair).await
    else {
        panic!()
    };
    let (x, y, d, h) = timeout(Duration::from_secs(6), async {
        tokio::join!(
            a.engine.pair(client),
            b.engine.pair(server),
            approve(&a.engine),
            approve(&b.engine)
        )
    })
    .await
    .unwrap();
    assert_eq!(d, h);
    assert!(x.unwrap() == y.unwrap());
    tokio::join!(a.close(), b.close());
}

#[test]
fn i3_i9_local_attempt_history_never_evicts_a_live_id() {
    let attempts = Attempts::default();
    for n in 0..128 {
        let attempt = attempts.open(offer(n)).unwrap();
        attempts.cancel(attempt.id).unwrap();
    }
    assert!(matches!(attempts.open(offer(128)), Err(Error::Deferred)));
    assert!(matches!(attempts.open(offer(0)), Err(Error::Retired)));
}

#[tokio::test]
async fn i4_persistent_retirement_failure_is_visible_and_recovers_on_new_validation() {
    let a = Node::new(Role::Both, "joiner").await;
    let mut b = Node::new(Role::Both, "host").await;
    b.memory.unavailable_retirements.store(4, SeqCst);
    b.engine.drop_message = Some(10);
    let (join, host) = ceremony(&a, &mut b).await;
    assert!(join.is_err() && matches!(host, Err(Error::Store)));
    assert_eq!(b.memory.unavailable_retirements.load(SeqCst), 2);
    let old = b.memory.load().unwrap().entries[0].clone();
    assert_eq!(old.state, State::Committed);
    assert!(b.engine.trust.grant(a.engine.local).is_err());
    let status = b.engine.trust.status();
    assert!(status.borrow().cleanup_pending && !status.borrow().uncertain);
    assert_eq!(
        b.engine
            .trust
            .check_binding(a.engine.local, &old.binding)
            .await,
        Err(Error::Store)
    );
    assert_eq!(b.memory.unavailable_retirements.load(SeqCst), 0);
    assert!(status.borrow().cleanup_pending);
    b.engine.drop_message = None;
    let (join, host) = ceremony(&a, &mut b).await;
    let new = join.unwrap();
    assert!(new != old.pairing && host.unwrap() == new);
    let list = b.memory.load().unwrap();
    assert!(list.retired.contains(&old.pairing));
    assert_eq!(list.entries.len(), 1);
    assert!(!status.borrow().cleanup_pending);
    tokio::join!(a.close(), b.close());
}

#[tokio::test(start_paused = true)]
async fn i3_wall_deadline_expires_even_if_the_runtime_clock_stops_during_sleep() {
    let local = Attempts::default();
    let mut invitation = offer(17);
    invitation.expires = now().unwrap() + 2;
    let attempt = local.open(invitation).unwrap();
    let frozen = tokio::time::Instant::now();
    // Model a suspended monotonic clock without changing system time or
    // letting the runtime poll any of its scheduled timers.
    std::thread::sleep(Duration::from_millis(2050));
    assert_eq!(frozen, tokio::time::Instant::now());
    assert_eq!(attempt.check(), Err(Error::Timeout));
    assert_eq!(local.status().borrow().phase, Phase::Expired);
    assert!(!attempt.has_material() && local.current().is_err());
    assert!(local.open(offer(18)).is_ok());
}
