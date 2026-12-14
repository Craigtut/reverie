use super::*;
use super::{
    attempt::{Phase, now},
    link::Link,
    streams::Kind,
    trust::{List, Outcome, State, StoreError, TrustStore},
};
use crate::{
    AttemptId, PairingId, Role,
    driver::{
        disposable_source,
        policy::{Channel, Network, Pairing, Purpose, Registration},
        screen::Dial,
        session::Candidate,
        supervisor::Driver,
    },
    wire::{self, invite::Invitation},
};
use std::{
    net::SocketAddr,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};
use tokio::{
    runtime::Handle,
    sync::mpsc,
    task::JoinHandle,
    time::{sleep, timeout},
};

#[derive(Default)]
struct Memory {
    list: Mutex<List>,
    history: Mutex<Vec<List>>,
    unavailable_retirements: AtomicUsize,
    fail: Mutex<Option<(u64, Outcome, bool)>>,
}

impl TrustStore for Memory {
    fn load(&self) -> std::result::Result<List, StoreError> {
        Ok(self.list.lock().unwrap().clone())
    }
    fn commit(&self, expected: u64, next: &List, permit: crate::CommitPermit<'_>) -> Outcome {
        let mut list = self.list.lock().unwrap();
        assert_eq!(list.revision, expected);
        assert_eq!(next.revision, expected + 1);
        permit.write(|| {
            if next.retired.len() > list.retired.len()
                && self
                    .unavailable_retirements
                    .fetch_update(SeqCst, SeqCst, |n| n.checked_sub(1))
                    .is_ok()
            {
                return Outcome::Failed;
            }
            let mut result = Outcome::Committed;
            let mut failure_step = self.fail.lock().unwrap();
            if let Some((revision, failure, after)) = *failure_step
                && revision == next.revision
            {
                *failure_step = None;
                if !after {
                    return failure;
                }
                result = failure;
            }
            *list = next.clone();
            self.history.lock().unwrap().push(next.clone());
            result
        })
    }
}

#[derive(Default)]
struct Policy {
    enrollment: AtomicUsize,
    checked: AtomicUsize,
    reject: AtomicBool,
}

impl Validator for Policy {
    fn enroll(&self, _: PeerId, profile: &Enrollment) -> std::result::Result<Binding, Rejected> {
        self.enrollment.fetch_add(1, SeqCst);
        Ok(Binding {
            unique: profile.data.clone(),
            data: profile.data.clone(),
        })
    }
    fn preface(
        &self,
        _: PeerId,
        binding: &Binding,
        received: &[u8],
    ) -> std::result::Result<(), Rejected> {
        self.checked.fetch_add(1, SeqCst);
        if self.reject.load(SeqCst) || binding.data != received {
            return Err(Rejected::Policy);
        }
        Ok(())
    }
}

/// Test boundary shared by the engine and the public facade. Count reads
/// separately from the startup load needed to bring the endpoint online.
pub(super) struct CountedSource {
    pub(super) source: Arc<dyn crate::IdentitySource>,
    pub(super) reads: Arc<AtomicUsize>,
}

impl crate::IdentitySource for CountedSource {
    fn load_into(&self, dest: &mut [u8; 32]) -> Result<(), crate::IdentityError> {
        self.reads.fetch_add(1, SeqCst);
        self.source.load_into(dest)
    }
}

pub(super) struct Node {
    identity_reads: Arc<AtomicUsize>,
    source: Arc<dyn crate::IdentitySource>,
    engine: Engine,
    driver: Driver,
    incoming: mpsc::Receiver<Candidate>,
    memory: Arc<Memory>,
    policy: Arc<Policy>,
    writer: JoinHandle<()>,
}

impl Node {
    async fn new(role: Role, name: &str) -> Self {
        let (local, source) = disposable_source();
        let identity_reads = Arc::new(AtomicUsize::new(0));
        let source: Arc<dyn crate::IdentitySource> = Arc::new(CountedSource {
            source,
            reads: identity_reads.clone(),
        });
        let memory = Arc::new(Memory::default());
        let policy = Arc::new(Policy::default());
        let (trust, writer) = Trust::open(local, memory.clone()).await.unwrap();
        let protocols = Protocols::new("example", Channel::Development, role).unwrap();
        let (driver, incoming) = Driver::start(
            &Handle::current(),
            source.clone(),
            local,
            protocols.clone(),
            Network::Loopback,
        );
        let profile = Enrollment {
            role,
            name: name.into(),
            data: name.as_bytes().to_vec(),
        };
        let engine = Engine {
            drop_message: None,
            local,
            protocols,
            profile,
            preface: name.as_bytes().to_vec(),
            validators: policy.clone(),
            callbacks: Default::default(),
            trust,
            attempts: Attempts::default(),
        };
        Self {
            identity_reads,
            source,
            engine,
            driver,
            incoming,
            memory,
            policy,
            writer,
        }
    }

    /// A new endpoint for the same identity and saved grants, as after the
    /// device comes back online. The previous driver must have shut down.
    async fn restart(&mut self) {
        self.driver.shutdown().await.unwrap();
        let (driver, incoming) = Driver::start(
            &Handle::current(),
            self.source.clone(),
            self.engine.local,
            self.engine.protocols.clone(),
            Network::Loopback,
        );
        self.driver = driver;
        self.incoming = incoming;
        self.configure(Pairing::Closed).await;
    }

    async fn configure(&self, pairing: Pairing) {
        self.driver
            .configure(Registration::new(pairing, self.engine.trust.pins()).unwrap())
            .await
            .unwrap();
    }

    async fn address(&self) -> SocketAddr {
        timeout(Duration::from_secs(3), async {
            loop {
                if let Some(addr) = self
                    .driver
                    .binding()
                    .and_then(|b| b.routes.first().copied())
                {
                    return addr;
                }
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap()
    }

    async fn offer(&self) -> zeroize::Zeroizing<String> {
        self.configure(Pairing::Host).await;
        let invitation = Invitation {
            host: self.engine.local,
            attempt: AttemptId(*wire::random().unwrap()),
            secret: wire::random().unwrap(),
            expires: now().unwrap() + 120,
            routes: vec![self.address().await],
        };
        let text = invitation
            .display(&self.engine.protocols, Network::Loopback)
            .unwrap();
        self.engine.attempts.open(invitation).unwrap();
        text
    }

    async fn join(&self, text: &str) {
        let offer = Invitation::import(
            text,
            &self.engine.protocols,
            Network::Loopback,
            self.engine.local,
            now().unwrap(),
        )
        .unwrap();
        let host = offer.host;
        self.engine.attempts.open(offer).unwrap();
        self.configure(Pairing::Join(host)).await;
    }

    async fn candidates(&self, other: &mut Self, purpose: Purpose) -> (Candidate, Candidate) {
        let dial = Dial {
            id: 1,
            peer: other.engine.local,
            purpose,
            address: other.address().await,
            cancelled: Default::default(),
        };
        timeout(Duration::from_secs(4), async {
            let result = self.driver.dial(dial).await.result.unwrap();
            (result, other.incoming.recv().await.unwrap())
        })
        .await
        .unwrap()
    }

    pub(super) async fn close(mut self) {
        self.driver.shutdown().await.unwrap();
        drop(self.engine);
        self.writer.await.unwrap();
    }
}

async fn approve(engine: &Engine) -> u32 {
    let mut status = engine.attempts.status();
    status
        .wait_for(|s| s.phase == Phase::Reviewing)
        .await
        .unwrap();
    let review = engine.attempts.review().unwrap();
    let number = review.number;
    for i in 0..4 {
        let mut changed = review.clone();
        match i {
            0 => changed.enrollment.name.push('!'),
            1 => {
                changed.enrollment.role = if changed.enrollment.role == Role::Both {
                    Role::DialOnly
                } else {
                    Role::Both
                }
            }
            2 => changed.enrollment.data.push(0),
            _ => changed.number += 1,
        }
        assert!(engine.attempts.approve(changed).is_err());
    }
    engine.attempts.approve(review.clone()).unwrap();
    assert!(engine.attempts.approve(review).is_err());
    number
}

async fn ceremony(a: &Node, b: &mut Node) -> (Result<PairingId>, Result<PairingId>) {
    let offer = b.offer().await;
    a.join(&offer).await;
    let (Candidate::Pair(client), Candidate::Pair(server)) = a.candidates(b, Purpose::Pair).await
    else {
        panic!()
    };
    timeout(Duration::from_secs(5), async {
        let (x, y, d, h) = tokio::join!(
            a.engine.pair(client),
            b.engine.pair(server),
            approve(&a.engine),
            approve(&b.engine)
        );
        assert_eq!(d, h);
        (x, y)
    })
    .await
    .expect("pairing stalled")
}

pub(super) async fn paired(roles: (Role, Role)) -> (Node, Node, PairingId) {
    let a = Node::new(roles.0, "camera").await;
    let mut b = Node::new(roles.1, "receiver").await;
    let (x, y) = ceremony(&a, &mut b).await;
    let id = x.unwrap();
    assert!(y.unwrap() == id);
    a.configure(Pairing::Closed).await;
    b.configure(Pairing::Closed).await;
    (a, b, id)
}

pub(super) async fn admit(a: &Node, b: &mut Node) -> (Result<Link>, Result<Link>) {
    let (Candidate::Link(client), Candidate::Link(server)) = a.candidates(b, Purpose::Link).await
    else {
        panic!()
    };
    timeout(Duration::from_secs(5), async {
        tokio::join!(a.engine.admit(client), b.engine.admit(server))
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn i1_i3_i4_i6_i10_pair_review_admit_exchange_revoke() {
    let (a, mut b, id) = paired((Role::DialOnly, Role::AcceptOnly)).await;
    for (n, expected) in [
        (&a, vec![State::Pending, State::Active, State::Active]),
        (&b, vec![State::Pending, State::Committed, State::Active]),
    ] {
        let history = n.memory.history.lock().unwrap();
        assert_eq!(
            history
                .iter()
                .map(|list| list.entries[0].state)
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(n.engine.attempts.status().borrow().phase, Phase::Done);
        assert_eq!(n.engine.trust.status().borrow().active, 1);
    }
    let (d, h) = admit(&a, &mut b).await;
    let (d, h) = (d.unwrap(), h.unwrap());
    assert!(d.id() == h.id() && h.pairing == id && d.peer == b.engine.local);
    assert!(d.open(Kind::Agents).await.is_err());
    assert!(h.open(Kind::Control).await.is_err());
    let mut send = d.open(Kind::Control).await.unwrap();
    assert!(d.open(Kind::Control).await.is_err());
    let mut receive = h.accept().await.unwrap();
    assert_eq!(receive.kind, Kind::Control);
    send.write(b"frame").await.unwrap();
    assert_eq!(receive.read(5).await.unwrap().bytes(), b"frame");
    send.finish().await.unwrap();
    assert_eq!(a.engine.trust.remove(id).await.unwrap(), Outcome::Committed);
    assert!(d.reserve(|| panic!("revoked")).is_err());
    assert!(a.engine.trust.remove(id).await.is_err());
    assert!(a.memory.load().unwrap().retired.contains(&id));
    tokio::join!(a.close(), b.close());
}

mod activation;
mod admission;
mod attempts;
mod early;
mod interruptions;
mod number;

#[tokio::test]
async fn i9_i14_cancelled_validator_keeps_capacity_until_shutdown_can_join_it() {
    let callbacks = Arc::new(super::Callbacks::default());
    let held = callbacks
        .0
        .acquire_many(super::MAX_CALLBACKS - 1)
        .await
        .unwrap();
    let (started, running) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let worker = callbacks.clone();
    let pending = tokio::spawn(async move {
        worker
            .run(move || {
                started.send(()).unwrap();
                wait.recv().unwrap();
                Ok(())
            })
            .await
    });
    running.await.unwrap();
    pending.abort();
    assert!(pending.await.unwrap_err().is_cancelled());
    assert_eq!(callbacks.run(|| Ok(())).await, Err(Error::Deferred));
    drop(held);
    assert!(
        timeout(Duration::from_millis(25), callbacks.drain())
            .await
            .is_err()
    );
    release.send(()).unwrap();
    timeout(Duration::from_secs(2), callbacks.drain())
        .await
        .unwrap();
    assert_eq!(
        callbacks.0.available_permits(),
        super::MAX_CALLBACKS as usize
    );
}
