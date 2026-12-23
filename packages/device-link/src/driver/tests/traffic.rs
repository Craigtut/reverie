use super::super::{
    budget::{MAX_FRAME, MAX_UNTRUSTED, REPLACE_AT},
    frame::Delivery,
};
use super::*;
use iroh::EndpointAddr;

#[tokio::test]
async fn i9_i14_denial_triggers_replacement_then_cooldown_protects_live_link() {
    let (host, mut known) = nodes().await;
    let addr = host.address().await;
    let generation = host.driver.binding().unwrap().generation;
    // Fill only the accounting table. The last denial, replacement, and
    // reconnects below use real endpoints and the ordinary timer loop.
    let fill = |n| {
        for _ in 0..n {
            let mut slot = host.driver.budget.reserve(addr.ip(), None).unwrap();
            slot.identified(Identity::disposable().peer());
            slot.drain();
        }
    };
    fill(REPLACE_AT - 1);
    assert!(!host.driver.budget.replacement_due());
    let f = factory();
    let ep = f.bind(&Identity::disposable(), None).await.unwrap();
    let target = EndpointAddr::new(iroh::EndpointId::from_bytes(host.id.as_bytes()).unwrap())
        .with_ip_addr(addr);
    let _ = timeout(
        Duration::from_secs(3),
        ep.connect(target, f.protocols.alpn(Purpose::Link)),
    )
    .await
    .unwrap();
    timeout(Duration::from_secs(6), async {
        while !host
            .driver
            .binding()
            .is_some_and(|b| b.generation > generation)
        {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    ep.close().await;
    assert_eq!(host.address().await, addr);
    assert_eq!(host.driver.counts().rejected_keys, 0);
    let (first, _remote, _ga, _gb) = live(&host, &mut known).await;
    fill(MAX_UNTRUSTED);
    assert!(host.driver.budget.reserve(addr.ip(), None).is_err());
    assert_eq!(host.driver.replace().await, Err(Error::Deferred));
    let mut second = Node::new(Role::Both);
    second.pin(host.id, Role::Both).await;
    let pins = [(known.id, Role::Both), (second.id, Role::Both)];
    host.driver
        .configure(Registration::new(Pairing::Closed, pins).unwrap())
        .await
        .unwrap();
    let (_other, _inbound, _gc, _gd) = live(&host, &mut second).await;
    first.lease.try_reserve(|| ()).unwrap();
    assert_eq!(host.driver.counts().active, 2);
    tokio::join!(host.shutdown(), known.shutdown(), second.shutdown());
}

#[tokio::test]
async fn i9_admission_length_and_cumulative_caps_apply_before_allocation() {
    let (a, mut b) = nodes().await;
    let Candidate::Link(mut dialer) = a.connect(&b).await.unwrap() else {
        panic!()
    };
    let Candidate::Link(mut listener) = b.next().await else {
        panic!()
    };
    let mut left = dialer.control().await.unwrap();
    assert_eq!(
        left.writer.write(&[0; 4093]).await,
        Err(Delivery::Unsent(Error::Limit))
    );
    left.writer.write(&[42; 4092]).await.unwrap();
    let mut right = listener.control().await.unwrap();
    let frame = right.reader.read(4092).await.unwrap();
    assert_eq!(frame.bytes().len(), 4092);
    assert_eq!(b.driver.counts().buffered, 4092);
    assert_eq!(
        left.writer.write(&[1]).await,
        Err(Delivery::Unsent(Error::Limit))
    );
    drop(frame);
    assert_eq!(b.driver.counts().buffered, 0);
    tokio::join!(a.shutdown(), b.shutdown());
}

#[tokio::test]
async fn i9_truncated_or_oversized_prefix_never_yields_a_frame() {
    for (len, error) in [
        (0, Error::Limit),
        (4093, Error::Limit),
        (u32::MAX, Error::Limit),
        (3, Error::Malformed),
    ] {
        let key = Identity::disposable();
        let f = factory();
        let client = f.bind(&key, None).await.unwrap();
        let mut host = Node::new(Role::Both);
        host.pin(key.peer(), Role::Both).await;
        let target = EndpointAddr::new(iroh::EndpointId::from_bytes(host.id.as_bytes()).unwrap())
            .with_ip_addr(host.address().await);
        let conn = client
            .connect(target, f.protocols.alpn(Purpose::Link))
            .await
            .unwrap();
        let Candidate::Link(mut server) = host.next().await else {
            panic!()
        };
        let (mut tx, _) = conn.open_bi().await.unwrap();
        tx.write_all(&len.to_be_bytes()).await.unwrap();
        tx.write_all(&[0]).await.unwrap();
        tx.finish().unwrap();
        let mut control = server.control().await.unwrap();
        assert_eq!(control.reader.read(usize::MAX).await.err(), Some(error));
        assert_eq!(host.driver.counts().buffered, 0);
        tokio::join!(client.close(), host.shutdown());
    }
}

#[tokio::test]
async fn i6_i11_revocation_after_prefix_wakes_writer_and_fences_finish() {
    let (a, mut b) = nodes().await;
    let (out, incoming, gate, _gb) = live(&a, &mut b).await;
    let mut writer = out.stream(true, 0).await.unwrap().writer;
    let mut finish = out.stream(true, 0).await.unwrap().writer;
    let mut untouched = out.stream(true, 0).await.unwrap().writer;
    // Do not read until the peer has sent a prefix. The native window is
    // smaller than this frame, so completion cannot win the race.
    let task = tokio::spawn(async move { writer.write(&vec![7; MAX_FRAME]).await });
    let mut receiver = incoming.stream(false, 0).await.unwrap();
    assert!(!task.is_finished());
    assert_eq!(a.driver.counts().buffered, MAX_FRAME);
    finish.write(b"one").await.unwrap();
    gate.revoke();
    let cancelled = timeout(Duration::from_secs(3), task)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(cancelled, Err(Delivery::PossiblySent(_))));
    assert!(matches!(
        untouched.write(b"late").await,
        Err(Delivery::Unsent(_))
    ));
    assert!(matches!(
        finish.finish().await,
        Err(Delivery::PossiblySent(_))
    ));
    assert!(receiver.reader.read(MAX_FRAME).await.is_err());
    assert!(out.lease.try_reserve(|| ()).is_err());
    tokio::join!(a.shutdown(), b.shutdown());
}

#[tokio::test]
async fn i14_shutdown_releases_port_with_blocked_io_and_live_clones() {
    let (a, mut b) = nodes().await;
    let address = a.address().await;
    let (out, incoming, _ga, _gb) = live(&a, &mut b).await;
    let held = out.lease.clone();
    let mut stream = out.stream(true, 0).await.unwrap();
    let task = tokio::spawn(async move { stream.writer.write(&vec![9; MAX_FRAME]).await });
    let _unread = incoming.stream(false, 0).await.unwrap();
    assert!(!task.is_finished());
    a.shutdown().await;
    assert!(held.try_reserve(|| ()).is_err());
    assert!(task.await.unwrap().is_err());
    assert!(UdpSocket::bind(address).is_ok());
    b.shutdown().await;
}

#[tokio::test]
async fn i9_fresh_key_burst_keeps_capacity_for_known_outbound() {
    let (host, mut known) = nodes().await;
    let target = EndpointAddr::new(iroh::EndpointId::from_bytes(host.id.as_bytes()).unwrap())
        .with_ip_addr(host.address().await);
    let mut attempts = tokio::task::JoinSet::new();
    // Force a completed denial first, then hit the server with simultaneous
    // fresh keys from the same source.
    for i in 0..25 {
        let target = target.clone();
        attempts.spawn(async move {
            let f = factory();
            let ep = f.bind(&Identity::disposable(), None).await.unwrap();
            if let Ok(Ok(conn)) = timeout(
                Duration::from_millis(1200),
                ep.connect(target, f.protocols.alpn(Purpose::Link)),
            )
            .await
            {
                conn.closed().await;
            }
            ep.close().await;
        });
        if i == 0 {
            timeout(Duration::from_secs(3), async {
                while host.driver.counts().rejected_keys == 0 {
                    sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
        }
    }
    timeout(Duration::from_secs(4), async {
        while host.driver.counts().refused < 10 {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let before = host.driver.counts();
    assert!(before.unadmitted + before.draining <= 3);
    assert_eq!(before.buffered, 0);
    let (_out, _incoming, _ga, _gb) = live(&host, &mut known).await;
    while let Some(result) = attempts.join_next().await {
        result.unwrap();
        let counts = host.driver.counts();
        assert!(counts.unadmitted + counts.draining + counts.active <= 4);
    }
    assert_eq!(host.driver.counts().active, 1);
    assert_eq!(host.driver.counts().buffered, 0);
    tokio::join!(host.shutdown(), known.shutdown());
}

#[tokio::test]
async fn i5_warm_dial_reports_working_path_instead_of_silent_hint() {
    let (a, mut b) = nodes().await;
    let working = b.address().await;
    let silent = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    drop(live(&a, &mut b).await);
    sleep(Duration::from_millis(700)).await;
    let (out, incoming, ga, gb) = timeout(
        Duration::from_secs(4),
        live_via(&a, &mut b, silent.local_addr().unwrap()),
    )
    .await
    .unwrap();
    let observed = out.observed_route.unwrap();
    assert_eq!(observed, working);
    drop((out, incoming, ga, gb));
    a.driver.replace().await.unwrap();
    drop(live_via(&a, &mut b, observed).await);
    tokio::join!(a.shutdown(), b.shutdown());
}

#[tokio::test]
async fn i9_i14_initial_replacement_waits_for_idle_or_hard_limit() {
    for force in [false, true] {
        let (host, mut known) = nodes().await;
        let addr = host.address().await;
        let link = live(&host, &mut known).await;
        let lease = link.0.lease.clone();
        let generation = host.driver.binding().unwrap().generation;
        let fill = |n| {
            for _ in 0..n {
                let mut slot = host.driver.budget.reserve(addr.ip(), None).unwrap();
                slot.identified(Identity::disposable().peer());
                slot.drain();
            }
        };
        fill(REPLACE_AT);
        sleep(Duration::from_millis(550)).await;
        assert_eq!(host.driver.binding().unwrap().generation, generation);
        lease.try_reserve(|| ()).unwrap();
        if force {
            fill(MAX_UNTRUSTED - REPLACE_AT);
            assert!(host.driver.budget.reserve(addr.ip(), None).is_err());
        } else {
            drop(link);
        }
        timeout(Duration::from_secs(6), async {
            while !host
                .driver
                .binding()
                .is_some_and(|b| b.generation > generation)
            {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(lease.try_reserve(|| ()).is_err());
        assert_eq!(host.driver.counts().rejected_keys, 0);
        tokio::join!(host.shutdown(), known.shutdown());
    }
}

#[tokio::test]
async fn i9_native_negotiation_credit_stops_at_four_kib() {
    let key = Identity::disposable();
    let f = factory();
    let client = f.bind(&key, None).await.unwrap();
    let mut host = Node::new(Role::Both);
    host.pin(key.peer(), Role::Both).await;
    let target = EndpointAddr::new(iroh::EndpointId::from_bytes(host.id.as_bytes()).unwrap())
        .with_ip_addr(host.address().await);
    let conn = client
        .connect(target, f.protocols.alpn(Purpose::Link))
        .await
        .unwrap();
    let _unread = host.next().await;
    let (mut tx, _) = conn.open_bi().await.unwrap();
    tx.write_all(&[0; 4096]).await.unwrap();
    assert!(
        timeout(Duration::from_millis(200), tx.write_all(&[0]))
            .await
            .is_err()
    );
    tokio::join!(client.close(), host.shutdown());
}

#[tokio::test]
async fn i9_max_frame_and_control_progress_with_eight_unread_streams() {
    let (a, mut b) = nodes().await;
    let (out, incoming, _ga, _gb) = live(&a, &mut b).await;
    let mut blocked = tokio::task::JoinSet::new();
    let mut unread = Vec::new();
    for _ in 0..8 {
        let mut stream = out.stream(true, 0).await.unwrap();
        blocked.spawn(async move { stream.writer.write(&vec![0; 512 * 1024]).await });
        unread.push(incoming.stream(false, 0).await.unwrap());
    }
    let mut bulk = out.stream(true, 0).await.unwrap();
    let writing = tokio::spawn(async move {
        bulk.writer.write(&vec![7; MAX_FRAME]).await.unwrap();
        bulk.writer.finish().await.unwrap();
    });
    let mut reader = incoming.stream(false, 0).await.unwrap();
    let start = std::time::Instant::now();
    timeout(Duration::from_secs(1), async {
        let mut control = out.stream(true, 10).await.unwrap();
        control.writer.write(b"receipt").await.unwrap();
        let mut rx = incoming.stream(false, 10).await.unwrap();
        assert_eq!(rx.reader.read(7).await.unwrap().bytes(), b"receipt");
    })
    .await
    .unwrap();
    eprintln!("receipt with stalled streams: {:?}", start.elapsed());
    assert!(!writing.is_finished());
    let frame = reader.reader.read(MAX_FRAME).await.unwrap();
    assert_eq!(frame.bytes().len(), MAX_FRAME);
    writing.await.unwrap();
    assert!(blocked.try_join_next().is_none());
    tokio::join!(a.shutdown(), b.shutdown());
}

#[test]
fn i9_max_frame_with_delayed_io_turns() {
    // Delay native I/O dispatch on the single runtime driving both endpoints.
    // This exercises stream credit without relying on a proxy that multipath
    // can bypass. It is a scheduling delay, not a simulated network RTT.
    let parks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = parks.clone();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .on_thread_park(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(10));
        })
        .build()
        .unwrap()
        .block_on(async {
            let (a, mut b) = nodes().await;
            let (out, incoming, _ga, _gb) = live(&a, &mut b).await;
            let mut stream = out.stream(true, 0).await.unwrap();
            let start = std::time::Instant::now();
            parks.store(0, std::sync::atomic::Ordering::Relaxed);
            let writing = tokio::spawn(async move {
                stream.writer.write(&vec![5; MAX_FRAME]).await.unwrap();
                stream.writer.finish().await.unwrap();
            });
            let mut rx = incoming.stream(false, 0).await.unwrap();
            let frame = rx.reader.read(MAX_FRAME).await.unwrap();
            writing.await.unwrap();
            let turns = parks.load(std::sync::atomic::Ordering::Relaxed);
            eprintln!("8 MiB in {:?}, {turns} delayed turns", start.elapsed());
            assert!(turns > 0, "runtime never applied the scheduling delay");
            assert_eq!(frame.bytes().len(), MAX_FRAME);
            assert!(frame.bytes().iter().all(|&b| b == 5));
            tokio::join!(a.shutdown(), b.shutdown());
        });
}

#[tokio::test]
async fn i5_report_split_across_a_network_change_keeps_its_original_generation() {
    use super::super::gate::Epoch;
    let key = Identity::disposable();
    let f = factory();
    let client = f.bind(&key, None).await.unwrap();
    let mut host = Node::new(Role::Both);
    host.pin(key.peer(), Role::Both).await;
    let target = EndpointAddr::new(iroh::EndpointId::from_bytes(host.id.as_bytes()).unwrap())
        .with_ip_addr(host.address().await);
    let conn = client
        .connect(target, f.protocols.alpn(Purpose::Link))
        .await
        .unwrap();
    let Candidate::Link(mut server) = host.next().await else {
        panic!()
    };
    let (mut tx, _) = conn.open_bi().await.unwrap();

    let before = Epoch::default();
    let after = Epoch::default();
    let (network, watch) = tokio::sync::watch::channel(before.clone());
    let report =
        crate::wire::routes::report(&[1; 32], ConnectionId([2; 16]), &[], Network::Loopback)
            .unwrap();
    tx.write_all(&(report.len() as u32).to_be_bytes())
        .await
        .unwrap();
    tx.write_all(&report[..1]).await.unwrap();
    let mut control = server.control().await.unwrap();
    // The charge proves the reader consumed the header. Only then switch
    // networks and complete the payload of the original frame.
    let finish = async {
        timeout(Duration::from_secs(2), async {
            while host.driver.counts().buffered != report.len() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        network.send_replace(after.clone());
        tx.write_all(&report[1..]).await.unwrap();
    };
    let (read, ()) = tokio::join!(control.reader.read_in(report.len(), Some(watch)), finish);
    let (frame, generation) = read.unwrap();
    assert_eq!(frame.bytes(), report.as_slice());
    assert!(generation.as_ref().unwrap().same(&before));
    assert!(!generation.unwrap().same(&after));
    tokio::join!(client.close(), host.shutdown());
}

#[tokio::test]
async fn i5_i9_returning_viewer_can_connect_while_reverse_dials_drain() {
    let (viewer, mut host) = nodes().await;
    let source = viewer.address().await.ip();
    // A sleeping viewer gives the desktop no handshake to close. Hold the
    // same permits as the driver's conservative 60 second drain.
    let mut draining = Vec::new();
    for _ in 0..3 {
        let mut permit = host.driver.budget.reserve(source, Some(viewer.id)).unwrap();
        permit.identified(viewer.id);
        permit.drain();
        draining.push(permit);
    }
    let (_client, _server, _a, _b) = live(&viewer, &mut host).await;
    assert_eq!(host.driver.counts().draining, 3);
    assert!(host.driver.budget.reserve(source, Some(viewer.id)).is_err());
    assert!(host.driver.budget.reserve(source, None).is_err());
    drop(draining);
    tokio::join!(host.shutdown(), viewer.shutdown());
}
