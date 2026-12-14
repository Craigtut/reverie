//! Stop one ceremony while the writer is parked. Keep the disposable
//! loopback identities, but discard both attempts and writers on reopen.
use super::*;
use std::sync::mpsc as blocking;
use tokio::sync::Notify;

struct Checkpoint {
    memory: Arc<Memory>,
    revision: u64,
    after: bool,
    reached: Notify,
    used: AtomicBool,
    resume: Mutex<blocking::Receiver<()>>,
}

impl TrustStore for Checkpoint {
    fn load(&self) -> std::result::Result<List, StoreError> {
        self.memory.load()
    }

    fn commit(&self, expected: u64, next: &List, permit: crate::CommitPermit<'_>) -> Outcome {
        // Retirement can reuse the revision of a cancelled save.
        if next.revision != self.revision || next.entries.is_empty() || self.used.swap(true, SeqCst)
        {
            return self.memory.commit(expected, next, permit);
        }
        let pause = || {
            self.reached.notify_one();
            self.resume
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
        };
        if !self.after {
            pause();
        }
        let outcome = self.memory.commit(expected, next, permit);
        if self.after {
            pause();
        }
        outcome
    }
}

async fn reopen(mut node: Node, store: Arc<dyn TrustStore>) -> Node {
    drop(node.engine.trust);
    node.writer.await.unwrap();
    node.engine.attempts = Attempts::default();
    (node.engine.trust, node.writer) = Trust::open(node.engine.local, store).await.unwrap();
    node
}

async fn wait_for_save(
    joiner: &Node,
    host: &Node,
    join: impl Future,
    accept: impl Future,
    checkpoint: &Checkpoint,
) {
    let approvals = async {
        let (a, b) = tokio::join!(approve(&joiner.engine), approve(&host.engine));
        assert_eq!(a, b);
        checkpoint.reached.notified().await;
    };
    tokio::select! {
        () = approvals => (),
        _ = join => panic!("joiner finished before checkpoint"),
        _ = accept => panic!("host finished before checkpoint"),
    }
}

async fn stop_at_save(
    joiner: &Node,
    host: &mut Node,
    stop_host: bool,
    checkpoint: &Checkpoint,
    resume: blocking::Sender<()>,
) -> (List, List) {
    joiner.join(&host.offer().await).await;
    let (Candidate::Pair(client), Candidate::Pair(server)) =
        joiner.candidates(host, Purpose::Pair).await
    else {
        panic!()
    };
    let disconnected = if stop_host {
        client.cancellation()
    } else {
        server.cancellation()
    };
    let mut join = Box::pin(joiner.engine.pair(client));
    let mut accept = Box::pin(host.engine.pair(server));
    wait_for_save(joiner, host, &mut join, &mut accept, checkpoint).await;
    let saved = (host.memory.load().unwrap(), joiner.memory.load().unwrap());
    let (stopped, survivor, remaining, memory) = if stop_host {
        (accept, join, &saved.1, &joiner.memory)
    } else {
        (join, accept, &saved.0, &host.memory)
    };
    // Drop the stopped task without running its retirement path. Wait
    // until the surviving side observes the loss before releasing the
    // store, so an unstarted write cannot win the race by scheduling.
    drop(stopped);
    disconnected.cancelled().await;
    resume.send(()).unwrap();
    let result = survivor.await;
    let active = remaining
        .entries
        .first()
        .filter(|row| row.state == State::Active);
    assert!(result.ok() == active.map(|row| row.pairing));
    // The survivor retires an incomplete grant before any restart.
    let settled = memory.load().unwrap();
    assert_eq!(settled.entries.len(), usize::from(active.is_some()));
    assert!(settled.entries.first() == active);
    if let Some(row) = remaining.entries.first() {
        assert_eq!(settled.retired.contains(&row.pairing), active.is_none());
    }
    saved
}

async fn recover(
    node: Node,
    peer: PeerId,
    saved: List,
    state: Option<State>,
    confirmed: bool,
) -> Node {
    assert_eq!(saved.entries.len(), usize::from(state.is_some()));
    assert_eq!(saved.entries.first().map(|r| r.state), state);
    assert!(saved.retired.is_empty());
    if let Some(row) = saved.entries.first() {
        assert!(row.peer == peer && row.local == node.engine.local);
        assert_eq!(row.peer_confirmed, confirmed);
    }
    let memory = node.memory.clone();
    let node = reopen(node, memory.clone()).await;
    assert!(node.engine.attempts.current().is_err());
    let restored = memory.load().unwrap();
    let active = state == Some(State::Active);
    let retired = state.is_some() && !active;
    assert_eq!(restored.revision, saved.revision + u64::from(retired));
    assert_eq!(restored.retired.len(), usize::from(retired));
    if retired {
        assert!(restored.retired.contains(&saved.entries[0].pairing));
    }
    assert_eq!(restored.entries.len(), usize::from(active));
    let trust = &node.engine.trust;
    assert_eq!(trust.pins().len(), usize::from(active));
    assert_eq!(trust.status().borrow().grants.len(), usize::from(active));
    if active {
        assert!(restored.entries == saved.entries);
        assert_eq!(trust.status().borrow().grants[0].peer_confirmed, confirmed);
        let grant = trust.grant(peer).unwrap();
        assert!(grant.record == saved.entries[0]);
        trust.recheck(&grant).unwrap();
    } else {
        assert!(matches!(trust.grant(peer), Err(Error::UnknownPeer)));
    }
    node.configure(Pairing::Closed).await;
    // There is only one possible remote device in this fixture. Without
    // a recovered grant, neither direction should even own a listener.
    assert_eq!(node.driver.binding().is_some(), active);
    assert!(node.incoming.is_empty());
    node
}

async fn check(save: usize, after: bool, stop_host: bool) {
    use State::*;
    // Host and joiner immediately after each ordered write, including
    // the joiner's final confirmation metadata.
    let rows = [
        (None, None),
        (Some(Pending), None),
        (Some(Pending), Some(Pending)),
        (Some(Committed), Some(Pending)),
        (Some(Committed), Some(Active)),
        (Some(Active), Some(Active)),
        (Some(Active), Some(Active)),
    ];
    let step = save + usize::from(after);
    let (host_state, join_state) = rows[step];
    let mut host = Node::new(Role::Both, "host").await;
    let mut joiner = Node::new(Role::Both, "joiner").await;
    let host_writes = save.is_multiple_of(2);
    let (resume, wait) = blocking::channel();
    let checkpoint = Arc::new(Checkpoint {
        memory: if host_writes {
            host.memory.clone()
        } else {
            joiner.memory.clone()
        },
        revision: (save / 2 + 1) as u64,
        after,
        reached: Notify::new(),
        used: AtomicBool::new(false),
        resume: Mutex::new(wait),
    });
    if host_writes {
        host = reopen(host, checkpoint.clone()).await;
    } else {
        joiner = reopen(joiner, checkpoint.clone()).await;
    }
    let (h, j) = timeout(
        Duration::from_secs(8),
        stop_at_save(&joiner, &mut host, stop_host, &checkpoint, resume),
    )
    .await
    .unwrap();
    if let (Some(a), Some(b)) = (h.entries.first(), j.entries.first()) {
        assert!(a.pairing == b.pairing && a.attempt == b.attempt && a.digest == b.digest);
    }
    let (host_id, join_id) = (host.engine.local, joiner.engine.local);
    let mut host = recover(host, join_id, h, host_state, step >= 5).await;
    let joiner = recover(joiner, host_id, j, join_state, step == 6).await;
    if step >= 5 {
        let (a, b) = admit(&joiner, &mut host).await;
        let (a, b) = (a.unwrap(), b.unwrap());
        assert!(a.pairing == b.pairing);
        a.reserve(|| ()).unwrap();
        b.reserve(|| ()).unwrap();
    } else if step == 4 {
        // Only the joiner has a local grant. It remains removable.
        let id = joiner.engine.trust.grant(host_id).unwrap().record.pairing;
        assert_eq!(
            joiner.engine.trust.remove(id).await.unwrap(),
            Outcome::Committed
        );
    }
    tokio::join!(joiner.close(), host.close());
}

#[tokio::test]
async fn i4_stop_either_side_before_and_after_each_save() {
    for save in 0..6 {
        for after in [false, true] {
            for stop_host in [false, true] {
                eprintln!("save={} after={after} stop_host={stop_host}", save + 1);
                check(save, after, stop_host).await;
            }
        }
    }
}

#[tokio::test]
async fn i4_retirement_retries_a_definite_failure_and_stops_on_unknown() {
    for outcome in [Outcome::Failed, Outcome::Unknown] {
        for tag in 8..=10 {
            let mut joiner = Node::new(Role::Both, "joiner").await;
            let mut host = Node::new(Role::Both, "host").await;
            let owner = if tag == 9 { &mut joiner } else { &mut host };
            owner.engine.drop_message = Some(tag);
            let cleanup_revision = if tag == 10 { 3 } else { 2 };
            *owner.memory.fail.lock().unwrap() = Some((cleanup_revision, outcome, false));
            let (a, b) = ceremony(&joiner, &mut host).await;
            assert!(a.is_err() && b.is_err());
            let (owner, peer) = if tag == 9 {
                (&mut joiner, host.engine.local)
            } else {
                (&mut host, joiner.engine.local)
            };
            owner.engine.drop_message = None;
            assert!(owner.memory.fail.lock().unwrap().is_none());
            let prior = {
                let history = owner.memory.history.lock().unwrap();
                history[cleanup_revision as usize - 2].entries[0].clone()
            };
            let old = prior.pairing;
            assert_eq!(
                prior.state,
                if tag == 10 {
                    State::Committed
                } else {
                    State::Pending
                }
            );
            assert!(owner.engine.trust.grant(peer).is_err());
            let list = owner.memory.load().unwrap();
            if outcome == Outcome::Unknown {
                assert!(owner.engine.trust.status().borrow().uncertain);
                assert!(matches!(
                    owner.engine.trust.check_binding(peer, &prior.binding).await,
                    Err(Error::Uncertain)
                ));
                assert!(list.entries == [prior]);
                assert_eq!(owner.memory.load().unwrap().revision, cleanup_revision - 1);
                let memory = owner.memory.clone();
                if tag == 9 {
                    joiner = reopen(joiner, memory).await;
                } else {
                    host = reopen(host, memory).await;
                }
            }
            let owner = if tag == 9 { &joiner } else { &host };
            let cleaned = owner.memory.load().unwrap();
            assert!(cleaned.entries.is_empty());
            assert!(cleaned.retired.contains(&old));
            assert_eq!(cleaned.revision, cleanup_revision);
            let (a, b) = ceremony(&joiner, &mut host).await;
            let id = a.unwrap();
            assert!(id != old && id == b.unwrap());
            tokio::join!(joiner.close(), host.close());
        }
    }
}

async fn cancel_wait(tag: u8, validate_first: bool) {
    let (waiting, third, active) = paired((Role::Both, Role::Both)).await;
    let other = Node::new(Role::Both, "other").await;
    let (resume, wait) = blocking::channel();
    let checkpoint = Arc::new(Checkpoint {
        memory: other.memory.clone(),
        revision: if tag == 8 { 1 } else { 2 },
        after: false,
        reached: Notify::new(),
        used: AtomicBool::new(false),
        resume: Mutex::new(wait),
    });
    let other = reopen(other, checkpoint.clone()).await;
    let (joiner, mut host) = if tag == 9 {
        (waiting, other)
    } else {
        (other, waiting)
    };
    joiner.join(&host.offer().await).await;
    let (Candidate::Pair(client), Candidate::Pair(server)) =
        joiner.candidates(&mut host, Purpose::Pair).await
    else {
        panic!()
    };
    let disconnected = if tag == 9 {
        server.cancellation()
    } else {
        client.cancellation()
    };
    let mut join = Box::pin(joiner.engine.pair(client));
    let mut accept = Box::pin(host.engine.pair(server));
    wait_for_save(&joiner, &host, &mut join, &mut accept, &checkpoint).await;
    let (waiting, waiter, parked, peer) = if tag == 9 {
        (&joiner, join, accept, host.engine.local)
    } else {
        (&host, accept, join, joiner.engine.local)
    };
    let before = waiting.memory.load().unwrap();
    let row = before.entries.iter().find(|r| r.peer == peer).unwrap();
    assert_eq!(
        row.state,
        if tag == 10 {
            State::Committed
        } else {
            State::Pending
        }
    );
    let attempts = &waiting.engine.attempts;
    let progress = *attempts.status().borrow();
    assert_eq!(progress.phase, Phase::Saving);
    attempts.cancel(progress.attempt.unwrap()).unwrap();
    if validate_first {
        // Neither ceremony is polled here. Validation of the next
        // enrollment must retire the cancelled row on its own.
        let profile = if tag == 9 {
            &host.engine.profile
        } else {
            &joiner.engine.profile
        };
        let binding = waiting.engine.validate(peer, profile).await.unwrap();
        assert!(binding == row.binding);
        let cleaned = waiting.memory.load().unwrap();
        assert!(cleaned.retired.contains(&row.pairing));
        assert_eq!(cleaned.entries.len(), 1);
    }
    let finished = timeout(Duration::from_secs(2), waiter).await;
    let saved = waiting.memory.load().unwrap();
    // The paused peer can only resume once its connection is gone.
    // Otherwise it can still activate during the race with disconnect.
    disconnected.cancelled().await;
    resume.send(()).unwrap();
    assert!(finished.expect("cancel waited for the peer").is_err());
    assert!(saved.retired.contains(&row.pairing));
    assert_eq!(saved.revision, before.revision + 1);
    assert_eq!(saved.entries.len(), 1);
    let grant = waiting.engine.trust.grant(third.engine.local).unwrap();
    assert!(grant.record.pairing == active);
    assert!(parked.await.is_err());
    let (a, b) = ceremony(&joiner, &mut host).await;
    let id = a.unwrap();
    assert!(id != row.pairing && id == b.unwrap());
    tokio::join!(joiner.close(), host.close(), third.close());
}

#[tokio::test]
async fn i3_i4_cancel_each_incomplete_wait_while_another_grant_is_live() {
    for tag in 8..=10 {
        timeout(Duration::from_secs(8), cancel_wait(tag, false))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn i3_i4_revalidation_retires_cancelled_rows_before_the_old_waiter_runs() {
    for tag in 8..=10 {
        timeout(Duration::from_secs(8), cancel_wait(tag, true))
            .await
            .unwrap();
    }
}
