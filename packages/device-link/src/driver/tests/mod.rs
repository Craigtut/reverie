use std::{
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    sync::Arc,
    time::Duration,
};

use tokio::{
    runtime::Handle,
    sync::mpsc,
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use super::{
    Error, Result,
    factory::{Factory, GROUP, Identity},
    gate::Revoker,
    policy::{Channel, Direction, Network, Pairing, Protocols, Purpose, Registration, Role},
    screen::Dial,
    session::{Candidate, Live},
    supervisor::Driver,
};
use crate::{ConnectionId, IdentityError, IdentitySource, PairingId, PeerId};

struct Source(Identity);

impl IdentitySource for Source {
    fn load_into(&self, destination: &mut [u8; 32]) -> std::result::Result<(), IdentityError> {
        destination.copy_from_slice(self.0.seed().as_ref());
        Ok(())
    }
}

struct Node {
    id: PeerId,
    driver: Driver,
    incoming: mpsc::Receiver<Candidate>,
}

fn protocols(role: Role) -> Protocols {
    Protocols::new("example", Channel::Development, role).unwrap()
}

fn factory() -> Factory {
    Factory {
        protocols: protocols(Role::Both),
        network: Network::Loopback,
        group: GROUP,
        port: 0,
        tickets: 0,
    }
}

fn request(peer: PeerId, address: SocketAddr) -> Dial {
    Dial {
        id: 42,
        peer,
        purpose: Purpose::Link,
        address,
        cancelled: CancellationToken::new(),
    }
}

impl Node {
    fn new(role: Role) -> Self {
        let key = Identity::disposable();
        let id = key.peer();
        let (driver, incoming) = Driver::start(
            &Handle::current(),
            Arc::new(Source(key)),
            id,
            protocols(role),
            Network::Loopback,
        );
        Self {
            id,
            driver,
            incoming,
        }
    }

    async fn address(&self) -> SocketAddr {
        timeout(Duration::from_secs(3), async {
            loop {
                if let Some(binding) = self.driver.binding()
                    && let Some(addr) = binding.routes.first()
                {
                    return *addr;
                }
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("missing bound address")
    }

    async fn pin(&self, peer: PeerId, role: Role) {
        self.driver
            .configure(Registration::new(Pairing::Closed, [(peer, role)]).unwrap())
            .await
            .unwrap();
    }

    async fn connect(&self, other: &Node) -> Result<Candidate> {
        let result = self
            .driver
            .dial(request(other.id, other.address().await))
            .await;
        assert_eq!(result.id, 42);
        result.result
    }

    async fn next(&mut self) -> Candidate {
        timeout(Duration::from_secs(5), self.incoming.recv())
            .await
            .unwrap()
            .unwrap()
    }

    async fn shutdown(mut self) {
        timeout(Duration::from_secs(10), self.driver.shutdown())
            .await
            .unwrap()
            .unwrap();
        assert!(self.driver.binding().is_none());
        let counts = self.driver.counts();
        assert_eq!(counts.unadmitted + counts.draining + counts.active, 0);
    }
}

async fn nodes() -> (Node, Node) {
    let a = Node::new(Role::Both);
    let b = Node::new(Role::Both);
    a.pin(b.id, Role::Both).await;
    b.pin(a.id, Role::Both).await;
    (a, b)
}

// Only this driver fixture stands in for pairing. It exercises the restricted
// control stream before selecting a test winner on each side.
async fn live(a: &Node, b: &mut Node) -> (Live, Live, Revoker, Revoker) {
    let addr = b.address().await;
    live_via(a, b, addr).await
}

async fn live_via(a: &Node, b: &mut Node, address: SocketAddr) -> (Live, Live, Revoker, Revoker) {
    let Candidate::Link(mut client) = a.driver.dial(request(b.id, address)).await.result.unwrap()
    else {
        panic!()
    };
    let Candidate::Link(mut server) = b.next().await else {
        panic!()
    };
    assert_eq!(client.peer, b.id);
    assert_eq!(server.peer, a.id);
    assert_eq!(client.direction, Direction::Dial);
    assert_eq!(server.direction, Direction::Accept);
    let pairing = PairingId([7; 16]);
    let id = ConnectionId([9; 16]);
    let first = Revoker::new(pairing);
    let second = Revoker::new(pairing);
    client.contend(&first, pairing, true).unwrap();
    server.contend(&second, pairing, true).unwrap();
    let mut left = client.control().await.unwrap();
    assert!(matches!(client.control().await, Err(Error::Protocol)));
    left.writer.write(b"control").await.unwrap();
    let mut right = server.control().await.unwrap();
    assert_eq!(right.reader.read(7).await.unwrap().bytes(), b"control");
    right.writer.write(b"ack").await.unwrap();
    assert_eq!(left.reader.read(3).await.unwrap().bytes(), b"ack");
    let x = client.export(b"probe", [1; 32]).await.unwrap();
    let y = server.export(b"probe", [1; 32]).await.unwrap();
    assert!(*x == *y);
    let out = client.admit(id).await.unwrap();
    let incoming = server.admit(id).await.unwrap();
    assert!(out.lease.connection() == id);
    (out, incoming, first, second)
}

#[tokio::test]
async fn i14_replacement_with_held_links_and_streams_reconnects() {
    let (a, mut b) = nodes().await;
    let addr = b.address().await;
    let gen_before = b.driver.binding().unwrap().generation;
    let (out, incoming, _ga, _gb) = live(&a, &mut b).await;
    let mut stream = out.stream(true, 2).await.unwrap();
    stream.writer.write(b"frame").await.unwrap();
    let mut received = incoming.stream(false, 2).await.unwrap();
    let frame = received.reader.read(5).await.unwrap();
    assert_eq!(frame.bytes(), b"frame");
    stream.writer.finish().await.unwrap();
    b.driver.replace().await.unwrap();
    assert_eq!(addr, b.address().await);
    assert!(b.driver.binding().unwrap().generation > gen_before);
    assert_eq!(b.driver.counts().buffered, 5);
    drop(frame);
    assert_eq!(b.driver.counts().buffered, 0);
    assert!(incoming.lease.try_reserve(|| ()).is_err());
    assert!(received.reader.read(5).await.is_err());
    let (_new, current, _x, _y) = live(&a, &mut b).await;
    assert_eq!(b.driver.replace().await, Err(Error::Deferred));
    current.lease.try_reserve(|| ()).unwrap();
    tokio::join!(a.shutdown(), b.shutdown());
    assert!(current.lease.try_reserve(|| ()).is_err());
    assert!(UdpSocket::bind(addr).is_ok());
}

#[tokio::test]
async fn i8_pairing_requires_local_interest_and_never_returns_a_link() {
    let a = Node::new(Role::DialOnly);
    let mut b = Node::new(Role::AcceptOnly);
    a.driver
        .configure(Registration::new(Pairing::Join(b.id), []).unwrap())
        .await
        .unwrap();
    b.driver
        .configure(Registration::new(Pairing::Host, []).unwrap())
        .await
        .unwrap();
    let mut dial = request(b.id, b.address().await);
    dial.purpose = Purpose::Pair;
    let Candidate::Pair(mut outgoing) = a.driver.dial(dial).await.result.unwrap() else {
        panic!()
    };
    let Candidate::Pair(mut incoming) = b.next().await else {
        panic!()
    };
    let mut tx = outgoing.control().await.unwrap();
    tx.writer.write(b"pair").await.unwrap();
    let mut rx = incoming.control().await.unwrap();
    assert_eq!(rx.reader.read(4).await.unwrap().bytes(), b"pair");
    assert!(matches!(a.connect(&b).await, Err(Error::UnknownPeer)));
    assert!(matches!(b.connect(&a).await, Err(Error::Direction)));
    tokio::join!(a.shutdown(), b.shutdown());
}

mod lifecycle;
mod refusal;
mod traffic;
