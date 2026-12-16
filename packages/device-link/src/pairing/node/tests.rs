use super::*;
use crate::{Binding, Kind, List, Phase, Rejected, Role, StoreError};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::{sync::Mutex, time::Duration};
use tokio::time::timeout;

mod effects;
mod idle;

#[derive(Default)]
struct Memory {
    incompatible: AtomicBool,
    loads: Arc<AtomicUsize>,
    writes: AtomicUsize,
    enrollments: AtomicUsize,
    prefaces: AtomicUsize,
    list: Mutex<List>,
    enrollment: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    preface: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    validating: tokio::sync::Notify,
    activation: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    confirmation: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    preparing: tokio::sync::Notify,
}

impl TrustStore for Memory {
    fn load(&self) -> std::result::Result<List, StoreError> {
        Ok(self.list.lock().unwrap().clone())
    }
    fn commit(&self, revision: u64, next: &List, permit: crate::CommitPermit<'_>) -> Outcome {
        self.writes.fetch_add(1, SeqCst);
        assert_eq!(self.list.lock().unwrap().revision, revision);
        if next.revision == 3
            && let Some(pause) = self.confirmation.lock().unwrap().take()
        {
            self.preparing.notify_one();
            pause.recv_timeout(Duration::from_secs(8)).unwrap();
        }
        permit.write(|| {
            if next.revision == 3
                && let Some(pause) = self.activation.lock().unwrap().take()
            {
                pause.recv_timeout(Duration::from_secs(8)).unwrap();
            }
            *self.list.lock().unwrap() = next.clone();
            Outcome::Committed
        })
    }
}

pub(super) struct Device {
    name: &'static str,
    role: Role,
    key: Identity,
    store: Arc<Memory>,
}

impl Validator for Memory {
    fn enroll(&self, peer: PeerId, profile: &Enrollment) -> std::result::Result<Binding, Rejected> {
        self.enrollments.fetch_add(1, SeqCst);
        self.pause_validator(&self.enrollment);
        Ok(Binding {
            unique: peer.as_bytes().to_vec(),
            data: profile.data.clone(),
        })
    }
    fn preface(
        &self,
        _: PeerId,
        approved: &Binding,
        value: &[u8],
    ) -> std::result::Result<(), Rejected> {
        self.prefaces.fetch_add(1, SeqCst);
        self.pause_validator(&self.preface);
        if approved.data != value {
            return Err(Rejected::Policy);
        }
        if self.incompatible.load(SeqCst) {
            return Err(Rejected::VersionMismatch);
        }
        Ok(())
    }
}

impl Memory {
    fn pause_validator(&self, slot: &Mutex<Option<std::sync::mpsc::Receiver<()>>>) {
        let pause = slot.lock().unwrap().take();
        if let Some(pause) = pause {
            self.validating.notify_one();
            pause.recv_timeout(Duration::from_secs(10)).unwrap();
        }
    }
}

impl Device {
    pub(super) fn new(name: &'static str, role: Role) -> Self {
        Self {
            name,
            role,
            key: Identity::disposable().unwrap(),
            store: Arc::new(Memory::default()),
        }
    }

    pub(super) fn config(&self, network: Network, discovery: Discovery) -> Config {
        Config {
            app: "link-test".into(),
            channel: ReleaseChannel::Development,
            network,
            discovery,
            identity: Identity::from_source(
                self.key.peer,
                Arc::new(crate::pairing::tests::CountedSource {
                    source: self.key.source.clone(),
                    reads: self.store.loads.clone(),
                }),
            ),
            enrollment: Enrollment {
                role: self.role,
                name: self.name.into(),
                data: self.name.as_bytes().to_vec(),
            },
            preface: self.name.as_bytes().to_vec(),
            validators: self.store.clone(),
            store: self.store.clone(),
        }
    }

    async fn launch(&self, network: Network, discovery: Discovery) -> (PairedNode, LinkReceiver) {
        PairedNode::start(&Handle::current(), self.config(network, discovery))
            .await
            .unwrap()
    }
}

async fn wait(node: &PairedNode, condition: impl Fn(Snapshot) -> bool) {
    let mut status = node.status();
    timeout(Duration::from_secs(6), async {
        while !condition(status.snapshot()) {
            status.changed().await.unwrap();
        }
    })
    .await
    .expect("no matching status");
}

async fn approve(dialer: &PairedNode, host: &PairedNode) {
    let invitation = host.host().await.unwrap();
    let attempt = invitation.attempt;
    assert!(
        matches!(invitation.display(|text| dialer.join(text)).unwrap().await,Ok(Join::AttemptStarted(id)) if id==attempt)
    );
    drop(invitation);
    let reviewing = |s: Snapshot| s.attempt.phase == Phase::Reviewing;
    tokio::join!(wait(dialer, reviewing), wait(host, reviewing));
    let a = dialer.review().await.unwrap();
    let b = host.review().await.unwrap();
    assert_eq!(a.number, b.number);
    dialer.approve(a).await.unwrap();
    host.approve(b).await.unwrap();
}

async fn connected(a: &mut LinkReceiver, b: &mut LinkReceiver) -> (Link, Link) {
    let (x, y) = timeout(Duration::from_secs(14), async {
        tokio::join!(a.recv(), b.recv())
    })
    .await
    .expect("no admitted pair");
    let (x, y) = (x.unwrap(), y.unwrap());
    assert!(x.id() == y.id());
    (x, y)
}

#[tokio::test]
async fn i14_shutdown_drains_cancelled_enrollment_and_preface_validators() {
    for during_enrollment in [true, false] {
        let camera = Device::new("camera", Role::DialOnly);
        let receiver = Device::new("receiver", Role::AcceptOnly);
        let (release, pause) = std::sync::mpsc::channel();
        let slot = if during_enrollment {
            &receiver.store.enrollment
        } else {
            &receiver.store.preface
        };
        *slot.lock().unwrap() = Some(pause);
        let (a, _left) = camera.launch(Network::Loopback, Discovery::Off).await;
        let (b, mut right) = receiver.launch(Network::Loopback, Discovery::Off).await;
        let attempt = if during_enrollment {
            let invitation = b.host().await.unwrap();
            invitation
                .display(|text| a.join(text))
                .unwrap()
                .await
                .unwrap();
            Some(invitation.attempt)
        } else {
            approve(&a, &b).await;
            None
        };
        timeout(Duration::from_secs(8), receiver.store.validating.notified())
            .await
            .expect("host did not reach the expected validator");
        if let Some(id) = attempt {
            b.cancel(id).await.unwrap();
            wait(&b, |s| !s.listening && s.attempt.phase == Phase::Cancelled).await;
        } else {
            a.shutdown().await.unwrap();
        }
        // Dropping the first shutdown future must not detach a blocking
        // callback or make the second call report completion prematurely.
        assert!(
            timeout(Duration::from_millis(500), b.shutdown())
                .await
                .is_err()
        );
        let (first, second) = timeout(Duration::from_secs(5), async {
            tokio::join!(biased;
                b.shutdown(),
                async {
                    release.send(()).unwrap();
                    b.shutdown().await
                }
            )
        })
        .await
        .expect("shutdown stalled after validator returned");
        assert_eq!(first, Ok(()));
        assert_eq!(second, first);
        assert!(right.recv().await.is_none());
        let stopped = b.status().snapshot();
        assert!(!stopped.listening && stopped.connected == 0);
        assert_eq!(stopped.trust.active, usize::from(!during_enrollment));
        a.shutdown().await.unwrap();
    }
}

async fn cycle(mode: Discovery) {
    let camera = Device::new("camera", Role::DialOnly);
    let receiver = Device::new("receiver", Role::AcceptOnly);
    let (a, mut left) = camera.launch(Network::Loopback, mode).await;
    let (b, mut right) = receiver.launch(Network::Loopback, mode).await;
    assert!(!a.status().snapshot().listening && !b.status().snapshot().discovering);
    assert!(matches!(a.host().await, Err(Error::Policy)));
    approve(&a, &b).await;
    let (first, second) = connected(&mut left, &mut right).await;
    let context = first.context();
    assert_eq!(context.binding().data, b"receiver");
    assert!(!a.status().snapshot().discovering && !b.status().snapshot().discovering);
    drop((first, second));
    let (current, remote) = connected(&mut left, &mut right).await;
    assert!(
        context.connection() != current.id() && context.pairing() == current.context().pairing()
    );
    assert!(context.try_reserve(|| ()).is_err());
    let mut writer = current.open(Kind::Control).await.unwrap();
    let mut reader = remote.accept().await.unwrap();
    writer.write(b"verified").await.unwrap();
    assert_eq!(reader.read(8).await.unwrap().bytes(), b"verified");
    let id = context.pairing();
    let stale = a.route_target(b.peer(), id).await.unwrap();
    a.network_changed().await.unwrap();
    let address = ["127.0.0.1:1".parse().unwrap()];
    assert_eq!(a.hint(stale, &address).await, Err(Error::Retired));
    assert_eq!(a.reconnect(b.peer()).await, Err(Error::Route));
    let target = a.route_target(b.peer(), id).await.unwrap();
    a.hint(target.clone(), &address).await.unwrap();
    for node in [&a, &b] {
        let result = node.remove(id).await.unwrap();
        assert_eq!(result.durable, Outcome::Committed);
        assert_eq!(result.cleanup, Ok(()));
        wait(node, |s| !s.listening && s.trust.active == 0).await;
    }
    assert!(writer.write(b"revoked").await.is_err());
    assert!(a.hint(target, &address).await.is_err());
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn i1_i6_i13_i14_public_reconnect_and_removal_without_discovery() {
    cycle(Discovery::Off).await;
}

#[cfg(feature = "discovery")]
#[tokio::test]
async fn i5_multicast_blocked_direct_reconnect_still_works() {
    cycle(Discovery::Blocked).await;
}

#[tokio::test]
async fn i3_i14_network_change_and_decline_fence_review_and_idle_binding() {
    let (a, _left) = Device::new("camera", Role::DialOnly)
        .launch(Network::Loopback, Discovery::Off)
        .await;
    let (b, _right) = Device::new("receiver", Role::AcceptOnly)
        .launch(Network::Loopback, Discovery::Off)
        .await;
    let invite = b.host().await.unwrap();
    b.network_changed().await.unwrap();
    wait(&b, |s| !s.listening).await;
    assert!(b.cancel(invite.attempt).await.is_err());
    let invite = b.host().await.unwrap();
    invite.display(|text| a.join(text)).unwrap().await.unwrap();
    wait(&b, |s| s.attempt.phase == Phase::Reviewing).await;
    let review = b.review().await.unwrap();
    b.decline(review.clone()).await.unwrap();
    assert!(b.approve(review).await.is_err());
    wait(&a, |s| !s.listening && s.trust.active == 0).await;
    wait(&b, |s| !s.listening && s.trust.active == 0).await;
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn i5_i14_restart_with_stale_route_refresh_keeps_the_grant() {
    refresh_without_sightings(Network::Loopback, Discovery::Off).await;
}

#[tokio::test]
async fn i5_i14_a_saved_route_reconnects_a_restarted_dialer_without_an_invitation() {
    let camera = Device::new("camera", Role::DialOnly);
    let (a, mut left) = camera.launch(Network::Loopback, Discovery::Off).await;
    let (b, mut right) = Device::new("receiver", Role::AcceptOnly)
        .launch(Network::Loopback, Discovery::Off)
        .await;
    approve(&a, &b).await;
    let (x, _y) = connected(&mut left, &mut right).await;
    let pairing = x.context().pairing();
    let saved = a.last_route(b.peer()).await.unwrap().expect("dialed route");
    drop(x);
    a.shutdown().await.unwrap();

    let (a, mut left) = camera.launch(Network::Loopback, Discovery::Off).await;
    assert_eq!(a.last_route(b.peer()).await, Ok(None));
    assert_eq!(a.reconnect(b.peer()).await, Err(Error::Route));
    let target = a.route_target(b.peer(), pairing).await.unwrap();
    assert!(!a.status().snapshot().is_connecting(pairing));
    a.hint(target, &[saved]).await.unwrap();
    wait(&a, |s| s.is_connecting(pairing)).await;
    let (x, _) = connected(&mut left, &mut right).await;
    assert!(x.context().pairing() == pairing);
    wait(&a, |s| {
        s.is_connected(pairing) && !s.is_connecting(pairing) && !s.retry_scheduled(pairing)
    })
    .await;
    assert_eq!(a.last_route(b.peer()).await, Ok(Some(saved)));
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[cfg(feature = "discovery")]
#[tokio::test]
#[ignore = "browses multicast on private interfaces without a publisher"]
async fn i5_i14_live_browser_with_no_sightings_accepts_direct_refresh() {
    refresh_without_sightings(Network::Direct, Discovery::Local).await;
}

async fn refresh_without_sightings(network: Network, browse: Discovery) {
    let camera = Device::new("camera", Role::DialOnly);
    let receiver = Device::new("receiver", Role::AcceptOnly);
    let (a, mut left) = camera.launch(network, Discovery::Off).await;
    let (b, mut right) = receiver.launch(network, Discovery::Off).await;
    approve(&a, &b).await;
    let (x, y) = connected(&mut left, &mut right).await;
    let first = x.context();
    drop((x, y));
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
    let (a, mut left) = camera.launch(network, browse).await;
    let (b, mut right) = receiver.launch(network, Discovery::Off).await;
    assert_eq!(a.status().snapshot().discovering, browse != Discovery::Off);
    assert!(!b.status().snapshot().discovering);
    let revision = a.status().snapshot().trust.revision;
    assert_eq!(a.reconnect(b.peer()).await, Err(Error::Route));
    let hint = b.host().await.unwrap();
    assert!(
        matches!(hint.display(|text| a.join(text)).unwrap().await,Ok(Join::RoutesRefreshed(peer)) if peer==b.peer())
    );
    b.cancel(hint.attempt).await.unwrap();
    let (x, _) = connected(&mut left, &mut right).await;
    assert!(x.context().pairing() == first.pairing() && x.id() != first.connection());
    assert_eq!(a.status().snapshot().trust.revision, revision);
    drop(left);
    timeout(Duration::from_secs(4), x.context().closed())
        .await
        .unwrap();
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[cfg(feature = "discovery")]
#[tokio::test]
#[ignore = "sends multicast on private interfaces using disposable IDs"]
async fn i5_i12_live_multicast_reconnect_after_restart() {
    let camera = Device::new("camera", Role::DialOnly);
    let receiver = Device::new("receiver", Role::AcceptOnly);
    let (a, mut left) = camera.launch(Network::Direct, Discovery::Off).await;
    let (b, mut right) = receiver.launch(Network::Direct, Discovery::Off).await;
    approve(&a, &b).await;
    let (x, y) = connected(&mut left, &mut right).await;
    let original = x.context();
    drop((x, y));
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
    let (a, mut left) = camera.launch(Network::Direct, Discovery::Local).await;
    let (b, mut right) = receiver.launch(Network::Direct, Discovery::Local).await;
    assert!(a.status().snapshot().discovering && b.status().snapshot().discovering);
    let (x, _y) = connected(&mut left, &mut right).await;
    assert!(x.context().pairing() == original.pairing() && x.id() != original.connection());
    assert_eq!(
        b.remove(original.pairing()).await.unwrap().durable,
        Outcome::Committed
    );
    wait(&b, |s| !s.discovering && !s.listening).await;
    let status = a.status();
    a.shutdown().await.unwrap();
    let stopped = status.snapshot();
    assert!(!stopped.listening && !stopped.discovering && stopped.connected == 0);
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn i4_cancel_and_network_change_while_the_last_notification_is_paused() {
    let camera = Device::new("camera", Role::DialOnly);
    let receiver = Device::new("receiver", Role::AcceptOnly);
    let (release, pause) = std::sync::mpsc::channel();
    *receiver.store.activation.lock().unwrap() = Some(pause);
    let (a, _left) = camera.launch(Network::Loopback, Discovery::Off).await;
    let (b, _right) = receiver.launch(Network::Loopback, Discovery::Off).await;
    // Both approve waiters are dropped as soon as they receive the vote.
    approve(&a, &b).await;
    wait(&a, |s| {
        s.attempt.phase == Phase::Saved && s.trust.active == 1
    })
    .await;
    wait(&b, |s| {
        s.attempt.phase == Phase::Writing && s.trust.revision == 2
    })
    .await;
    let saved = a.status().snapshot().attempt;
    let attempt = saved.attempt.unwrap();
    let id = saved.saved.unwrap();
    let progress = a.cancel(attempt).await.unwrap();
    assert!(progress.snapshot().saved == Some(id));
    assert!(!progress.snapshot().peer_confirmed);
    // Drop a late cancellation waiter. The command queue still services a
    // network change while the writer holds its permit.
    assert!(
        timeout(Duration::from_millis(25), b.cancel(attempt))
            .await
            .is_err()
    );
    a.network_changed().await.unwrap();
    b.network_changed().await.unwrap();
    assert_eq!(b.status().snapshot().attempt.phase, Phase::Writing);
    assert_eq!(receiver.store.load().unwrap().revision, 2);
    release.send(()).unwrap();
    let host = b.cancel(attempt).await.unwrap().snapshot();
    assert!(host.saved == Some(id) && host.peer_confirmed);
    for (node, store, confirmed) in [(&a, &camera.store, false), (&b, &receiver.store, true)] {
        wait(node, |s| {
            s.attempt.phase == Phase::Done && s.trust.active == 1
        })
        .await;
        let snapshot = node.status().snapshot();
        let grant = &snapshot.trust.grants[0];
        let list = store.load().unwrap();
        assert!(grant.pairing == id && grant.attempt == attempt);
        assert!(snapshot.attempt.saved == Some(id) && list.entries[0].pairing == id);
        assert_eq!(snapshot.attempt.peer_confirmed, confirmed);
        assert_eq!(grant.peer_confirmed, confirmed);
        assert_eq!(list.entries[0].peer_confirmed, confirmed);
        assert_eq!(node.remove(id).await.unwrap().durable, Outcome::Committed);
        assert!(store.load().unwrap().entries.is_empty());
    }
    let another = b.host().await.unwrap();
    assert!(another.attempt != attempt && progress.snapshot().saved == Some(id));
    b.cancel(another.attempt).await.unwrap();
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn i4_host_keeps_the_original_connection_alive_for_confirmation_storage() {
    let camera = Device::new("camera", Role::DialOnly);
    let receiver = Device::new("receiver", Role::AcceptOnly);
    let (release, pause) = std::sync::mpsc::channel();
    *camera.store.confirmation.lock().unwrap() = Some(pause);
    let (a, _left) = camera.launch(Network::Loopback, Discovery::Off).await;
    let (b, _right) = receiver.launch(Network::Loopback, Discovery::Off).await;
    approve(&a, &b).await;
    timeout(Duration::from_secs(5), camera.store.preparing.notified())
        .await
        .unwrap();
    assert!(
        timeout(
            Duration::from_millis(100),
            wait(&b, |s| s.attempt.phase == Phase::Done)
        )
        .await
        .is_err()
    );
    assert!(!camera.store.load().unwrap().entries[0].peer_confirmed);
    release.send(()).unwrap();
    for node in [&a, &b] {
        wait(node, |s| {
            s.attempt.phase == Phase::Done && s.trust.active == 1
        })
        .await;
        let status = node.status().snapshot();
        assert!(status.attempt.peer_confirmed && status.trust.grants[0].peer_confirmed);
    }
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
    let (a, _left) = camera.launch(Network::Loopback, Discovery::Off).await;
    let snapshot = a.status().snapshot();
    assert!(snapshot.trust.grants[0].peer_confirmed);
    assert_eq!(snapshot.attempt.phase, Phase::Idle);
    a.shutdown().await.unwrap();
}

#[tokio::test]
async fn i3_i5_i14_native_network_notification_cancels_pairing_without_retaining_the_node() {
    let (node, _incoming) = Device::new("studio", Role::Both)
        .launch(Network::Loopback, Discovery::Off)
        .await;
    let changed = node.network_notifier();
    let invite = node.host().await.unwrap();
    // Synchronous delivery, with no opportunity for the service to run.
    for _ in 0..64 {
        changed();
    }
    wait(&node, |snapshot| {
        snapshot.attempt.phase == Phase::Cancelled && !snapshot.listening
    })
    .await;
    assert!(node.cancel(invite.attempt).await.is_err());
    let fresh = node.host().await.unwrap();
    assert_eq!(node.status().snapshot().attempt.phase, Phase::Open);
    assert!(invite.attempt != fresh.attempt);
    node.shutdown().await.unwrap();
    changed();
}

#[tokio::test]
async fn i3_i7_retained_invitation_can_only_display_while_its_attempt_is_open() {
    let (host, _incoming) = Device::new("receiver", Role::AcceptOnly)
        .launch(Network::Loopback, Discovery::Off)
        .await;
    let (viewer, _outgoing) = Device::new("camera", Role::DialOnly)
        .launch(Network::Loopback, Discovery::Off)
        .await;
    let closed = |invitation: &Invitation| {
        assert!(
            invitation
                .display(|_| panic!("displayed a closed invitation"))
                .is_err()
        );
    };
    let cancelled = host.host().await.unwrap();
    assert!(cancelled.display(|text| !text.is_empty()).unwrap());
    host.cancel(cancelled.attempt).await.unwrap();
    closed(&cancelled);

    let expired = host.host().await.unwrap();
    closed(&cancelled);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(121)).await;
    closed(&expired);
    tokio::time::resume();

    let claimed = host.host().await.unwrap();
    claimed
        .display(|text| viewer.join(text))
        .unwrap()
        .await
        .unwrap();
    wait(&host, |s| s.attempt.phase == Phase::Reviewing).await;
    closed(&claimed);
    host.decline(host.review().await.unwrap()).await.unwrap();
    closed(&claimed);

    let changed = host.host().await.unwrap();
    host.network_changed().await.unwrap();
    closed(&changed);
    let last = host.host().await.unwrap();
    host.shutdown().await.unwrap();
    closed(&last);
    viewer.shutdown().await.unwrap();
}

#[tokio::test]
async fn i1_dial_only_peer_sees_exact_version_mismatch_without_admission() {
    let phone = Device::new("phone", Role::DialOnly);
    let host = Device::new("host", Role::AcceptOnly);
    for device in [&phone, &host] {
        device.store.incompatible.store(true, SeqCst);
    }
    let (a, mut left) = phone.launch(Network::Loopback, Discovery::Off).await;
    let (b, mut right) = host.launch(Network::Loopback, Discovery::Off).await;
    approve(&a, &b).await;
    wait(&b, |s| {
        s.trust.grants.iter().any(|g| s.version_mismatch(g.pairing))
    })
    .await;
    wait(&a, |s| {
        s.trust.grants.iter().any(|g| s.version_mismatch(g.pairing))
    })
    .await;
    for node in [&a, &b] {
        assert_eq!(node.status().snapshot().connected, 0);
    }
    assert!(left.0.try_recv().is_err() && right.0.try_recv().is_err());
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn i3_i9_silent_first_route_does_not_block_the_valid_route() {
    let phone = Device::new("phone", Role::DialOnly);
    let host = Device::new("host", Role::AcceptOnly);
    let (a, _left) = phone.launch(Network::Loopback, Discovery::Off).await;
    let (b, _right) = host.launch(Network::Loopback, Discovery::Off).await;
    let silent = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let invite = b.host().await.unwrap();
    let mut offer = invite
        .display(|s| {
            crate::wire::invite::Invitation::import(
                s,
                &invite.protocols,
                Network::Loopback,
                a.peer(),
                crate::pairing::attempt::now().unwrap(),
            )
        })
        .unwrap()
        .unwrap();
    offer.routes.insert(0, silent.local_addr().unwrap());
    let text = offer.display(&invite.protocols, Network::Loopback).unwrap();
    a.join(&text).await.unwrap();
    let started = tokio::time::Instant::now();
    wait(&a, |s| s.attempt.phase == Phase::Reviewing).await;
    wait(&b, |s| s.attempt.phase == Phase::Reviewing).await;
    assert!(started.elapsed() < Duration::from_secs(4));
    assert_eq!(host.store.enrollments.load(SeqCst), 1);
    assert_eq!(phone.store.enrollments.load(SeqCst), 1);
    assert_eq!(
        a.review().await.unwrap().number,
        b.review().await.unwrap().number
    );
    b.cancel(invite.attempt).await.unwrap();
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn i3_i14_cancel_drains_staggered_dials_before_shutdown() {
    let phone = Device::new("phone", Role::DialOnly);
    let host = Device::new("host", Role::AcceptOnly);
    let (a, _left) = phone.launch(Network::Loopback, Discovery::Off).await;
    let (b, _right) = host.launch(Network::Loopback, Discovery::Off).await;
    let invite = b.host().await.unwrap();
    let mut offer = invite
        .display(|s| {
            crate::wire::invite::Invitation::import(
                s,
                &invite.protocols,
                Network::Loopback,
                a.peer(),
                crate::pairing::attempt::now().unwrap(),
            )
        })
        .unwrap()
        .unwrap();
    let first = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let second = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    offer.routes = vec![first.local_addr().unwrap(), second.local_addr().unwrap()];
    let text = offer.display(&invite.protocols, Network::Loopback).unwrap();
    a.join(&text).await.unwrap();
    // Wait for both sockets to have work without relying on scheduler timing.
    timeout(Duration::from_secs(3), async {
        first.readable().await.unwrap();
        second.readable().await.unwrap();
    })
    .await
    .unwrap();
    let status = timeout(Duration::from_secs(1), a.cancel(invite.attempt))
        .await
        .unwrap()
        .unwrap()
        .snapshot();
    assert_eq!(status.phase, Phase::Cancelled);
    // The desktop gives shutdown eight seconds, including native port release.
    timeout(Duration::from_secs(8), a.shutdown())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(phone.store.enrollments.load(SeqCst), 0);
    assert_eq!(host.store.enrollments.load(SeqCst), 0);
    assert_eq!(phone.store.writes.load(SeqCst), 0);
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn i5_listener_learns_a_dialable_route_only_after_admission() {
    let (a, mut left) = Device::new("first", Role::Viewer)
        .launch(Network::Loopback, Discovery::Off)
        .await;
    let (b, mut right) = Device::new("second", Role::Both)
        .launch(Network::Loopback, Discovery::Off)
        .await;
    approve(&a, &b).await;
    let (x, y) = connected(&mut left, &mut right).await;
    let id = x.context().pairing();
    timeout(Duration::from_secs(2), async {
        while b.reconnect(a.peer()).await == Err(Error::Route) {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("no listener address received from admitted peer");
    assert_eq!(b.last_route(a.peer()).await, Ok(None));
    a.network_changed().await.unwrap();
    y.context().disconnect();
    b.reconnect(a.peer()).await.unwrap();
    let (x, y) = connected(&mut left, &mut right).await;
    assert!(x.context().pairing() == id && y.context().pairing() == id);
    assert!(b.last_route(a.peer()).await.unwrap().is_some());
    assert!(matches!(a.host().await, Err(Error::Policy)));
    assert!(matches!(x.open(Kind::Agents).await, Err(Error::Direction)));
    assert!(matches!(y.open(Kind::Control).await, Err(Error::Direction)));
    assert!(x.open(Kind::Control).await.is_ok());
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn i5_reconnect_tries_a_live_alternate_while_the_first_address_is_silent() {
    let viewer = Device::new("viewer", Role::DialOnly);
    let (a, mut left) = viewer.launch(Network::Loopback, Discovery::Off).await;
    let (b, mut right) = Device::new("host", Role::Both)
        .launch(Network::Loopback, Discovery::Off)
        .await;
    approve(&a, &b).await;
    let (x, _y) = connected(&mut left, &mut right).await;
    let grant = x.context().pairing();
    let good = a.last_route(b.peer()).await.unwrap().unwrap();
    let silent = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    drop(x);
    a.shutdown().await.unwrap();
    let (a, mut left) = viewer.launch(Network::Loopback, Discovery::Off).await;
    let target = a.route_target(b.peer(), grant).await.unwrap();
    a.hint(target, &[good, silent.local_addr().unwrap()])
        .await
        .unwrap();
    timeout(Duration::from_secs(2), silent.readable())
        .await
        .unwrap()
        .unwrap();
    let (next, _) = timeout(Duration::from_secs(4), connected(&mut left, &mut right))
        .await
        .expect("first route blocked a working alternate");
    assert!(next.context().pairing() == grant);
    assert_eq!(a.last_route(b.peer()).await, Ok(Some(good)));
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn i1_i5_simultaneous_restores_deliver_one_stable_link() {
    let (a, mut left) = Device::new("one", Role::Both)
        .launch(Network::Loopback, Discovery::Off)
        .await;
    let (b, mut right) = Device::new("two", Role::Both)
        .launch(Network::Loopback, Discovery::Off)
        .await;
    approve(&a, &b).await;
    let (x, y) = connected(&mut left, &mut right).await;
    let id = x.context().pairing();
    let known = |status: Snapshot| {
        status
            .learned_routes(id)
            .is_some_and(|r| r.reported.as_ref().is_some_and(|routes| !routes.is_empty()))
    };
    tokio::join!(wait(&a, known), wait(&b, known));
    let ha = a.status().snapshot().learned_routes(id).unwrap().clone();
    let hb = b.status().snapshot().learned_routes(id).unwrap().clone();
    a.network_changed().await.unwrap();
    b.network_changed().await.unwrap();
    let ta = a.route_target(b.peer(), id).await.unwrap();
    let tb = b.route_target(a.peer(), id).await.unwrap();
    x.context().disconnect();
    y.context().disconnect();
    let (one, two) = tokio::join!(a.restore_hints(ta, ha), b.restore_hints(tb, hb));
    one.unwrap();
    two.unwrap();
    let (x, y) = connected(&mut left, &mut right).await;
    assert!(x.context().pairing() == id);
    assert_eq!(
        a.last_route(b.peer()).await.unwrap().is_some(),
        a.peer() < b.peer()
    );
    assert_eq!(
        b.last_route(a.peer()).await.unwrap().is_some(),
        b.peer() < a.peer()
    );
    tokio::time::sleep(Duration::from_millis(2200)).await;
    assert!(x.context().try_reserve(|| ()).is_ok() && y.context().try_reserve(|| ()).is_ok());
    assert!(left.0.try_recv().is_err() && right.0.try_recv().is_err());
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}
