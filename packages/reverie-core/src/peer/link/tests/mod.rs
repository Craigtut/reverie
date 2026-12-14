use super::*;
use device_link::{
    Config, Discovery, Identity, Link, LinkReceiver, List, Network, Outcome, PairedNode, Phase,
    ReleaseChannel, StoreError, TrustStore,
};
use reverie_peer::link::{DeviceKind, Machine};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{runtime::Handle, time::timeout};
use uuid::Uuid;

#[derive(Default)]
struct Store(Mutex<List>);
impl TrustStore for Store {
    fn load(&self) -> Result<List, StoreError> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn commit(&self, revision: u64, next: &List, permit: device_link::CommitPermit<'_>) -> Outcome {
        let mut stored = self.0.lock().unwrap();
        if stored.revision != revision {
            return Outcome::Failed;
        }
        permit.write(|| {
            *stored = next.clone();
            Outcome::Committed
        })
    }
}

struct Node {
    node: PairedNode,
    machine: Machine,
    links: LinkReceiver,
}
impl Node {
    async fn new(kind: DeviceKind) -> Self {
        let machine = Machine {
            id: Uuid::new_v4(),
            kind,
        };
        let cfg = Config {
            app: "reverie".into(),
            channel: ReleaseChannel::Development,
            identity: Identity::disposable().unwrap(),
            network: Network::Loopback,
            discovery: Discovery::Off,
            store: Arc::new(Store::default()),
            enrollment: machine.enrollment("Fixture".into()),
            preface: machine.preface_bytes(),
            validators: Arc::new(machine),
        };
        let (node, links) = PairedNode::start(&Handle::current(), cfg).await.unwrap();
        Self {
            node,
            machine,
            links,
        }
    }
    async fn review(&self) -> device_link::Review {
        let mut status = self.node.status();
        while status.snapshot().attempt.phase != Phase::Reviewing {
            status.changed().await.unwrap();
        }
        self.node.review().await.unwrap()
    }
}
async fn pair(kind: DeviceKind) -> (Node, Node, Link, Link) {
    timeout(Duration::from_secs(12), async {
        let mut a = Node::new(kind).await;
        let mut b = Node::new(DeviceKind::Desktop).await;
        let invitation = b.node.host().await.unwrap();
        invitation
            .display(|text| a.node.join(text))
            .unwrap()
            .await
            .unwrap();
        drop(invitation);
        let (left, right) = tokio::join!(a.review(), b.review());
        assert!(left.number == right.number);
        a.node.approve(left).await.unwrap();
        b.node.approve(right).await.unwrap();
        let (x, y) = tokio::join!(a.links.recv(), b.links.recv());
        let (x, y) = (x.unwrap(), y.unwrap());
        assert!(x.id() == y.id());
        assert!(Machine::remote(&x).unwrap() == b.machine);
        assert!(Machine::remote(&y).unwrap() == a.machine);
        (a, b, x, y)
    })
    .await
    .expect("pairing deadline")
}

#[tokio::test]
async fn i6_queue_orders_removal_and_acceptance_in_both_directions() {
    let (a, b, _left, right) = pair(DeviceKind::Desktop).await;
    let context = right.context();
    let (tx, mut rx) = Handoff::bounded(context.clone(), 2);
    let (paused, checked) = tokio::sync::oneshot::channel();
    let (resume, wait) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        tx.accept(1).unwrap();
        paused.send(()).unwrap();
        wait.await.unwrap();
        tx.accept(2)
    });
    checked.await.unwrap();
    let result = b.node.remove(context.pairing()).await.unwrap();
    assert_eq!(result.durable, Outcome::Committed);
    resume.send(()).unwrap();
    assert!(task.await.unwrap().is_err());
    assert_eq!(rx.recv().await, Some(1));
    assert_eq!(rx.recv().await, None);
    a.node.shutdown().await.unwrap();
    b.node.shutdown().await.unwrap();
}
mod agents;
mod control;
mod decision;
mod terminal;
