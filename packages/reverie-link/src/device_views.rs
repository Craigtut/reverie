//! The same paired workspaces in every main window. Roles only affect
//! which live viewer a runtime can supply. The roster owns visibility.
use crate::previews::{Preview, PreviewCache};
use device_link::{PairedNode, PairingId};
use reverie_peer::{Devices, Viewer};
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use uuid::Uuid;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerSnapshot {
    viewer_epoch: u32,
    #[serde(flatten)]
    devices: Devices,
    previews: HashMap<Uuid, Preview>,
    checking: bool,
    discovering: bool,
    link_stopped: bool,
    load_failed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reset_token: Option<Uuid>,
}

impl PeerSnapshot {
    pub fn startup(
        viewer_epoch: u32,
        name: String,
        checking: bool,
        failure: Option<(&'static str, Option<Uuid>)>,
    ) -> Self {
        Self {
            viewer_epoch,
            devices: Devices::empty(name, failure.map(|(message, _)| message)),
            checking,
            previews: HashMap::new(),
            discovering: false,
            link_stopped: false,
            load_failed: failure.is_some(),
            reset_token: failure.and_then(|(_, token)| token),
        }
    }
}

pub(crate) struct DeviceViews(Arc<Mutex<PreviewCache>>);

impl DeviceViews {
    pub fn new(cache: PreviewCache) -> Self {
        Self(Arc::new(Mutex::new(cache)))
    }

    // Called on a blocking worker. Take the roster under the lock shared
    // with removal so that an older poll can't recreate a forgotten file.
    pub fn snapshot(
        &self,
        node: &PairedNode,
        viewer_epoch: u32,
        name: String,
        viewer: impl Fn(PairingId) -> Option<Arc<Viewer>>,
    ) -> PeerSnapshot {
        let mut cache = self.0.lock().ok();
        let status = node.status();
        if status.stopped() {
            let mut stopped = PeerSnapshot::startup(
                viewer_epoch,
                name,
                false,
                Some((
                    "Device links stopped. Close and reopen Reverie to reconnect.",
                    None,
                )),
            );
            stopped.link_stopped = true;
            return stopped;
        }
        let snapshot = status.snapshot();
        let devices = Devices::list(name, &snapshot, viewer);
        let previews = cache
            .as_mut()
            .map(|c| c.refresh(devices.views()))
            .unwrap_or_default();
        PeerSnapshot {
            viewer_epoch,
            devices,
            previews,
            checking: false,
            discovering: snapshot.discovering,
            link_stopped: false,
            load_failed: false,
            reset_token: None,
        }
    }

    pub async fn forget(&self, pairing: Uuid) -> bool {
        let cache = self.0.clone();
        tokio::task::spawn_blocking(move || {
            cache.lock().is_ok_and(|mut c| c.forget(pairing).is_ok())
        })
        .await
        .unwrap_or(false)
    }
}
