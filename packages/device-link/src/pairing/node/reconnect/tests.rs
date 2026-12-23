use super::*;
use crate::{
    AttemptId, Binding, CommitPermit, List, Network, Outcome, PairingId, Record, State, StoreError,
    TrustStore,
};
use std::sync::Arc;

#[tokio::test(start_paused = true)]
async fn i5_i9_full_pass_reaches_last_route_before_ttl_and_backs_off_between_passes() {
    let mut plan = Plan::default();
    let mut routes = (1..=16)
        .map(|port| SocketAddr::from(([127, 0, 0, 1], port)))
        .collect::<Vec<_>>();
    let started = Instant::now();
    for expected in 1..=16 {
        assert_eq!(plan.next_route(&routes).unwrap().port(), expected);
        if expected == 16 {
            assert!(started.elapsed() < Duration::from_secs(600));
        }
        // A reannouncement can reorder candidates without adding a new one.
        routes[..expected as usize].reverse();
        tokio::time::advance(Duration::from_secs(10)).await;
        plan.schedule();
        let due = plan.due.unwrap();
        assert!(due >= Instant::now() + Duration::from_secs(1));
        tokio::time::sleep_until(due).await;
    }
    assert!(plan.tried.is_empty());
    assert_eq!(plan.failures, 1);
    for _ in 0..12 {
        let _ = plan.next_route(&routes[..1]);
        plan.schedule();
    }
    let delay = plan.due.unwrap() - Instant::now();
    assert!((Duration::from_secs(60)..Duration::from_millis(60_750)).contains(&delay));
}

struct Saved(Record);

impl TrustStore for Saved {
    fn load(&self) -> std::result::Result<List, StoreError> {
        Ok(List {
            revision: 7,
            entries: vec![self.0.clone()],
            ..List::default()
        })
    }

    fn commit(&self, _: u64, _: &List, _: CommitPermit<'_>) -> Outcome {
        panic!("route updates must not write trust")
    }
}

async fn saved_peer() -> (Trust, tokio::task::JoinHandle<()>, PeerId) {
    let local = PeerId([1; 32]);
    let peer = PeerId([2; 32]);
    let record = Record {
        local,
        peer,
        attempt: AttemptId([1; 16]),
        peer_confirmed: true,
        pairing: PairingId([2; 16]),
        digest: [3; 32],
        role: Role::AcceptOnly,
        binding: Binding {
            unique: vec![1],
            data: vec![],
        },
        state: State::Active,
        deadline: None,
    };
    let (trust, writer) = Trust::open(local, Arc::new(Saved(record))).await.unwrap();
    (trust, writer, peer)
}

#[tokio::test(start_paused = true)]
async fn i5_i9_last_hint_survives_capacity_deferral_and_duplicate_sightings() {
    let (trust, writer, peer) = saved_peer().await;
    let mut routes = Routes::new(Network::Direct);
    let target = routes.target(&trust, peer).unwrap();
    let mut reconnect = Reconnect::default();
    reconnect.synchronize(&trust, PeerId([1; 32]), Role::DialOnly);
    let hints = (1..=16)
        .map(|port| SocketAddr::from(([192, 168, 0, 1], port)))
        .collect::<Vec<_>>();
    routes.add(&trust, &target, &hints).unwrap();
    let started = Instant::now();
    reconnect.prompt(peer, false).unwrap();
    for expected in (1..=16).rev() {
        let mut dial = reconnect.due(Role::DialOnly, &trust, &routes).unwrap();
        assert_eq!(dial.route.port(), expected);
        // Repeated multicast reports for the manual hints must not refresh their TTL.
        for _ in 0..4 {
            routes.discovered(&trust, &target, &hints).unwrap();
            reconnect.prompt(peer, false).unwrap();
            assert!(reconnect.due(Role::DialOnly, &trust, &routes).is_none());
        }
        if expected == 1 {
            dial.deferred = true;
        } else {
            tokio::time::advance(Duration::from_secs(10)).await;
        }
        assert!(reconnect.finished(&dial));
        assert_eq!(reconnect.progress(peer), Some(Progress::Waiting));
        let deadline = reconnect.peers[&peer].due.unwrap();
        assert!(deadline >= Instant::now() + Duration::from_secs(1));
        for _ in 0..4 {
            routes.discovered(&trust, &target, &hints).unwrap();
            reconnect.prompt(peer, false).unwrap();
            assert_eq!(reconnect.peers[&peer].due, Some(deadline));
        }
        tokio::time::sleep_until(deadline).await;
    }
    let retry = reconnect.due(Role::DialOnly, &trust, &routes).unwrap();
    assert_eq!(retry.route, hints[0]);
    assert_eq!(reconnect.peers[&peer].failures, 0);
    assert!(started.elapsed() < Duration::from_secs(180));
    // Simulate a successful dial on the last route, without opening sockets.
    assert!(reconnect.finished(&retry));
    routes
        .succeeded(&trust, &retry.target, retry.route)
        .unwrap();
    tokio::time::sleep_until(started + Duration::from_secs(600)).await;
    // Multicast has an independent lifetime. At this point the manual
    // offers must all be expired, even those seen again on multicast.
    assert_eq!(routes.candidates(&trust, peer).unwrap().len(), 16);
    routes.discovered(&trust, &target, &[]).unwrap();
    assert_eq!(routes.candidates(&trust, peer).unwrap(), [retry.route]);
    assert_eq!(trust.status().borrow().revision, 7);
    assert!(trust.grant(peer).unwrap().record.pairing == target.pairing);
    drop(trust);
    writer.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn i5_i9_busy_source_yields_and_withdrawn_hints_cannot_retry() {
    let (trust, writer, peer) = saved_peer().await;
    let mut routes = Routes::new(Network::Direct);
    let target = routes.target(&trust, peer).unwrap();
    let mut reconnect = Reconnect::default();
    reconnect.synchronize(&trust, PeerId([1; 32]), Role::DialOnly);
    let busy = SocketAddr::from(([192, 168, 0, 1], 1));
    let other = SocketAddr::from(([192, 168, 0, 2], 2));
    routes.discovered(&trust, &target, &[other, busy]).unwrap();
    reconnect.prompt(peer, false).unwrap();
    for expected in [busy, busy, other] {
        let mut dial = reconnect.due(Role::DialOnly, &trust, &routes).unwrap();
        assert_eq!(dial.route, expected);
        dial.deferred = true;
        assert!(reconnect.finished(&dial));
        tokio::time::sleep_until(reconnect.peers[&peer].due.unwrap()).await;
    }
    routes.discovered(&trust, &target, &[busy]).unwrap();
    let mut pending = reconnect.due(Role::DialOnly, &trust, &routes).unwrap();
    assert_eq!(pending.route, busy);
    pending.deferred = true;
    routes.change_network();
    reconnect.invalidate();
    assert!(pending.cancel.is_cancelled());
    assert!(!reconnect.finished(&pending));
    assert!(routes.succeeded(&trust, &pending.target, busy).is_err());
    assert!(routes.candidates(&trust, peer).unwrap().is_empty());
    assert!(reconnect.due(Role::DialOnly, &trust, &routes).is_none());
    assert_eq!(trust.status().borrow().revision, 7);
    drop(trust);
    writer.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn i5_discovery_cannot_replace_a_grant_or_bypass_backoff_after_refusal() {
    let (trust, writer, peer) = saved_peer().await;
    let mut routes = Routes::new(Network::Direct);
    let grant = trust.grant(peer).unwrap();
    let mut reconnect = Reconnect::default();
    reconnect.synchronize(&trust, PeerId([1; 32]), Role::DialOnly);
    let unknown = PeerId([3; 32]);
    assert!(matches!(
        routes.target(&trust, unknown),
        Err(Error::UnknownPeer)
    ));
    assert_eq!(reconnect.prompt(unknown, false), Err(Error::UnknownPeer));
    let target = routes.target(&trust, peer).unwrap();
    let false_hint = SocketAddr::from(([192, 168, 1, 1], 3));
    let mapped = "[::ffff:192.168.1.1]:3".parse().unwrap();
    let sighting = [false_hint, mapped, false_hint];
    routes.discovered(&trust, &target, &sighting).unwrap();
    reconnect.prompt(peer, false).unwrap();
    assert_eq!(reconnect.progress(peer), Some(Progress::Connecting));
    for seconds in [1, 2, 4, 8] {
        let dial = reconnect.due(Role::DialOnly, &trust, &routes).unwrap();
        assert_eq!(dial.target.peer, peer);
        assert_eq!(reconnect.progress(peer), Some(Progress::Connecting));
        assert_eq!(dial.route, false_hint);
        assert_eq!(routes.candidates(&trust, peer).unwrap(), [false_hint]);
        // Finish without delivery to model a refused destination.
        assert!(reconnect.finished(&dial));
        let deadline = reconnect.peers[&peer].due.unwrap();
        assert!(deadline >= Instant::now() + Duration::from_secs(seconds));
        routes.discovered(&trust, &target, &sighting).unwrap();
        reconnect.prompt(peer, false).unwrap();
        assert!(reconnect.due(Role::DialOnly, &trust, &routes).is_none());
        assert_eq!(reconnect.peers[&peer].due, Some(deadline));
        tokio::time::sleep_until(deadline).await;
    }
    routes.discovered(&trust, &target, &[]).unwrap();
    assert!(reconnect.due(Role::DialOnly, &trust, &routes).is_none());
    assert!(reconnect.connected().is_empty());
    assert_eq!(reconnect.progress(peer), None);
    trust.recheck(&grant).unwrap();
    assert_eq!(trust.status().borrow().revision, 7);
    drop(trust);
    writer.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn i5_i9_resume_prompts_once_preserves_backoff_and_cannot_restore_a_route() {
    let (trust, writer, peer) = saved_peer().await;
    let mut routes = Routes::new(Network::Direct);
    let target = routes.target(&trust, peer).unwrap();
    let address = SocketAddr::from(([192, 168, 1, 1], 3));
    routes.add(&trust, &target, &[address]).unwrap();
    let mut plans = Reconnect::default();
    plans.synchronize(&trust, PeerId([1; 32]), Role::DialOnly);
    plans.prompt(peer, false).unwrap();
    let first = plans.due(Role::DialOnly, &trust, &routes).unwrap();
    assert!(plans.finished(&first));
    assert!(plans.due(Role::DialOnly, &trust, &routes).is_none());
    for _ in 0..4 {
        plans.wake();
    }
    let resumed = plans.due(Role::DialOnly, &trust, &routes).unwrap();
    assert_eq!(resumed.route, address);
    assert!(plans.finished(&resumed));
    assert!(plans.peers[&peer].due.unwrap() >= Instant::now() + Duration::from_secs(2));
    tokio::time::sleep_until(plans.peers[&peer].due.unwrap()).await;
    let interrupted = plans.due(Role::DialOnly, &trust, &routes).unwrap();
    for _ in 0..4 {
        plans.wake();
        assert!(plans.due(Role::DialOnly, &trust, &routes).is_none());
    }
    assert!(plans.finished(&interrupted));
    let fresh = plans.due(Role::DialOnly, &trust, &routes).unwrap();
    assert!(plans.finished(&fresh));
    assert!(plans.peers[&peer].due.unwrap() >= Instant::now() + Duration::from_secs(8));
    routes.change_network();
    plans.invalidate();
    plans.wake();
    assert!(plans.due(Role::DialOnly, &trust, &routes).is_none());
    assert_eq!(trust.status().borrow().revision, 7);
    drop(trust);
    writer.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn i5_i9_disk_observation_survives_churn_but_does_not_count_as_new_success() {
    let (trust, writer, peer) = saved_peer().await;
    let mut routes = Routes::new(Network::Direct);
    let target = routes.target(&trust, peer).unwrap();
    let prior = "100.64.1.1:54682".parse().unwrap();
    let hints = (1..=16)
        .map(|p| SocketAddr::from(([192, 168, 1, 4], p)))
        .collect::<Vec<_>>();
    routes
        .restore(
            &trust,
            &target,
            crate::LearnedRoutes {
                successful: Some(prior),
                reported: None,
            },
        )
        .unwrap();
    routes.discovered(&trust, &target, &hints).unwrap();
    let remaining = routes.candidates(&trust, peer).unwrap();
    assert_eq!(remaining.len(), 16);
    assert!(remaining.contains(&prior));
    assert_eq!(routes.successful(&trust, peer).unwrap(), None);
    routes.discovered(&trust, &target, &[]).unwrap();
    routes.add(&trust, &target, &hints[..1]).unwrap();
    tokio::time::advance(Duration::from_secs(599)).await;
    routes.discovered(&trust, &target, &hints[..1]).unwrap();
    tokio::time::advance(Duration::from_secs(1)).await;
    assert_eq!(routes.candidates(&trust, peer).unwrap(), hints[..1]);
    routes.discovered(&trust, &target, &[]).unwrap();
    assert!(routes.candidates(&trust, peer).unwrap().is_empty());
    drop(trust);
    writer.await.unwrap();
}
