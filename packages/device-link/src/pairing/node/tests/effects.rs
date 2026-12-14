//! Observable effects at the application boundary. Count from the point
//! where both local nodes are ready. Binding itself needs an identity read.
use super::*;
use crate::{
    driver::{
        early::{Credit, Resumer},
        policy::{Direction, Protocols, Purpose},
    },
    pairing::{attempt::now, streams::queued::Queued},
    wire::{self, invite::Invitation as Offer},
};

#[derive(PartialEq, Debug)]
struct Effects {
    loads: usize,
    writes: usize,
    enrollments: usize,
    review_revision: u64,
}

fn effects(device: &Device, node: &PairedNode) -> Effects {
    Effects {
        loads: device.store.loads.load(SeqCst),
        writes: device.store.writes.load(SeqCst),
        enrollments: device.store.enrollments.load(SeqCst),
        review_revision: node.status().snapshot().attempt.revision,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Restart {
    Current,
    DifferentGeneration,
    PreviouslyRemoved,
    RemoveDuringValidation,
}

async fn assert_held_back(left: &mut LinkReceiver, right: &mut LinkReceiver, millis: u64) {
    let delivery = async {
        tokio::select! {
            link = left.recv() => link,
            link = right.recv() => link,
        }
    };
    assert!(
        timeout(Duration::from_millis(millis), delivery)
            .await
            .is_err()
    );
}

async fn exercise(mode: Restart) {
    let camera = Device::new("camera", Role::DialOnly);
    let receiver = Device::new("receiver", Role::AcceptOnly);
    let (a, mut left) = camera.launch(Network::Loopback, Discovery::Off).await;
    let (b, mut right) = receiver.launch(Network::Loopback, Discovery::Off).await;
    approve(&a, &b).await;
    let (x, y) = connected(&mut left, &mut right).await;
    let id = x.context().pairing();
    if mode == Restart::PreviouslyRemoved {
        assert_eq!(b.remove(id).await.unwrap().durable, Outcome::Committed);
    }
    drop((x, y));
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
    if mode == Restart::DifferentGeneration {
        let mut old = camera.store.list.lock().unwrap();
        old.entries[0].pairing = PairingId::from_bytes([0; 16]);
    }
    let (release, pause) = std::sync::mpsc::channel();
    *receiver.store.preface.lock().unwrap() = Some(pause);
    let (a, mut left) = camera.launch(Network::Loopback, Discovery::Off).await;
    let (b, mut right) = receiver.launch(Network::Loopback, Discovery::Off).await;
    // Refresh a route for a known device. No new approval is requested.
    let display = b.host().await.unwrap();
    wait(&b, |s| s.attempt.phase == Phase::Open).await;
    assert_eq!(a.status().snapshot().attempt.phase, Phase::Idle);
    assert_eq!(b.status().snapshot().attempt.phase, Phase::Open);
    let mut to_camera = Queued::before_reconnect(Direction::Accept, Kind::Projection);
    let mut to_receiver = Queued::before_reconnect(Direction::Dial, Kind::Control);
    let before_a = effects(&camera, &a);
    let mut before_b = effects(&receiver, &b);
    for baseline in [&before_a, &before_b] {
        assert!(baseline.loads > 0 && baseline.enrollments > 0 && baseline.writes > 0);
    }
    assert!(matches!(
        display.display(|text| a.join(text)).unwrap().await,
        Ok(Join::RoutesRefreshed(_))
    ));
    let reaches_validator = matches!(mode, Restart::Current | Restart::RemoveDuringValidation);
    if !reaches_validator {
        wait(&a, |s| s.last_error.is_some()).await;
    } else {
        receiver.store.validating.notified().await;
    }
    // A consumer is already waiting for work on both sides. Any delivery
    // before validation ends fails this test, even if the link closes later.
    assert_held_back(&mut left, &mut right, 100).await;
    assert!(a.review().await.is_err() && b.review().await.is_err());
    assert_eq!(effects(&camera, &a), before_a);
    assert_eq!(effects(&receiver, &b), before_b);
    to_camera.assert_inert(false);
    to_receiver.assert_inert(false);
    if mode == Restart::RemoveDuringValidation {
        assert_eq!(b.remove(id).await.unwrap().durable, Outcome::Committed);
        before_b.writes += 1;
    }
    if reaches_validator {
        release.send(()).unwrap();
    }
    if mode == Restart::Current {
        let (caller, listener) = connected(&mut left, &mut right).await;
        assert!(caller.context().pairing() == id);
        assert!(listener.context().pairing() == id);
        to_camera.drain(&caller);
        to_receiver.drain(&listener);
        // Both positive controls use the public API and ordinary transport.
        for (from, to, kind) in [
            (&caller, &listener, Kind::Control),
            (&listener, &caller, Kind::Projection),
        ] {
            let mut sender = from.open(kind).await.unwrap();
            let mut reader = to.accept().await.unwrap();
            assert_eq!(reader.kind(), kind);
            sender.write(b"ready").await.unwrap();
            assert_eq!(reader.read(5).await.unwrap().bytes(), b"ready");
        }
    } else {
        assert_held_back(&mut left, &mut right, 250).await;
    }
    assert!(a.review().await.is_err() && b.review().await.is_err());
    assert_eq!(effects(&camera, &a), before_a);
    assert_eq!(effects(&receiver, &b), before_b);
    to_camera.assert_inert(mode == Restart::Current);
    to_receiver.assert_inert(mode == Restart::Current);
    b.cancel(display.attempt).await.unwrap();
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn i1_i2_i5_reconnect_effects_wait_for_validation_and_the_current_grant() {
    for mode in [
        Restart::Current,
        Restart::DifferentGeneration,
        Restart::PreviouslyRemoved,
        Restart::RemoveDuringValidation,
    ] {
        timeout(Duration::from_secs(14), exercise(mode))
            .await
            .unwrap();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Saved {
    Current,
    DifferentGeneration,
    PreviouslyRemoved,
}

/// The public node is the listener. A ticket-capable peer holding the
/// camera's key resumes on the link protocol and queues early control data.
async fn resume_with_early_control(mode: Saved) {
    let camera = Device::new("camera", Role::DialOnly);
    let receiver = Device::new("receiver", Role::AcceptOnly);
    let (a, mut left) = camera.launch(Network::Loopback, Discovery::Off).await;
    let (b, mut right) = receiver.launch(Network::Loopback, Discovery::Off).await;
    approve(&a, &b).await;
    let (x, y) = connected(&mut left, &mut right).await;
    let id = x.context().pairing();
    drop((x, y, left));
    // The camera goes offline. The receiver keeps its endpoint and tickets.
    a.shutdown().await.unwrap();
    // An open local attempt shows the route and keeps the same endpoint
    // listening after removal. Link bytes must not claim it.
    let display = b.host().await.unwrap();
    wait(&b, |s| s.attempt.phase == Phase::Open).await;
    let protocols =
        Protocols::new("link-test", ReleaseChannel::Development, Role::DialOnly).unwrap();
    let address = display
        .display(|text| {
            let offer = Offer::import(
                text,
                &protocols,
                Network::Loopback,
                camera.key.peer,
                now().unwrap(),
            );
            offer.unwrap().routes[0]
        })
        .unwrap();
    let greeting = |stated: PairingId| wire::concat(&[&[1], stated.as_bytes(), &[0x44; 32]]);

    // One ordinary connection. The node answers with its challenge only.
    let (peer, challenge) = timeout(
        Duration::from_secs(5),
        Resumer::ticket(
            protocols,
            Some((camera.key.peer, camera.key.source.clone())),
            Purpose::Link,
            b.peer(),
            address,
            &greeting(id),
        ),
    )
    .await
    .unwrap();
    assert!(challenge.len() == 49 && challenge[0] == 2 && challenge[1..17] == *id.as_bytes());
    if mode == Saved::PreviouslyRemoved {
        assert_eq!(b.remove(id).await.unwrap().durable, Outcome::Committed);
    }
    let stated = match mode {
        Saved::DifferentGeneration => PairingId::from_bytes([0; 16]),
        Saved::Current | Saved::PreviouslyRemoved => id,
    };
    let before = effects(&receiver, &b);
    let prefaces = receiver.store.prefaces.load(SeqCst);
    assert!(before.loads > 0 && before.enrollments > 0 && before.writes > 0 && prefaces > 0);

    let hello = greeting(stated);
    let preface = wire::profile::preface(camera.name.as_bytes()).unwrap();
    let frames: [&[u8]; 5] = [&hello, &[3; 33], &preface, &[0x11; 33], &[0x12; 33]];
    let seen = timeout(Duration::from_secs(8), peer.resume(&frames))
        .await
        .unwrap_or_else(|_| panic!("{mode:?}: the node kept the resumed connection open"));
    assert!(
        seen.delivered_early(),
        "{mode:?} did not exercise an accepted early stream: {seen:?}"
    );
    assert_ne!(seen.second_stream, Credit::Granted);
    // The node may release its own fresh challenge to a current grant.
    let fresh_challenge = seen.reply.len() == 53
        && seen.reply[..5] == [0, 0, 0, 49, 2]
        && seen.reply[5..21] == *id.as_bytes()
        && seen.reply[21..] != challenge[17..];
    assert!(seen.reply.is_empty() || (mode == Saved::Current && fresh_challenge));

    // The application is already waiting for a link. None arrives.
    assert!(
        timeout(Duration::from_millis(150), right.recv())
            .await
            .is_err()
    );
    assert!(b.review().await.is_err());
    assert_eq!(effects(&receiver, &b), before);
    assert_eq!(receiver.store.prefaces.load(SeqCst), prefaces);
    let attempt = b.status().snapshot().attempt;
    assert!(attempt.phase == Phase::Open && attempt.attempt == Some(display.attempt));

    if mode == Saved::Current {
        // Separately, the camera returns on an ordinary connection.
        let (a, mut left) = camera.launch(Network::Loopback, Discovery::Off).await;
        assert!(matches!(
            display.display(|text| a.join(text)).unwrap().await,
            Ok(Join::RoutesRefreshed(_))
        ));
        let (caller, listener) = connected(&mut left, &mut right).await;
        let mut sender = caller.open(Kind::Control).await.unwrap();
        let mut reader = listener.accept().await.unwrap();
        sender.write(b"ready").await.unwrap();
        assert_eq!(reader.read(5).await.unwrap().bytes(), b"ready");
        assert_eq!(receiver.store.prefaces.load(SeqCst), prefaces + 1);
        drop((sender, reader, caller, listener));
        a.shutdown().await.unwrap();
    }
    b.cancel(display.attempt).await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test]
async fn i2_ticket_client_early_link_control_reaches_no_application_boundary() {
    for mode in [
        Saved::Current,
        Saved::DifferentGeneration,
        Saved::PreviouslyRemoved,
    ] {
        timeout(Duration::from_secs(25), resume_with_early_control(mode))
            .await
            .unwrap_or_else(|_| panic!("{mode:?} stalled"));
    }
}

#[tokio::test]
async fn i1_i5_two_saved_peers_keep_independent_connection_and_version_status() {
    timeout(Duration::from_secs(35), exercise_recovery())
        .await
        .unwrap();
}

async fn exercise_recovery() {
    let hub = Device::new("hub", Role::AcceptOnly);
    let camera = Device::new("camera", Role::DialOnly);
    let other = Device::new("other", Role::DialOnly);
    let (owner, mut incoming) = hub.launch(Network::Loopback, Discovery::Off).await;
    let (first, mut outgoing) = camera.launch(Network::Loopback, Discovery::Off).await;
    let (second, mut alternate) = other.launch(Network::Loopback, Discovery::Off).await;
    approve(&first, &owner).await;
    let (one, remote_one) = connected(&mut outgoing, &mut incoming).await;
    let id = one.context().pairing();
    // Both applications explicitly reject the version. Neither side
    // should lose its warning or assign it to the other grant.
    for device in [&hub, &other] {
        device.store.incompatible.store(true, SeqCst);
    }
    approve(&second, &owner).await;
    wait(&owner, |s| s.incompatible.len() == 1).await;
    let status = owner.status();
    let current = status.snapshot();
    let other_id = current.incompatible[0];
    assert!(id != other_id && current.is_connected(id) && !current.is_connected(other_id));
    wait(&second, |s| s.version_mismatch(other_id)).await;
    assert_eq!(current.connected, 1);
    let revision = current.trust.revision;
    // A successful version check must clear the old warning and leave
    // the other grant alone. Keep both link handles until the assertions.
    for device in [&hub, &other] {
        device.store.incompatible.store(false, SeqCst);
    }
    second.reconnect(owner.peer()).await.unwrap();
    let (two, remote_two) = connected(&mut alternate, &mut incoming).await;
    wait(&owner, |s| s.connected == 2).await;
    let current = status.snapshot();
    assert!(two.context().pairing() == other_id && current.is_connected(other_id));
    assert!(!current.version_mismatch(other_id) && current.is_connected(id));
    wait(&second, |s| {
        s.is_connected(other_id) && !s.version_mismatch(other_id)
    })
    .await;
    assert_eq!(current.trust.revision, revision);
    first.shutdown().await.unwrap();
    wait(&owner, |s| s.connected == 1).await;
    let current = status.snapshot();
    assert!(current.is_connected(other_id) && !current.is_connected(id));
    drop((one, remote_one, two, remote_two));
    second.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn i3_i4_two_joining_devices_yield_one_review_and_one_grant() {
    timeout(Duration::from_secs(22), race_to_join())
        .await
        .unwrap();
}

async fn race_to_join() {
    let receiver = Device::new("receiver", Role::AcceptOnly);
    let first = Device::new("first", Role::DialOnly);
    let second = Device::new("second", Role::DialOnly);
    let (owner, mut incoming) = receiver.launch(Network::Loopback, Discovery::Off).await;
    let (a, mut left) = first.launch(Network::Loopback, Discovery::Off).await;
    let (b, mut right) = second.launch(Network::Loopback, Discovery::Off).await;
    let invitation = owner.host().await.unwrap();
    let (first_join, second_join) = invitation
        .display(|text| (a.join(text), b.join(text)))
        .unwrap();
    let (x, y) = tokio::join!(first_join, second_join);
    for result in [x, y] {
        assert!(matches!(result, Ok(Join::AttemptStarted(id)) if id == invitation.attempt));
    }
    wait(&owner, |s| s.attempt.phase == Phase::Reviewing).await;
    let review = owner.review().await.unwrap();
    let (chosen, outgoing, other, unused) = if review.peer == a.peer() {
        (&a, &mut left, &b, &mut right)
    } else {
        (&b, &mut right, &a, &mut left)
    };
    assert!(review.peer == chosen.peer());
    wait(chosen, |s| s.attempt.phase == Phase::Reviewing).await;
    let confirmation = chosen.review().await.unwrap();
    assert!(confirmation.number == review.number);
    owner.approve(review).await.unwrap();
    chosen.approve(confirmation).await.unwrap();
    let (caller, host) = connected(outgoing, &mut incoming).await;
    assert!(caller.id() == host.id());
    wait(other, |s| s.attempt.phase == Phase::Failed).await;
    assert!(other.review().await.is_err());
    assert_eq!(other.status().snapshot().trust.revision, 0);
    let trust = owner.status().snapshot().trust;
    assert_eq!(trust.grants.len(), 1);
    assert!(trust.grants[0].peer == chosen.peer());
    assert_eq!(receiver.store.enrollments.load(SeqCst), 1);
    assert_held_back(unused, &mut incoming, 100).await;
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
