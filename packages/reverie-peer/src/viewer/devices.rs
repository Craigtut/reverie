//! The device list a window shows: one entry per saved desktop grant, with
//! its viewer's projection when the link is usable. Desktop and phone build
//! it the same way, so both windows read the same shape from `peer_state`.
use super::{Phase, Viewer, Viewing};
use crate::link::{DeviceKind, Machine};
use device_link::{PairingId, Snapshot};
use serde::Serialize;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Devices {
    pub local_name: String,
    devices: Vec<Device>,
    pub error: Option<&'static str>,
}

#[derive(Serialize)]
struct Device {
    id: Uuid,
    name: String,
    #[serde(rename = "retryScheduled")]
    retry_scheduled: bool,
    #[serde(flatten)]
    view: Viewing,
}

impl Devices {
    pub fn empty(local_name: String, error: Option<&'static str>) -> Self {
        Self {
            local_name,
            devices: vec![],
            error,
        }
    }

    /// Only the views admitted for this window, keyed by pairing, never machine.
    pub fn views(&self) -> impl Iterator<Item = (Uuid, &Viewing)> {
        self.devices.iter().map(|device| (device.id, &device.view))
    }

    /// Selection and read markers belong to the grant. The projection keeps
    /// the owner's separate machine ID for remote commands.
    pub fn list(
        local_name: String,
        snapshot: &Snapshot,
        viewer: impl Fn(PairingId) -> Option<Arc<Viewer>>,
    ) -> Self {
        let mut devices = Self::empty(local_name, None);
        for grant in snapshot.trust.grants.iter() {
            let Ok((machine, name)) = Machine::approved(&grant.binding) else {
                continue;
            };
            if machine.kind != DeviceKind::Desktop {
                continue;
            }
            let mut view = viewer(grant.pairing).map(|v| v.view()).unwrap_or_default();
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
                } else if snapshot.is_connecting(grant.pairing) {
                    (Phase::Connecting, None)
                } else {
                    (Phase::Offline, None)
                };
            } else if view.phase == Phase::Offline && view.error.is_none() {
                // Link accepted, still waiting for the first usable workspace.
                view.phase = Phase::Connecting;
            }
            devices.devices.push(Device {
                retry_scheduled: view.phase == Phase::Offline
                    && snapshot.retry_scheduled(grant.pairing),
                id: Uuid::from_bytes(*grant.pairing.as_bytes()),
                name: name.to_owned(),
                view,
            });
        }
        devices
    }
}
