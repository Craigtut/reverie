//! Adapted from the independent review fixture. Pause on either side of
//! the irreversible step while the durable list is still incomplete.
use super::super::{
    attempt::{Attempts, Phase, now},
    trust::{Binding, List, Outcome, Record, State, StoreError, Trust, TrustStore},
};
use crate::{
    AttemptId, Enrollment, PairingId, Role,
    driver::disposable_source,
    wire::{invite::Invitation, transcript::Transcript},
};
use std::sync::{Arc, Mutex, mpsc};
use tokio::sync::Notify;
use zeroize::Zeroizing;

struct PausedStore {
    durable: Mutex<List>,
    after: bool,
    result: Outcome,
    waiting: Notify,
    release: Mutex<mpsc::Receiver<()>>,
}
impl TrustStore for PausedStore {
    fn load(&self) -> Result<List, StoreError> {
        Ok(self.durable.lock().unwrap().clone())
    }
    fn commit(&self, expected: u64, next: &List, permit: crate::CommitPermit<'_>) -> Outcome {
        let pause = |after| {
            if self.after == after && next.entries.iter().any(|r| r.state == State::Active) {
                self.waiting.notify_one();
                self.release
                    .lock()
                    .unwrap()
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
            }
        };
        pause(false);
        permit.write(|| {
            pause(true);
            let mut durable = self.durable.lock().unwrap();
            assert_eq!(durable.revision, expected);
            let outcome = if next.entries.iter().any(|r| r.state == State::Active) {
                self.result
            } else {
                Outcome::Committed
            };
            if outcome != Outcome::Failed {
                *durable = next.clone();
            }
            outcome
        })
    }
}
async fn run(host: bool, interruption: &str, after: bool) {
    check(host, interruption, after, Outcome::Committed).await;
}

async fn check(host: bool, interruption: &str, after: bool, outcome: Outcome) {
    let (release, paused) = mpsc::channel();
    let store = Arc::new(PausedStore {
        durable: Mutex::new(List::default()),
        after,
        result: outcome,
        waiting: Notify::new(),
        release: Mutex::new(paused),
    });
    let local = disposable_source().0;
    let peer = disposable_source().0;
    let (trust, writer) = Trust::open(local, store.clone()).await.unwrap();
    let attempts = Attempts::default();
    let attempt = attempts
        .open(Invitation {
            host: if host { local } else { peer },
            attempt: AttemptId([1; 16]),
            secret: Zeroizing::new([2; 16]),
            expires: now().unwrap() + 120,
            routes: vec![],
        })
        .unwrap();
    let disconnected = tokio_util::sync::CancellationToken::new();
    let transcript = Transcript::new([3; 32], Zeroizing::new([4; 32]));
    let profile = Enrollment {
        role: Role::Both,
        name: "Fixture".to_string(),
        data: vec![5],
    };
    let bd = profile.encode().unwrap();
    let proof = transcript.proof(&[2; 16], &bd);
    let guard = if host {
        attempt
            .claim(&transcript, Some((&proof, &bd)), disconnected.clone())
            .unwrap()
    } else {
        let _proof = attempt.join_proof(&transcript, &bd).unwrap();
        attempt
            .claim(&transcript, None, disconnected.clone())
            .unwrap()
    };
    let binding = Binding {
        unique: vec![5],
        data: vec![5],
    };
    let digest = [6; 32];
    let approve = async {
        attempts
            .status()
            .wait_for(|s| s.phase == Phase::Reviewing)
            .await
            .unwrap();
        attempts.approve(attempts.review().unwrap()).unwrap();
    };
    let (ok, ()) = tokio::join!(
        guard.confirm(peer, profile, binding.clone(), digest, 123456),
        approve
    );
    ok.unwrap();
    guard.begin_save().unwrap();
    let pairing = PairingId([7; 16]);
    trust
        .pending(
            Record {
                attempt: attempt.id,
                peer_confirmed: false,
                local,
                peer,
                pairing,
                digest,
                role: Role::Both,
                binding,
                state: State::Pending,
                deadline: Some(guard.expires()),
            },
            &guard,
        )
        .await
        .unwrap();
    let previous = if host {
        trust
            .advance(pairing, State::Pending, State::Committed, &guard)
            .await
            .unwrap();
        State::Committed
    } else {
        State::Pending
    };
    let t = trust.clone();
    let worker =
        tokio::spawn(async move { t.advance(pairing, previous, State::Active, &guard).await });
    store.waiting.notified().await;
    match interruption {
        "cancel" => {
            let progress = attempts.cancel(attempt.id).unwrap();
            assert_eq!(
                progress.snapshot().phase,
                if after {
                    Phase::Writing
                } else {
                    Phase::Cancelled
                }
            );
        }
        "expiry" => {
            tokio::time::advance(std::time::Duration::from_secs(121)).await;
        }
        "network" => attempts.network_changed(),
        "connection" => disconnected.cancel(),
        _ => unreachable!(),
    }
    assert_eq!(store.load().unwrap().entries[0].state, previous);
    release.send(()).unwrap();
    let result = worker.await.unwrap();
    if result.is_ok() {
        attempt.end(Phase::Done, Some(pairing));
    } else {
        attempt.end(Phase::Failed, None);
    }
    let phase = attempts.status().borrow().phase;
    let published = trust.grant(peer).is_ok();
    let durable = store.load().unwrap().entries[0].state;
    drop(trust);
    writer.await.unwrap();
    let (restarted, writer) = Trust::open(local, store).await.unwrap();
    let restored = restarted.grant(peer).is_ok();
    let active = after && outcome == Outcome::Committed;
    let on_disk = after && outcome != Outcome::Failed;
    assert_eq!(
        result.is_ok(),
        active,
        "host={host} event={interruption} phase={phase:?}"
    );
    assert_eq!(published, active);
    assert_eq!(restored, on_disk);
    assert_eq!(durable, if on_disk { State::Active } else { previous });
    if outcome != Outcome::Committed {
        let status = attempts.cancel(attempt.id).unwrap().snapshot();
        assert!(status.saved.is_none() && status.pairing == Some(pairing));
        assert_eq!(
            status.phase,
            if outcome == Outcome::Unknown {
                Phase::Uncertain
            } else {
                Phase::Failed
            }
        );
    } else if after {
        let status = attempts.cancel(attempt.id).unwrap().snapshot();
        assert_eq!(status.phase, Phase::Done);
        assert!(status.saved == Some(pairing));
        assert_eq!(status.peer_confirmed, host);
        let saved = restarted.status().borrow().grants[0].clone();
        assert!(saved.attempt == attempt.id && saved.pairing == pairing);
        assert_eq!(saved.peer_confirmed, host);
        assert_eq!(restarted.remove(pairing).await.unwrap(), Outcome::Committed);
    } else {
        assert!(attempts.status().borrow().saved.is_none());
        assert!(restarted.status().borrow().grants.is_empty());
    }
    drop(restarted);
    writer.await.unwrap();
}

#[tokio::test]
async fn host_cancel() {
    for after in [false, true] {
        run(true, "cancel", after).await;
    }
}

#[tokio::test]
async fn host_network() {
    for after in [false, true] {
        run(true, "network", after).await;
    }
}

#[tokio::test]
async fn host_disconnect() {
    for after in [false, true] {
        run(true, "connection", after).await;
    }
}

#[tokio::test(start_paused = true)]
async fn host_expiry() {
    for after in [false, true] {
        run(true, "expiry", after).await;
    }
}

#[tokio::test]
async fn joiner_cancel() {
    for after in [false, true] {
        run(false, "cancel", after).await;
    }
}

#[tokio::test]
async fn joiner_network() {
    for after in [false, true] {
        run(false, "network", after).await;
    }
}

#[tokio::test]
async fn joiner_disconnect() {
    for after in [false, true] {
        run(false, "connection", after).await;
    }
}

#[tokio::test(start_paused = true)]
async fn joiner_expiry() {
    for after in [false, true] {
        run(false, "expiry", after).await;
    }
}

#[tokio::test]
async fn late_cancel_preserves_the_writer_failure_or_uncertainty() {
    for host in [false, true] {
        for result in [Outcome::Failed, Outcome::Unknown] {
            check(host, "cancel", true, result).await;
        }
    }
}
