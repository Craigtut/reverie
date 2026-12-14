use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use tokio::sync::oneshot;

struct Unavailable(IdentityError);

impl IdentitySource for Unavailable {
    fn load_into(&self, _: &mut [u8; 32]) -> std::result::Result<(), IdentityError> {
        Err(self.0)
    }
}

fn host() -> Registration {
    Registration::new(Pairing::Host, []).unwrap()
}

#[tokio::test]
async fn i7_absent_locked_corrupt_and_mismatched_seeds_never_bind() {
    for reason in [
        IdentityError::Missing,
        IdentityError::Locked,
        IdentityError::Corrupt,
        IdentityError::Mismatch,
    ] {
        let expected = Identity::disposable().peer();
        assert_eq!(format!("{expected:?}"), "PeerId(..)");
        let source: Arc<dyn IdentitySource> = if reason == IdentityError::Mismatch {
            Arc::new(Source(Identity::disposable()))
        } else {
            Arc::new(Unavailable(reason))
        };
        let (mut driver, _incoming) = Driver::start(
            &Handle::current(),
            source,
            expected,
            protocols(Role::Both),
            Network::Loopback,
        );
        assert_eq!(driver.configure(host()).await, Err(Error::Identity(reason)));
        assert!(driver.binding().is_none());
        driver.shutdown().await.unwrap();
    }
}

struct Delayed {
    key: Source,
    count: AtomicUsize,
    started: std::sync::Mutex<Option<oneshot::Sender<()>>>,
    resume: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl IdentitySource for Delayed {
    fn load_into(&self, dst: &mut [u8; 32]) -> std::result::Result<(), IdentityError> {
        self.count.fetch_add(1, SeqCst);
        if let Some(tx) = self.started.lock().unwrap().take() {
            tx.send(()).unwrap();
            self.resume
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
        }
        self.key.load_into(dst)
    }
}

#[tokio::test]
async fn i14_cancelled_activation_is_drained_and_idle_never_reads_identity() {
    let (start, started) = oneshot::channel();
    let (resume, pause) = std::sync::mpsc::channel();
    let key = Identity::disposable();
    let id = key.peer();
    let source = Arc::new(Delayed {
        key: Source(key),
        count: AtomicUsize::new(0),
        started: std::sync::Mutex::new(Some(start)),
        resume: std::sync::Mutex::new(pause),
    });
    let (mut driver, _inbox) = Driver::start(
        &Handle::current(),
        source.clone(),
        id,
        protocols(Role::Both),
        Network::Loopback,
    );
    driver
        .configure(Registration::new(Pairing::Closed, []).unwrap())
        .await
        .unwrap();
    assert!(driver.binding().is_none());
    assert_eq!(source.count.load(SeqCst), 0);
    tokio::select! {
        _ = driver.configure(host()) => panic!("bind passed a blocked source"),
        start = started => start.unwrap(),
    }
    resume.send(()).unwrap();
    // A serialized command must see a fully retired endpoint, never a
    // surviving listener from the dropped activation waiter.
    assert_eq!(driver.replace().await, Err(Error::Offline));
    assert!(driver.binding().is_none());
    assert_eq!(driver.bind_attempts.load(SeqCst), 0);
    driver.configure(host()).await.unwrap();
    assert_eq!(driver.bind_attempts.load(SeqCst), 1);
    assert_eq!(driver.binding().unwrap().generation, 1);
    assert_eq!(source.count.load(SeqCst), 2);
    driver.shutdown().await.unwrap();
    driver.shutdown().await.unwrap();
}

#[tokio::test]
#[ignore = "temporarily binds real IPv4 and IPv6 wildcard sockets"]
async fn i8_i14_dual_stack_collision_falls_back_and_releases_both_ports() {
    let f = Factory {
        network: Network::Direct,
        ..factory()
    };
    let host = Identity::disposable();
    let ep = f.bind(&host, None).await.unwrap();
    let sockets = ep.bound_sockets();
    assert_eq!(sockets.len(), 2);
    assert!(sockets.iter().all(|s| s.port() != 0));
    let next = f.bind(&host, Some(&sockets)).await.unwrap();
    assert_eq!(ep.id(), next.id());
    assert!(next.bound_sockets().iter().all(|s| !sockets.contains(s)));
    super::super::factory::retire(next).await.unwrap();
    super::super::factory::retire(ep).await.unwrap();
    let rebound = f.bind(&host, Some(&sockets)).await.unwrap();
    assert_eq!(rebound.bound_sockets(), sockets);
    super::super::factory::retire(rebound).await.unwrap();
}

#[tokio::test]
async fn i9_unadmitted_handle_expires_even_if_the_waiter_is_idle() {
    let (a, mut b) = nodes().await;
    let Candidate::Link(mut idle) = a.connect(&b).await.unwrap() else {
        panic!()
    };
    let _held = b.next().await;
    assert_eq!(b.driver.counts().unadmitted, 1);
    // Keep the native QUIC timers and the supervisor on the same clock.
    sleep(Duration::from_millis(10_200)).await;
    assert!(matches!(
        idle.control().await,
        Err(Error::Timeout | Error::Retired)
    ));
    assert_eq!(b.driver.counts().unadmitted, 0);
    tokio::join!(a.shutdown(), b.shutdown());
}
