use super::{
    attempt::{Attempts, Phase, now},
    trust::{Binding, List, Outcome, Record, State, StoreError, Trust, TrustStore},
};
use crate::{
    AttemptId, Enrollment, PairingId, Role,
    driver::disposable_source,
    wire::{invite::Invitation, transcript::Transcript},
};
use std::sync::{Arc, Barrier, Mutex};
use zeroize::Zeroizing;

struct PausedStore {
    durable: Mutex<List>,
    waiting: Barrier,
    release: Barrier,
}
impl TrustStore for PausedStore {
    fn load(&self) -> Result<List, StoreError> {
        Ok(self.durable.lock().unwrap().clone())
    }
    fn commit(&self, expected: u64, next: &List) -> Outcome {
        if next.entries.iter().any(|r| r.state == State::Active) {
            self.waiting.wait();
            self.release.wait();
        }
        let mut durable = self.durable.lock().unwrap();
        assert_eq!(durable.revision, expected);
        *durable = next.clone();
        Outcome::Committed
    }
}
async fn run(host: bool, interruption: &str) {
    let store = Arc::new(PausedStore {
        durable: Mutex::new(List::default()),
        waiting: Barrier::new(2),
        release: Barrier::new(2),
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
    store.waiting.wait();
    match interruption {
        "cancel" => attempts.cancel(attempt.id).unwrap(),
        "network" => attempts.network_changed(),
        "connection" => disconnected.cancel(),
        _ => unreachable!(),
    }
    assert_eq!(store.load().unwrap().entries[0].state, previous);
    store.release.wait();
    let result = worker.await.unwrap();
    if result.is_ok() {
        attempt.end(Phase::Done, Some(pairing));
    }
    let phase = attempts.status().borrow().phase;
    let published = trust.grant(peer).is_ok();
    let durable = store.load().unwrap().entries[0].state;
    drop(trust);
    writer.await.unwrap();
    let (restarted, writer) = Trust::open(local, store).await.unwrap();
    let restored = restarted.grant(peer).is_ok();
    drop(restarted);
    writer.await.unwrap();
    assert!(
        !published && !restored,
        "host={host} event={interruption} phase={phase:?} write={result:?} state={durable:?} published={published} restored={restored}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_cancel() {
    run(true, "cancel").await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn joiner_cancel() {
    run(false, "cancel").await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_network() {
    run(true, "network").await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn joiner_network() {
    run(false, "network").await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_disconnect() {
    run(true, "connection").await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn joiner_disconnect() {
    run(false, "connection").await;
}
