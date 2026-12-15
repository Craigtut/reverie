//! A phone's half of every link: it only views. One viewer per desktop grant
//! survives reconnects, so a pending operation can still be looked up after
//! the link comes back. A phone never serves an owner, agents or terminals.
use super::{Viewer, ViewerSession};
use crate::link::{DeviceKind, Machine};
use device_link::{Error, LinkContext, LinkReceiver, PairedNode, PairingId, Role};
use std::{collections::HashMap, sync::Arc};
use tokio::{sync::watch, task::JoinSet};

struct Peer {
    machine: uuid::Uuid,
    grant: LinkContext,
    viewer: Arc<Viewer>,
}

#[derive(Clone)]
pub struct PhoneSessions {
    peers: watch::Receiver<HashMap<PairingId, Peer>>,
    finished: watch::Receiver<bool>,
}

impl PhoneSessions {
    /// Run the returned service on the node's runtime. Shut the node down
    /// first, then wait for the service before releasing the runtime.
    pub fn bind(
        node: &PairedNode,
        mut links: LinkReceiver,
    ) -> (Self, impl Future<Output = ()> + Send + 'static) {
        let mut status = node.status();
        let (peers, current) = watch::channel(HashMap::<PairingId, Peer>::with_capacity(16));
        let (complete, finished) = watch::channel(false);
        let service = async move {
            let mut clean = true;
            let mut tasks = JoinSet::new();
            loop {
                let link = tokio::select! {
                    _ = peers.closed() => {
                        tasks.abort_all();
                        break;
                    },
                    Some(result) = tasks.join_next(), if !tasks.is_empty() => {
                        clean &= result.is_ok();
                        continue;
                    },
                    result = status.changed() => {
                        if result.is_err() { break; }
                        None
                    }
                    link = links.recv(), if tasks.len() < 32 => match link {
                        Some(link) => Some(link),
                        None => break,
                    }
                };
                // Connection loss keeps the viewer. Retirement discards it.
                peers.send_if_modified(|entries| {
                    let before = entries.len();
                    entries.retain(|_, peer| {
                        if peer.grant.retired() {
                            peer.viewer.clear_retired(&peer.grant);
                            false
                        } else {
                            true
                        }
                    });
                    entries.len() != before
                });
                let Some(link) = link else { continue };
                let context = link.context();
                let Ok(remote) = Machine::remote(&link) else {
                    context.disconnect();
                    continue;
                };
                if link.local_role() != Role::Viewer || remote.kind != DeviceKind::Desktop {
                    context.disconnect();
                    continue;
                }
                let id = context.pairing();
                let viewer = peers
                    .borrow()
                    .get(&id)
                    .map(|p| p.viewer.clone())
                    .unwrap_or_else(|| Viewer::new(id, context.peer()));
                let entry = Peer {
                    machine: remote.id,
                    grant: context.clone(),
                    viewer: viewer.clone(),
                };
                let mut live = false;
                peers.send_if_modified(|entries| {
                    live = context.try_reserve(|| entries.insert(id, entry)).is_ok();
                    live
                });
                if !live {
                    continue;
                }
                let link = Arc::new(link);
                tasks.spawn(async move {
                    let session = viewer.connect(link)?;
                    session.run_phone().await
                });
            }
            while let Some(result) = tasks.join_next().await {
                clean &= result.is_ok();
            }
            if clean {
                complete.send_replace(true);
            }
        };
        (
            Self {
                peers: current,
                finished,
            },
            service,
        )
    }

    /// Only a positive acknowledgement after draining every worker confirms exit.
    pub async fn wait_stopped(&self) -> Result<(), Error> {
        let mut finished = self.finished.clone();
        finished
            .wait_for(|done| *done)
            .await
            .map_err(|_| Error::Cleanup)?;
        Ok(())
    }

    pub fn viewer(&self, id: PairingId) -> Option<Arc<Viewer>> {
        let peers = self.peers.borrow();
        let peer = peers.get(&id)?;
        (!peer.grant.retired()).then(|| peer.viewer.clone())
    }

    pub fn command(&self, command: crate::Command) -> Result<(), &'static str> {
        let viewer = self
            .peers
            .borrow()
            .values()
            .find(|p| p.machine == command.owner && !p.grant.retired())
            .map(|p| p.viewer.clone())
            .ok_or("Device connection changed.")?;
        viewer.enqueue(command)
    }

    /// The app is going to the background: drop unsent actions and offers.
    pub fn suspend(&self) {
        let viewers = self
            .peers
            .borrow()
            .values()
            .map(|p| p.viewer.clone())
            .collect::<Vec<_>>();
        for viewer in viewers {
            viewer.suspend();
        }
    }

    /// Access is fenced by the node immediately. Wait until the viewer for
    /// the grant has been cleared too.
    pub async fn wait_removed(&self, id: PairingId) -> bool {
        let mut current = self.peers.clone();
        current
            .wait_for(|entries| !entries.contains_key(&id))
            .await
            .is_ok()
    }

    pub fn session(&self, id: PairingId) -> Option<Arc<ViewerSession>> {
        self.viewer(id)?.session()
    }
}
