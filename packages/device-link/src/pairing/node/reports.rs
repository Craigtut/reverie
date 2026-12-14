//! After admission the private negotiation stream carries only route reports.
//! Each active link gets one bounded reader and one coalescing writer.
use crate::{
    Link, LinkContext, Network,
    driver::{Error, Result, frame::Stream, gate::Epoch, policy::Direction, supervisor::Binding},
    wire::routes,
};
use std::{net::SocketAddr, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
    time::sleep,
};

pub(super) struct Report {
    pub epoch: Epoch,
    pub context: LinkContext,
    pub routes: Vec<SocketAddr>,
}

pub(super) struct Reports {
    network: watch::Sender<Epoch>,
    workers: JoinSet<()>,
    send: mpsc::Sender<Report>,
    inbox: mpsc::Receiver<Report>,
}

impl Reports {
    pub fn new() -> Self {
        let (send, inbox) = mpsc::channel(16);
        Self {
            network: watch::channel(Epoch::default()).0,
            workers: JoinSet::new(),
            send,
            inbox,
        }
    }
    pub fn network_changed(&self) {
        self.network.send_replace(Epoch::default());
    }
    pub fn current(&self, epoch: &Epoch) -> bool {
        self.network.borrow().same(epoch)
    }
    pub fn start(
        &mut self,
        link: &mut Link,
        network: Network,
        mut local: watch::Receiver<Option<Binding>>,
    ) -> Result<()> {
        if self.workers.len() >= 32 {
            return Err(Error::Deferred);
        }
        let Stream {
            mut reader,
            mut writer,
        } = link.control.take().ok_or(Error::Protocol)?;
        let ctx = link.context();
        let id = link.id();
        let tx = self.send.clone();
        let epoch = self.network.subscribe();
        let send = link.send.clone();
        let receive = link.receive.clone();
        let listens = link.local_role().permits(Direction::Accept);
        let remote_listens = link.remote_role().permits(Direction::Accept);
        self.workers.spawn(async move {
            let outgoing = async {
                if !listens {
                    return;
                }
                loop {
                    let addresses = local
                        .borrow_and_update()
                        .as_ref()
                        .map(|b| b.routes.clone())
                        .unwrap_or_default();
                    let Ok(message) = routes::report(&send, id, &addresses, network) else {
                        return;
                    };
                    if writer.write(&message).await.is_err() || local.changed().await.is_err() {
                        return;
                    }
                    sleep(Duration::from_millis(250)).await;
                }
            };
            let incoming = async {
                if !remote_listens {
                    return;
                }
                while let Ok((frame, Some(epoch))) =
                    reader.read_in(routes::FRAME, Some(epoch.clone())).await
                {
                    let Ok(addresses) = routes::parse(frame.bytes(), &receive, id, network) else {
                        return;
                    };
                    if tx
                        .send(Report {
                            epoch,
                            context: ctx.clone(),
                            routes: addresses,
                        })
                        .await
                        .is_err()
                    {
                        return;
                    }
                    sleep(Duration::from_millis(250)).await;
                }
            };
            tokio::select! {
                _=ctx.closed()=>{},
                _=async {tokio::join!(incoming,outgoing);}=>{}
            }
        });
        Ok(())
    }
    pub async fn next(&mut self) -> Result<Report> {
        loop {
            tokio::select! {
                item=self.inbox.recv()=>return item.ok_or(Error::Offline),
                result=self.workers.join_next(),if !self.workers.is_empty()=>{
                    result.unwrap().map_err(|_|Error::Cleanup)?;
                }
            }
        }
    }
    pub async fn shutdown(&mut self) -> bool {
        self.workers.abort_all();
        let mut ok = true;
        while let Some(result) = self.workers.join_next().await {
            if result.is_err_and(|e| !e.is_cancelled()) {
                ok = false;
            }
        }
        ok
    }
}

#[cfg(test)]
#[tokio::test]
async fn i5_i14_admitted_viewer_replaces_and_withdraws_addresses_over_one_link() {
    use crate::{
        Role,
        pairing::tests::{admit, paired},
    };
    let (a, mut b, grant) = paired((Role::Viewer, Role::Both)).await;
    let (x, y) = admit(&a, &mut b).await;
    let (mut x, mut y) = (x.unwrap(), y.unwrap());
    let binding = |routes| {
        Some(Binding {
            generation: 1,
            routes,
        })
    };
    let first = "127.0.0.1:40123".parse().unwrap();
    let next = "127.0.0.1:40124".parse().unwrap();
    let (changes, local) = watch::channel(binding(vec![first]));
    let (_other, remote) = watch::channel(binding(vec![]));
    let (mut sender, mut receiver) = (Reports::new(), Reports::new());
    sender.start(&mut x, Network::Loopback, local).unwrap();
    receiver.start(&mut y, Network::Loopback, remote).unwrap();
    for (index, expected) in [vec![first], vec![next, first], vec![next], vec![]]
        .into_iter()
        .enumerate()
    {
        if index > 0 {
            changes.send_replace(binding(expected.clone()));
        }
        let report = tokio::time::timeout(Duration::from_secs(2), receiver.next())
            .await
            .unwrap()
            .unwrap();
        assert!(report.context.pairing() == grant && report.context.connection() == x.id());
        assert_eq!(report.routes, expected);
        assert!(receiver.current(&report.epoch));
        receiver.network_changed();
        assert!(!receiver.current(&report.epoch));
    }
    assert!(sender.shutdown().await && receiver.shutdown().await);
    drop((x, y));
    tokio::join!(a.close(), b.close());
}
