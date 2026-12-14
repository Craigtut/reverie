//! I2 on the link protocol, observed on real loopback transport. The test
//! peers hold a saved device's own key. Only they enable resumption or open
//! a stream before admission. Both listeners run the normal settings.
use super::*;
use crate::driver::{
    early::{Credit, Resumer},
    policy::Direction,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grant {
    Current,
    /// The same key holds a newer pairing ID. The ticket and the stated ID
    /// both date from the retired one.
    Regranted,
    RemovedBeforeResume,
    RemovedAfterEarlyData,
}

#[derive(Clone, Debug, PartialEq)]
struct Effects {
    identity_reads: usize,
    enrollments: usize,
    prefaces: usize,
    writes: usize,
    phase: Phase,
    attempt_revision: u64,
    review: bool,
}

fn effects(node: &Node) -> Effects {
    let attempt = *node.engine.attempts.status().borrow();
    Effects {
        identity_reads: node.identity_reads.load(SeqCst),
        enrollments: node.policy.enrollment.load(SeqCst),
        prefaces: node.policy.checked.load(SeqCst),
        writes: node.memory.history.lock().unwrap().len(),
        phase: attempt.phase,
        attempt_revision: attempt.revision,
        review: node.engine.attempts.review().is_ok(),
    }
}

/// The list a second ceremony for the same key leaves behind: the old
/// pairing ID retired and a fresh one active. No dialer takes part, so
/// the listening endpoint and the tickets it issued stay as they were.
async fn regrant(node: &mut Node, old: PairingId) {
    let mut row = node.memory.load().unwrap().entries.remove(0);
    assert_eq!(
        node.engine.trust.remove(old).await.unwrap(),
        Outcome::Committed
    );
    let mut list = node.memory.load().unwrap();
    assert!(list.entries.is_empty() && list.retired.contains(&old));
    row.pairing = PairingId(*wire::random().unwrap());
    list.entries.push(row);
    let storage = Arc::new(Memory::default());
    *storage.list.lock().unwrap() = list;
    let (trust, writer) = Trust::open(node.engine.local, storage.clone())
        .await
        .unwrap();
    node.engine.trust = trust;
    std::mem::replace(&mut node.writer, writer).await.unwrap();
    node.memory = storage;
}

async fn resume_with_early_control(mode: Grant) {
    let (mut camera, mut receiver, id) = paired((Role::DialOnly, Role::AcceptOnly)).await;
    // The camera goes offline. Its own key now drives a ticket-capable peer.
    camera.driver.shutdown().await.unwrap();
    let address = receiver.address().await;
    let hello = wire::concat(&[&[1], &id.0, &[0x44; 32]]);

    // An ordinary connection under the current grant. The listener answers
    // the greeting with its challenge and issues a ticket. Nothing else.
    let (peer, first) = timeout(Duration::from_secs(5), async {
        tokio::join!(
            Resumer::ticket(
                camera.engine.protocols.clone(),
                Some((camera.engine.local, camera.source.clone())),
                Purpose::Link,
                receiver.engine.local,
                address,
                &hello,
            ),
            async {
                let Candidate::Link(first) = receiver.incoming.recv().await.unwrap() else {
                    panic!()
                };
                receiver.engine.admit(first).await.err()
            }
        )
    })
    .await
    .unwrap();
    let (peer, challenge) = peer;
    assert!(challenge.len() == 49 && challenge[0] == 2 && challenge[1..17] == id.0);
    assert_eq!(first, Some(Error::Offline));

    match mode {
        Grant::Regranted => regrant(&mut receiver, id).await,
        Grant::RemovedBeforeResume => assert_eq!(
            receiver.engine.trust.remove(id).await.unwrap(),
            Outcome::Committed
        ),
        Grant::Current | Grant::RemovedAfterEarlyData => {}
    }
    // An open local attempt keeps the same endpoint listening once the last
    // grant has gone. It also gives link bytes something they must not claim.
    let _display = receiver.offer().await;
    let before = effects(&receiver);
    assert_eq!((before.phase, before.review), (Phase::Open, false));
    assert_eq!((before.identity_reads, before.prefaces), (1, 0));

    // A complete admission conversation, queued before the listener can
    // have issued a challenge. The greeting names the ID the ticket dates
    // from. The preface is the one this key's binding would accept.
    let preface = wire::profile::preface(&camera.engine.preface).unwrap();
    let frames: [&[u8]; 5] = [&hello, &[3; 33], &preface, &[0x11; 33], &[0x12; 33]];
    let (seen, refused) = timeout(Duration::from_secs(8), async {
        tokio::join!(peer.resume(&frames), async {
            if mode == Grant::RemovedBeforeResume {
                return None;
            }
            let Candidate::Link(early) = receiver.incoming.recv().await.unwrap() else {
                panic!()
            };
            // Let the test peer check its stream credit before rejecting it.
            sleep(Duration::from_millis(100)).await;
            if mode == Grant::RemovedAfterEarlyData {
                assert_eq!(
                    receiver.engine.trust.remove(id).await.unwrap(),
                    Outcome::Committed
                );
            }
            Some(receiver.engine.admit(early).await.err())
        })
    })
    .await
    .unwrap_or_else(|_| panic!("{mode:?}: the listener kept the resumed connection open"));

    let mut after = before.clone();
    match mode {
        Grant::Current => {
            assert_eq!(refused, Some(Some(Error::Authentication)));
            // The listener may release its own fresh challenge. Nothing else.
            assert!(
                seen.reply.is_empty()
                    || (seen.reply.len() == 53
                        && seen.reply[..5] == [0, 0, 0, 49, 2]
                        && seen.reply[5..21] == id.0
                        && seen.reply[21..] != challenge[17..])
            );
        }
        Grant::Regranted => {
            assert_eq!(refused, Some(Some(Error::Authentication)));
            assert!(seen.reply.is_empty());
        }
        Grant::RemovedAfterEarlyData => {
            assert_eq!(refused, Some(Some(Error::UnknownPeer)));
            assert!(seen.reply.is_empty());
            after.writes += 1;
        }
        Grant::RemovedBeforeResume => {
            // The driver refuses the key. Nothing reaches pairing.
            assert!(receiver.incoming.try_recv().is_err());
            assert!(seen.reply.is_empty());
        }
    }
    // The frames reached the listener in early packets. A retransmission
    // after the handshake would make this an ordinary pipelined stream.
    assert!(
        seen.delivered_early(),
        "{mode:?} did not exercise an accepted early stream: {seen:?}"
    );
    assert_ne!(seen.second_stream, Credit::Granted);
    if mode != Grant::RemovedBeforeResume {
        // The listener held the connection open for the whole observation.
        assert_eq!(seen.second_stream, Credit::Withheld);
    }
    assert_eq!(effects(&receiver), after);

    if mode == Grant::Current {
        // Separately, the same key on an ordinary connection is admitted.
        // The counter that stayed still above moves exactly once.
        camera.restart().await;
        let (caller, listener) = admit(&camera, &mut receiver).await;
        let (caller, listener) = (caller.unwrap(), listener.unwrap());
        let mut tx = caller.open(Kind::Control).await.unwrap();
        let mut rx = listener.accept().await.unwrap();
        tx.write(b"ready").await.unwrap();
        assert_eq!(rx.read(5).await.unwrap().bytes(), b"ready");
        after.prefaces += 1;
        assert_eq!(effects(&receiver), after);
    }
    tokio::join!(camera.close(), receiver.close());
}

#[tokio::test]
async fn i2_ticket_client_early_link_control_has_zero_effects_for_every_grant_state() {
    for mode in [
        Grant::Current,
        Grant::Regranted,
        Grant::RemovedBeforeResume,
        Grant::RemovedAfterEarlyData,
    ] {
        timeout(Duration::from_secs(20), resume_with_early_control(mode))
            .await
            .unwrap_or_else(|_| panic!("{mode:?} stalled"));
    }
}

#[tokio::test]
async fn i2_i10_stream_queued_before_the_preface_is_refused_when_read_after_acceptance() {
    let (camera, mut receiver, _) = paired((Role::DialOnly, Role::AcceptOnly)).await;
    // Record a genuine opener. These exact bytes open a projection stream
    // on the first connection under this grant.
    let (caller, listener) = admit(&camera, &mut receiver).await;
    let (caller, listener) = (caller.unwrap(), listener.unwrap());
    let recorded = wire::opener(
        &listener.send,
        listener.id(),
        Kind::Projection as u8,
        Direction::Accept,
    );
    let mut genuine = listener.live.stream(true, 0).await.unwrap();
    genuine.writer.write(&recorded).await.unwrap();
    assert_eq!(caller.accept().await.unwrap().kind(), Kind::Projection);
    drop((genuine, caller, listener));

    let (Candidate::Link(client), Candidate::Link(server)) =
        camera.candidates(&mut receiver, Purpose::Link).await
    else {
        panic!()
    };
    // The dialer owns the control stream. Its own transport still lets the
    // listener open one stream toward it before any preface. Queue the
    // recorded opener there, complete, before negotiation starts.
    let mut queued = timeout(Duration::from_secs(2), server.early_stream())
        .await
        .expect("no native credit for a listener stream before admission")
        .unwrap();
    queued.writer.write(&recorded).await.unwrap();
    let before = (
        camera.policy.checked.load(SeqCst),
        camera.memory.history.lock().unwrap().len(),
        camera.identity_reads.load(SeqCst),
    );
    let (caller, listener) = timeout(Duration::from_secs(5), async {
        tokio::join!(camera.engine.admit(client), receiver.engine.admit(server))
    })
    .await
    .unwrap();
    let (caller, listener) = (caller.unwrap(), listener.unwrap());
    assert!(caller.id() == listener.id());
    // Read after acceptance. The queued stream is first in line and its
    // bytes arrive whole. The current admission value refuses them.
    assert_eq!(
        timeout(Duration::from_secs(5), caller.accept())
            .await
            .unwrap()
            .err(),
        Some(Error::Authentication)
    );
    // Admission validated one preface. The refused stream added nothing.
    assert_eq!(
        (
            camera.policy.checked.load(SeqCst),
            camera.memory.history.lock().unwrap().len(),
            camera.identity_reads.load(SeqCst),
        ),
        (before.0 + 1, before.1, before.2)
    );
    // Separately, a fresh stream of the same kind opens on this link.
    let mut tx = listener.open(Kind::Projection).await.unwrap();
    let mut rx = timeout(Duration::from_secs(5), caller.accept())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(rx.kind(), Kind::Projection);
    tx.write(b"ready").await.unwrap();
    assert_eq!(rx.read(5).await.unwrap().bytes(), b"ready");
    drop(queued);
    tokio::join!(camera.close(), receiver.close());
}
