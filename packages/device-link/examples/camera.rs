//! Run with `cargo run -p device-link --example camera`. Both disposable
//! nodes run locally on a private interface. The harness passes only the
//! invitation text between them and acts as the two users in this demo.
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use device_link::{
    Binding, Config, Discovery, Enrollment, Error, Identity, Join, Kind, Link, LinkReceiver, List,
    Network, Outcome, PairedNode, PeerId, Phase, Rejected, ReleaseChannel, Review, Role,
    StoreError, TrustStore, Validator,
};
use tokio::{runtime::Handle, time::timeout};

#[derive(Default)]
struct Memory(Mutex<List>);
impl TrustStore for Memory {
    fn load(&self) -> Result<List, StoreError> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn commit(&self, revision: u64, next: &List, permit: device_link::CommitPermit<'_>) -> Outcome {
        let mut list = self.0.lock().unwrap();
        if list.revision != revision {
            return Outcome::Failed;
        }
        permit.write(|| {
            *list = next.clone();
            Outcome::Committed
        })
    }
}

struct CheckDevice(Role);
impl Validator for CheckDevice {
    fn enroll(&self, peer: PeerId, profile: &Enrollment) -> Result<Binding, Rejected> {
        if profile.role != self.0 || profile.data != b"camera-demo/1" {
            return Err(Rejected::Policy);
        }
        Ok(Binding {
            unique: peer.as_bytes().to_vec(),
            data: profile.data.clone(),
        })
    }
    fn preface(&self, _: PeerId, approved: &Binding, input: &[u8]) -> Result<(), Rejected> {
        if approved.data == input {
            Ok(())
        } else {
            Err(Rejected::Policy)
        }
    }
}

fn config(role: Role) -> Result<Config, Error> {
    let (name, remote) = match role {
        Role::DialOnly => ("Camera", Role::AcceptOnly),
        Role::AcceptOnly => ("Receiver", Role::DialOnly),
        _ => return Err(Error::Policy),
    };
    Ok(Config {
        app: "camera.example".into(),
        channel: ReleaseChannel::Development,
        network: Network::Direct,
        discovery: Discovery::Off,
        identity: Identity::disposable()?,
        store: Arc::new(Memory::default()),
        enrollment: Enrollment {
            role,
            name: name.into(),
            data: b"camera-demo/1".to_vec(),
        },
        preface: b"camera-demo/1".to_vec(),
        validators: Arc::new(CheckDevice(remote)),
    })
}

async fn review(node: &PairedNode) -> Result<Review, Error> {
    let mut status = node.status();
    loop {
        match status.snapshot().attempt.phase {
            Phase::Reviewing => return node.review().await,
            Phase::Expired | Phase::Failed | Phase::Cancelled => return Err(Error::Cancelled),
            _ => {
                status.changed().await?;
            }
        }
    }
}

async fn receive(links: &mut LinkReceiver) -> Result<Link, Error> {
    links.recv().await.ok_or(Error::Offline)
}

async fn picture(camera: &Link, receiver: &Link) -> Result<(), Error> {
    let mut outgoing = camera.open(Kind::Control).await?;
    let mut incoming = receiver.accept().await?;
    assert_eq!(incoming.kind(), Kind::Control);
    outgoing
        .write(b"picture 1")
        .await
        .map_err(|_| Error::Offline)?;
    let picture = incoming.read(128).await?;
    assert_eq!(picture.bytes(), b"picture 1");
    incoming
        .write(b"received")
        .await
        .map_err(|_| Error::Offline)?;
    assert_eq!(outgoing.read(8).await?.bytes(), b"received");
    Ok(())
}

async fn demonstrate(
    camera: &PairedNode,
    receiver: &PairedNode,
    left: &mut LinkReceiver,
    right: &mut LinkReceiver,
) -> Result<(), Error> {
    let invitation = receiver.host().await?;
    let joined = invitation.display(|text| camera.join(text))?.await?;
    assert!(matches!(joined,Join::AttemptStarted(id) if id==invitation.attempt));
    drop(invitation);
    let (a, b) = tokio::try_join!(review(camera), review(receiver))?;
    assert!(a.number == b.number && a.peer == receiver.peer() && b.peer == camera.peer());
    assert_eq!(a.enrollment.name, "Receiver");
    assert_eq!(b.enrollment.name, "Camera");
    // Test users approve independently, after checking the exact displays.
    tokio::try_join!(camera.approve(a), receiver.approve(b))?;
    let (first, second) = tokio::try_join!(receive(left), receive(right))?;
    let previous = first.context();
    assert!(previous.connection() == second.context().connection());
    picture(&first, &second).await?;
    drop((first, second));
    previous.closed().await;
    let (first, second) = tokio::try_join!(receive(left), receive(right))?;
    let current = first.context();
    assert!(
        previous.connection() != current.connection() && previous.pairing() == current.pairing()
    );
    assert!(previous.try_reserve(|| ()).is_err());
    picture(&first, &second).await?;
    for node in [camera, receiver] {
        let removal = node.remove(current.pairing()).await?;
        assert_eq!(removal.durable, Outcome::Committed);
        removal.cleanup?;
    }
    assert!(current.try_reserve(|| ()).is_err());
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let runtime = Handle::current();
    let (camera, mut left) = PairedNode::start(&runtime, config(Role::DialOnly)?).await?;
    let (receiver, mut right) = PairedNode::start(&runtime, config(Role::AcceptOnly)?).await?;
    let result = timeout(
        Duration::from_secs(35),
        demonstrate(&camera, &receiver, &mut left, &mut right),
    )
    .await;
    let (a, b) = tokio::join!(camera.shutdown(), receiver.shutdown());
    a?;
    b?;
    result.map_err(|_| Error::Timeout)??;
    println!(
        "Paired, transferred a picture, reconnected, transferred again and removed on both devices."
    );
    Ok(())
}
