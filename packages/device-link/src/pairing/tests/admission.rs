use super::super::exchange::Control;
use super::*;
use crate::driver::policy::Direction;

#[tokio::test]
async fn i1_stale_local_id_in_either_role_cannot_validate_or_admit() {
    for stale_client in [true, false] {
        let (mut a, mut b, _) = paired((Role::Both, Role::Both)).await;
        let node = if stale_client { &mut a } else { &mut b };
        let storage = Arc::new(Memory::default());
        let mut list = node.memory.load().unwrap();
        list.entries[0].pairing = PairingId([0; 16]);
        *storage.list.lock().unwrap() = list;
        let (trust, writer) = Trust::open(node.engine.local, storage).await.unwrap();
        node.engine.trust = trust;
        std::mem::replace(&mut node.writer, writer).await.unwrap();
        let (x, y) = admit(&a, &mut b).await;
        assert!(x.is_err() && y.is_err());
        assert_eq!(
            a.policy.checked.load(SeqCst) + b.policy.checked.load(SeqCst),
            0
        );
        tokio::join!(a.close(), b.close());
    }
}

#[tokio::test]
async fn i1_i2_removed_or_unconfirmed_grants_never_process_a_preface() {
    // Only the original host has a committed intermediate state.
    // Exercise its actual saved prefixes on both sides of a reconnect.
    for host_dials in [false, true] {
        for pre in [State::Pending, State::Committed, State::Active] {
            let (mut a, mut b, id) = paired((Role::Both, Role::Both)).await;
            let (Candidate::Link(client), Candidate::Link(server)) = (if host_dials {
                b.candidates(&mut a, Purpose::Link).await
            } else {
                a.candidates(&mut b, Purpose::Link).await
            }) else {
                panic!()
            };
            if pre == State::Active {
                b.engine.trust.remove(id).await.unwrap();
            } else {
                let store = Arc::new(Memory::default());
                *store.list.lock().unwrap() = b
                    .memory
                    .history
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|s| s.entries[0].state == pre)
                    .unwrap()
                    .clone();
                let (trust, writer) = Trust::open(b.engine.local, store).await.unwrap();
                b.engine.trust = trust;
                std::mem::replace(&mut b.writer, writer).await.unwrap();
            }
            let (from, to) = if host_dials { (&b, &a) } else { (&a, &b) };
            let (x, y) = tokio::join!(from.engine.admit(client), to.engine.admit(server));
            assert!(x.is_err() && y.is_err());
            assert_eq!(a.policy.checked.load(SeqCst), 0);
            assert_eq!(b.policy.checked.load(SeqCst), 0);
            tokio::join!(a.close(), b.close());
        }
    }
}

#[tokio::test]
async fn i2_i10_stale_missing_unknown_and_wrong_direction_openers_cannot_deliver() {
    let (a, mut b, _) = paired((Role::DialOnly, Role::AcceptOnly)).await;
    let (client, server) = admit(&a, &mut b).await;
    let (client, server) = (client.unwrap(), server.unwrap());
    let valid = wire::opener(&client.send, client.id(), 1, Direction::Dial);
    let mut cases = vec![vec![1], valid[33..].to_vec()];
    for offset in [0, 1, 33, 49, 50] {
        let mut bad = valid.to_vec();
        bad[offset] ^= 0xff;
        cases.push(bad);
    }
    cases.push(
        wire::opener(
            &client.send,
            client.id(),
            Kind::Agents as u8,
            Direction::Dial,
        )
        .to_vec(),
    );
    for bad in cases {
        let mut stream = client.live.stream(true, 0).await.unwrap();
        stream.writer.write(&bad).await.unwrap();
        assert!(server.accept().await.is_err());
    }
    let mut held = Vec::new();
    for _ in 0..8 {
        let tx = client.open(Kind::Terminal).await.unwrap();
        let rx = server.accept().await.unwrap();
        held.push((tx, rx));
    }
    assert!(matches!(
        client.open(Kind::Terminal).await,
        Err(Error::Limit)
    ));
    let mut extra = client.live.stream(true, 0).await.unwrap();
    extra
        .writer
        .write(&wire::opener(&client.send, client.id(), 3, Direction::Dial))
        .await
        .unwrap();
    assert!(matches!(server.accept().await, Err(Error::Limit)));
    // A viewer can run its reader and writer independently. The credit
    // stays in use until the second half has gone away.
    let (tx, rx) = held.pop().unwrap();
    let (writer, reader) = tx.split();
    drop(writer);
    assert!(matches!(
        client.open(Kind::Terminal).await,
        Err(Error::Limit)
    ));
    drop((reader, rx));
    let _stream = client.open(Kind::Terminal).await.unwrap();
    let _other = server.accept().await.unwrap();
    tokio::join!(a.close(), b.close());
}

#[tokio::test]
async fn i2_proof_on_a_stale_challenge_cannot_claim_or_prompt() {
    let a = Node::new(Role::Both, "join").await;
    let mut b = Node::new(Role::Both, "host").await;
    let text = b.offer().await;
    a.join(&text).await;
    let (Candidate::Pair(mut client), Candidate::Pair(server)) =
        a.candidates(&mut b, Purpose::Pair).await
    else {
        panic!()
    };
    let attempt = b.engine.attempts.current().unwrap();
    let mut send = client.control().await.unwrap();
    send.writer
        .write(&wire::concat(&[&[1], &attempt.id.0, &[1; 32]]))
        .await
        .unwrap();
    send.writer.write(&[3; 33]).await.unwrap();
    send.writer.write(&[5; 40]).await.unwrap();
    assert!(b.engine.pair(server).await.is_err());
    assert_eq!(b.engine.attempts.status().borrow().phase, Phase::Open);
    assert_eq!(b.policy.enrollment.load(SeqCst), 0);
    assert!(b.engine.attempts.review().is_err());
    assert!(b.memory.history.lock().unwrap().is_empty());
    tokio::join!(a.close(), b.close());
}

#[tokio::test]
async fn i1_revoke_after_freshness_before_acceptance_fences_both_peers() {
    let (a, mut b, id) = paired((Role::Both, Role::Both)).await;
    let (Candidate::Link(mut client), Candidate::Link(server)) =
        a.candidates(&mut b, Purpose::Link).await
    else {
        panic!()
    };
    let dial = async {
        let mut ctrl = Control::begin(
            &mut client,
            a.engine.local,
            &a.engine.protocols,
            Purpose::Link,
            id.0,
        )
        .await
        .unwrap();
        assert_eq!(b.engine.trust.remove(id).await.unwrap(), Outcome::Committed);
        // Removal can close the connection before the sender queues its
        // next write. If it queues, no reply may reach the reader either.
        match ctrl
            .send(&wire::profile::preface(&a.engine.preface).unwrap())
            .await
        {
            Ok(()) => ctrl.stream.reader.read(259).await,
            Err(Error::Offline) => Err(Error::Offline),
            Err(other) => panic!("unexpected send failure: {other:?}"),
        }
    };
    let (x, y) = tokio::join!(dial, b.engine.admit(server));
    assert!(x.is_err() && y.is_err());
    assert_eq!(b.policy.checked.load(SeqCst), 0);
    tokio::join!(a.close(), b.close());
}

#[tokio::test]
async fn i2_ticket_client_early_control_and_second_stream_have_zero_effects() {
    let mut host = Node::new(Role::Both, "host").await;
    let _display = host.offer().await;
    let reads = host.identity_reads.load(SeqCst);
    assert_eq!(reads, 1);
    let phase_revision = host.engine.attempts.status().borrow().revision;
    let id = host.engine.attempts.current().unwrap().id;
    let hello = wire::concat(&[&[1], &id.0, &[1; 32]]);
    let frames: &[&[u8]] = &[&hello, &[3; 33], &[5; 40]];
    let replay = crate::driver::early::replay(
        host.engine.protocols.clone(),
        host.engine.local,
        host.address().await,
        frames,
    );
    let serve = async {
        {
            let Candidate::Pair(mut first) = host.incoming.recv().await.unwrap() else {
                panic!()
            };
            let mut ticket = first.control().await.unwrap();
            assert_eq!(ticket.reader.read(1).await.unwrap().bytes(), [7]);
            ticket.writer.write(&[8]).await.unwrap();
            first.cancellation().cancelled().await;
        }
        let Candidate::Pair(early) = host.incoming.recv().await.unwrap() else {
            panic!()
        };
        // Let the test peer check its stream credit before rejecting it.
        sleep(Duration::from_millis(100)).await;
        assert_eq!(
            host.engine.pair(early).await.err(),
            Some(Error::Authentication)
        );
    };
    timeout(Duration::from_secs(6), async {
        tokio::join!(replay, serve);
    })
    .await
    .unwrap();
    assert_eq!(host.identity_reads.load(SeqCst), reads);
    assert_eq!(
        host.engine.attempts.status().borrow().revision,
        phase_revision
    );
    assert!(host.engine.attempts.review().is_err());
    assert_eq!(host.engine.attempts.status().borrow().phase, Phase::Open);
    assert_eq!(
        host.policy.enrollment.load(SeqCst) + host.policy.checked.load(SeqCst),
        0
    );
    assert!(host.memory.history.lock().unwrap().is_empty());
    host.close().await;
}

#[tokio::test]
async fn i1_simultaneous_opposite_dials_select_the_same_winner_and_ignore_late_close() {
    let (mut a, mut b, _) = paired((Role::Both, Role::Both)).await;
    if a.engine.local > b.engine.local {
        std::mem::swap(&mut a, &mut b);
    }
    let (Candidate::Link(d1), Candidate::Link(h1)) = a.candidates(&mut b, Purpose::Link).await
    else {
        panic!()
    };
    let (Candidate::Link(d2), Candidate::Link(h2)) = b.candidates(&mut a, Purpose::Link).await
    else {
        panic!()
    };
    let (left, right, loser1, loser2) = timeout(Duration::from_secs(5), async {
        tokio::join!(
            a.engine.admit(d1),
            b.engine.admit(h1),
            b.engine.admit(d2),
            a.engine.admit(h2)
        )
    })
    .await
    .unwrap();
    let (left, right) = (left.unwrap(), right.unwrap());
    assert!(left.id() == right.id());
    for loser in [loser1, loser2].into_iter().flatten() {
        assert!(loser.reserve(|| ()).is_err());
    }
    let mut send = left.open(Kind::Agents).await.unwrap();
    let mut receive = right.accept().await.unwrap();
    assert!(right.open(Kind::Agents).await.is_err());
    send.write(b"ok").await.unwrap();
    assert_eq!(receive.read(2).await.unwrap().bytes(), b"ok");
    tokio::join!(a.close(), b.close());
}

#[tokio::test]
async fn i1_i6_removal_while_waiting_for_each_final_message_stops_the_reply() {
    for after_acceptance in [false, true] {
        let (a, mut b, id) = paired((Role::Both, Role::Both)).await;
        let c = Node::new(Role::Both, "third").await;
        let (left, right) = ceremony(&c, &mut b).await;
        assert!(left.unwrap() == right.unwrap());
        b.configure(Pairing::Closed).await;
        let (Candidate::Link(mut client), Candidate::Link(server)) =
            a.candidates(&mut b, Purpose::Link).await
        else {
            panic!()
        };
        let dial = async {
            let mut ctrl = Control::begin(
                &mut client,
                a.engine.local,
                &a.engine.protocols,
                Purpose::Link,
                id.0,
            )
            .await
            .unwrap();
            ctrl.send(&wire::profile::preface(&a.engine.preface).unwrap())
                .await
                .unwrap();
            ctrl.expect(&wire::profile::preface(&b.engine.preface).unwrap())
                .await
                .unwrap();
            let digest = ctrl.tx.link_digest(&a.engine.preface, &b.engine.preface);
            let accept = ctrl.tx.accept(Direction::Dial, &digest);
            if after_acceptance {
                ctrl.exchange(&accept, &ctrl.tx.accept(Direction::Accept, &digest))
                    .await
                    .unwrap();
            }
            b.engine.trust.remove(id).await.unwrap();
            b.configure(Pairing::Closed).await;
            assert!(b.driver.binding().is_some());
            assert!(b.engine.trust.grant(c.engine.local).is_ok());
            let value = wire::concat(&[&[0x12], &[1; 32]]);
            // Revocation may close this connection before the final request.
            let _ = ctrl
                .send(if after_acceptance { &value } else { &accept })
                .await;
            assert!(ctrl.stream.reader.read(33).await.is_err());
        };
        let (_, result) = timeout(Duration::from_secs(5), async {
            tokio::join!(dial, b.engine.admit(server))
        })
        .await
        .unwrap();
        assert_eq!(result.err(), Some(Error::Retired));
        tokio::join!(a.close(), b.close(), c.close());
    }
}

#[tokio::test]
async fn i1_preferred_dial_failing_at_last_value_preserves_the_live_link() {
    let (mut a, mut b, _) = paired((Role::Both, Role::Both)).await;
    if a.engine.local > b.engine.local {
        std::mem::swap(&mut a, &mut b);
    }
    let (out, incoming) = admit(&b, &mut a).await;
    let (out, incoming) = (out.unwrap(), incoming.unwrap());
    b.engine.drop_message = Some(0x12);
    let (failed, dropped) = admit(&a, &mut b).await;
    assert!(failed.is_err() && dropped.is_err());
    assert_eq!(a.policy.checked.load(SeqCst), 2);
    assert_eq!(b.policy.checked.load(SeqCst), 2);
    let mut tx = out.open(Kind::Control).await.unwrap();
    let mut rx = incoming.accept().await.unwrap();
    tx.write(b"ok").await.unwrap();
    assert_eq!(rx.read(2).await.unwrap().bytes(), b"ok");
    tokio::join!(a.close(), b.close());
}

#[tokio::test]
async fn i5_candidate_from_before_network_change_cannot_replace_newer_link() {
    let (mut a, mut b, _) = paired((Role::Both, Role::Both)).await;
    if a.engine.local > b.engine.local {
        std::mem::swap(&mut a, &mut b);
    }
    let registry = Registration::new(Pairing::Closed, a.engine.trust.pins()).unwrap();
    let old_network = registry.generation.clone();
    a.driver.configure(registry).await.unwrap();
    let (Candidate::Link(old_dial), Candidate::Link(old_incoming)) =
        a.candidates(&mut b, Purpose::Link).await
    else {
        panic!()
    };
    old_network.retire();
    a.configure(Pairing::Closed).await;
    let (out, incoming) = admit(&b, &mut a).await;
    let (out, incoming) = (out.unwrap(), incoming.unwrap());
    let (stale, remote) = timeout(Duration::from_secs(5), async {
        tokio::join!(a.engine.admit(old_dial), b.engine.admit(old_incoming))
    })
    .await
    .unwrap();
    assert_eq!(stale.err(), Some(Error::Retired));
    assert!(remote.is_err());
    out.reserve(|| ()).unwrap();
    incoming.reserve(|| ()).unwrap();
    tokio::join!(a.close(), b.close());
}
