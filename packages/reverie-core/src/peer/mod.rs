//! Owner operations for an admitted device link.
mod launch;
pub mod link;
mod projection;
mod resume;
pub use launch::LaunchGrant;

use crate::WorkspaceSnapshot;
use reverie_peer::{Action, Control, Receipt, Viewing, terminal::TerminalAction};
use serde::Serialize;
use uuid::Uuid;

pub trait Controller: Send + Sync {
    fn link_attach(
        &self,
        _request: link::Attach<'_>,
    ) -> Result<Box<dyn Terminal>, device_link::Error> {
        Err(device_link::Error::Policy)
    }

    fn describe(&self, connection: Uuid, snapshot: &WorkspaceSnapshot) -> Control;
    fn handle(&self, permit: Permit<'_>, operation: Uuid, action: Option<Action>) -> Receipt;
}

pub struct Permit<'a> {
    pub grant: Uuid,
    pub viewer: Uuid,
    context: &'a device_link::LinkContext,
}

impl Permit<'_> {
    /// Reserve under the same short barrier as removal. Keep blocking work
    /// and lifecycle locks outside this callback.
    pub fn reserve<T>(&self, write: impl FnOnce() -> T) -> Option<T> {
        link::commit(self.context, write)
    }
}

pub trait Terminal: Send {
    fn link_accept(
        &mut self,
        generation: u32,
        action: TerminalAction,
        queue: &link::TerminalPermit<'_>,
    ) -> Result<link::HostReply, device_link::Error>;
    fn drain(&mut self) -> anyhow::Result<Vec<Vec<u8>>>;
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Devices {
    pub local_name: String,
    devices: Vec<Device>,
    pub error: Option<&'static str>,
}
impl Devices {
    pub fn empty(local_name: String, error: Option<&'static str>) -> Self {
        Self {
            local_name,
            devices: vec![],
            error,
        }
    }
}
#[derive(Serialize)]
struct Device {
    id: Uuid,
    name: String,
    #[serde(flatten)]
    view: Viewing,
}
