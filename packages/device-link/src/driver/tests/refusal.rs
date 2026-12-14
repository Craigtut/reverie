use super::*;
use iroh::{Endpoint, EndpointAddr};
use rustls::NamedGroup;
use std::net::IpAddr;

#[test]
fn i8_routes_are_normalized_before_screening() {
    for value in [
        "0.0.0.0:1",
        "127.0.0.1:1",
        "[::ffff:127.0.0.1]:1",
        "100.128.0.1:2",
        "192.168.0.1:0",
        "[fe80::2]:3",
        "[fc00::1%2]:8",
        "203.0.113.1:5",
    ] {
        assert!(Network::Direct.route(value.parse().unwrap()).is_err());
    }
    for value in [
        "100.64.0.1:2",
        "100.127.255.255:2",
        "10.0.0.1:1",
        "172.16.1.1:1",
        "[fd00::1]:9",
    ] {
        assert!(Network::Direct.route(value.parse().unwrap()).is_ok());
    }
    let mapped = Network::Direct
        .route("[::ffff:192.168.1.1]:5".parse().unwrap())
        .unwrap();
    assert_eq!(mapped.ip(), IpAddr::from([192, 168, 1, 1]));
    assert_eq!(mapped.port(), 5);
}

#[test]
fn i12_protocols_cannot_alias_each_other() {
    for bad in ["", "a/b", "test\0", "A"] {
        assert!(Protocols::new(bad, Channel::Development, Role::Both).is_err());
    }
    let dev = protocols(Role::Both);
    assert_eq!(dev.alpn(Purpose::Pair), b"example/dev/2/pair");
    assert_eq!(dev.alpn(Purpose::Link), b"example/dev/1/link");
    for direction in [Direction::Accept, Direction::Dial] {
        assert_eq!(
            dev.verify(b"example/dev/1/pair", direction),
            Err(Error::Protocol)
        );
    }
    let prod = Protocols::new("example", Channel::Production, Role::Both).unwrap();
    assert_ne!(dev.channel.port(), prod.channel.port());
    assert_eq!(
        dev.verify(b"unknown", Direction::Accept),
        Err(Error::Protocol)
    );
    for p in [Purpose::Pair, Purpose::Link] {
        assert_eq!(
            dev.verify(prod.alpn(p), Direction::Accept),
            Err(Error::Protocol)
        );
        assert_eq!(
            prod.verify(dev.alpn(p), Direction::Dial),
            Err(Error::Protocol)
        );
        assert_eq!(
            protocols(Role::DialOnly).verify(dev.alpn(p), Direction::Accept),
            Err(Error::Direction)
        );
    }
    assert!(
        Registration::new(
            Pairing::Closed,
            (0..17).map(|i| (PeerId([i; 32]), Role::Both))
        )
        .is_err()
    );
}

async fn dial_native(ep: &Endpoint, node: &Node, protocol: &[u8]) -> bool {
    let id = iroh::EndpointId::from_bytes(node.id.as_bytes()).unwrap();
    let target = EndpointAddr::new(id).with_ip_addr(node.address().await);
    timeout(Duration::from_secs(5), ep.connect(target, protocol))
        .await
        .unwrap()
        .is_ok()
}

#[tokio::test]
async fn i8_i12_classical_only_and_unregistered_protocols_cannot_reach_negotiation() {
    for classical in [false, true] {
        let mut f = factory();
        if classical {
            f.group = NamedGroup::X25519;
        } else {
            f.protocols = Protocols::new("example", Channel::Production, Role::Both).unwrap();
        }
        let key = Identity::disposable();
        let mut server = Node::new(Role::Both);
        server.pin(key.peer(), Role::Both).await;
        let other = f.bind(&key, None).await.unwrap();
        assert!(!dial_native(&other, &server, f.protocols.alpn(Purpose::Link)).await);
        assert!(server.incoming.try_recv().is_err());
        let addr = other.bound_sockets()[0];
        let dial = server.driver.dial(request(key.peer(), addr));
        let (result, accepted) = tokio::join!(dial, async { other.accept().await.unwrap().await });
        assert!(result.result.is_err());
        assert!(accepted.is_err());
        assert_eq!(server.driver.counts().buffered, 0);
        other.close().await;
        server.shutdown().await;
    }
}

#[tokio::test]
async fn i8_refused_deferred_cancelled_and_timed_out_are_distinct() {
    let a = Node::new(Role::Both);
    let mut b = Node::new(Role::DialOnly);
    a.pin(b.id, Role::Both).await;
    b.pin(a.id, Role::Both).await;
    assert!(matches!(a.connect(&b).await, Err(Error::Refused)));
    let mut invalid = request(b.id, "10.0.0.1:10".parse().unwrap());
    invalid.id = 749;
    let bad = a.driver.dial(invalid).await;
    assert_eq!(bad.id, 749);
    assert!(matches!(bad.result, Err(Error::Route)));
    let cancelled = request(b.id, b.address().await);
    cancelled.cancelled.cancel();
    assert!(matches!(
        a.driver.dial(cancelled).await.result,
        Err(Error::Cancelled)
    ));
    let silent = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = silent.local_addr().unwrap();
    // Iroh remembers routes by key. This key has only the silent socket.
    let absent = Identity::disposable().peer();
    a.pin(absent, Role::Both).await;
    let run = || a.driver.dial(request(absent, addr));
    let (x, y, z, overflow) = tokio::join!(run(), run(), run(), run());
    let results = [x, y, z, overflow];
    assert!(
        results
            .iter()
            .any(|r| matches!(r.result, Err(Error::Deferred)))
    );
    assert!(
        results
            .iter()
            .any(|r| matches!(r.result, Err(Error::Timeout)))
    );
    assert!(b.incoming.try_recv().is_err());
    assert_eq!(b.driver.counts().buffered, 0);
    tokio::join!(a.shutdown(), b.shutdown());
}

#[tokio::test]
async fn i8_direction_unknown_id_wrong_pin_and_closed_pairing_deliver_no_bytes() {
    let a = Node::new(Role::Both);
    let mut b = Node::new(Role::Both);
    let c = Node::new(Role::Both);
    a.pin(b.id, Role::DialOnly).await;
    b.pin(c.id, Role::Both).await;
    assert!(matches!(a.connect(&b).await, Err(Error::Direction)));
    assert!(matches!(b.connect(&a).await, Err(Error::UnknownPeer)));
    a.pin(c.id, Role::Both).await;
    let wrong = a.driver.dial(request(c.id, b.address().await)).await;
    assert!(wrong.result.is_err());
    assert!(b.incoming.try_recv().is_err());
    tokio::join!(a.shutdown(), b.shutdown(), c.shutdown());

    for (purpose, role) in [
        (Purpose::Pair, Role::Both),
        (Purpose::Link, Role::AcceptOnly),
    ] {
        let mut b = Node::new(Role::Both);
        let key = Identity::disposable();
        let f = factory();
        let client = f.bind(&key, None).await.unwrap();
        b.pin(key.peer(), role).await;
        assert!(dial_native(&client, &b, f.protocols.alpn(purpose)).await);
        timeout(Duration::from_secs(3), async {
            while b.driver.counts().refused == 0 {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(b.incoming.try_recv().is_err());
        assert_eq!(b.driver.counts().buffered, 0);
        client.close().await;
        b.shutdown().await;
    }
}

#[test]
fn i1_ordinary_link_registration_requires_a_known_peer_in_either_direction() {
    let known = Identity::disposable().peer();
    let unknown = Identity::disposable().peer();
    let protocols = protocols(Role::Both);
    let registration = Registration::new(Pairing::Closed, [(known, Role::Both)]).unwrap();
    for direction in [Direction::Dial, Direction::Accept] {
        let purpose = protocols
            .verify(protocols.alpn(Purpose::Link), direction)
            .unwrap();
        assert_eq!(registration.check(purpose, direction, known), Ok(()));
        assert_eq!(
            registration.check(purpose, direction, unknown),
            Err(Error::UnknownPeer)
        );
    }
}
