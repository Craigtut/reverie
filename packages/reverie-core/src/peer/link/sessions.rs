//! One owner for the lifetime of a desktop node. Each grant keeps its
//! own viewer across connection changes, including an outstanding lookup.
use super::{
    super::{Device, Devices},
    Owner,
};
use device_link::{Error, LinkContext, LinkReceiver, PairedNode, PairingId};
use reverie_peer::{
    Command, Phase, Viewer,
    link::{DeviceKind, Machine},
};
use std::{collections::HashMap, sync::Arc};
use tokio::{sync::watch, task::JoinSet};
use uuid::Uuid;

struct Peer {
    machine: Uuid,
    grant: LinkContext,
    viewer: Option<Arc<Viewer>>,
}

#[derive(Clone)]
pub struct DesktopSessions {
    peers: watch::Receiver<HashMap<PairingId, Peer>>,
    finished: watch::Receiver<bool>,
}

impl DesktopSessions {
    /// Run the returned service on the node's runtime. Shut the node down
    /// first, then join the service before releasing the runtime.
    pub fn bind(
        node: &PairedNode,
        owner: Arc<Owner>,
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
                        // A link going offline is normal. A lost worker is not.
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
                // Connection loss alone must preserve the outbox. Retirement
                // is permanent even when the removal could not be saved.
                let retired = peers
                    .borrow()
                    .iter()
                    .filter(|(_, peer)| peer.grant.retired())
                    .map(|(id, peer)| (*id, peer.machine, peer.grant.clone(), peer.viewer.clone()))
                    .collect::<Vec<_>>();
                if !retired.is_empty() {
                    let owner = owner.clone();
                    let Ok(cleaned) = tokio::task::spawn_blocking(move || {
                        for (id, machine, grant, viewer) in &retired {
                            if let Some(viewer) = viewer {
                                viewer.clear_retired(grant);
                            }
                            owner.removed(*machine, *id);
                        }
                        retired
                    })
                    .await
                    else {
                        clean = false;
                        tasks.abort_all();
                        break;
                    };
                    peers.send_modify(|entries| {
                        for (id, ..) in cleaned {
                            entries.remove(&id);
                        }
                    });
                }
                let Some(link) = link else { continue };
                let context = link.context();
                let Ok((remote, name)) = Machine::approved(context.binding()) else {
                    continue;
                };
                if link.remote_role() != remote.kind.role() || remote.id == owner.id {
                    continue;
                }
                let id = context.pairing();
                let viewer = (remote.kind == DeviceKind::Desktop).then(|| {
                    peers
                        .borrow()
                        .get(&id)
                        .and_then(|p| p.viewer.clone())
                        .unwrap_or_else(|| Viewer::new(id, context.peer()))
                });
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
                if live {
                    tasks.spawn(owner.clone().serve(Arc::new(link), viewer, name.to_owned()));
                }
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

    /// Channel closure alone can mean the service was aborted. Only a
    /// positive acknowledgement after draining every worker confirms exit.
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
        if peer.grant.retired() {
            return None;
        }
        peer.viewer.clone()
    }

    /// Selection and read markers belong to the grant. The projection
    /// keeps the owner's separate machine ID for remote commands.
    pub fn devices(&self, local_name: String, snapshot: &device_link::Snapshot) -> Devices {
        let mut devices = Devices::empty(local_name, None);
        for grant in snapshot.trust.grants.iter() {
            let Ok((machine, name)) = Machine::approved(&grant.binding) else {
                continue;
            };
            if machine.kind != DeviceKind::Desktop {
                continue;
            }
            let mut view = self
                .viewer(grant.pairing)
                .map(|v| v.view())
                .unwrap_or_default();
            if grant.suspended
                || snapshot.version_mismatch(grant.pairing)
                || !snapshot.is_connected(grant.pairing)
            {
                view.workspace = None;
                (view.phase, view.error) = if grant.suspended {
                    (
                        Phase::Blocked,
                        Some("Device access is suspended. Check Devices in Settings."),
                    )
                } else if snapshot.version_mismatch(grant.pairing) {
                    (
                        Phase::Incompatible,
                        Some("Update both devices to the same version."),
                    )
                } else {
                    (Phase::Offline, None)
                };
            }
            devices.devices.push(Device {
                id: Uuid::from_bytes(*grant.pairing.as_bytes()),
                name: name.to_owned(),
                view,
            });
        }
        devices
    }

    pub fn command(&self, command: Command) -> Result<(), &'static str> {
        let viewer = self
            .peers
            .borrow()
            .values()
            .find(|p| p.machine == command.owner && !p.grant.retired())
            .and_then(|p| p.viewer.clone())
            .ok_or("Device connection changed.")?;
        viewer.enqueue(command)
    }

    pub fn suspend(&self) {
        let viewers = self
            .peers
            .borrow()
            .values()
            .filter_map(|p| p.viewer.clone())
            .collect::<Vec<_>>();
        for viewer in viewers {
            viewer.suspend();
        }
    }

    pub fn display_name(&self, id: PairingId) -> Option<String> {
        let peers = self.peers.borrow();
        let peer = peers.get(&id)?;
        if peer.grant.retired() {
            return None;
        }
        Some(Machine::approved(peer.grant.binding()).ok()?.1.to_owned())
    }

    /// Access is fenced by the node immediately. Wait separately until
    /// the matching viewer and agent routes have been cleared.
    pub async fn wait_removed(&self, id: PairingId) -> bool {
        let mut current = self.peers.clone();
        let cleared = current.wait_for(|entries| !entries.contains_key(&id)).await;
        cleared.is_ok()
    }

    /// Wait for a change to the grant registry. A viewer has its own status
    /// stream for projections, receipts and connection loss.
    pub async fn changed(&mut self) -> bool {
        self.peers.changed().await.is_ok()
    }
}
