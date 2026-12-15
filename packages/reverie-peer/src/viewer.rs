//! A connection may disappear while its device and pending receipt survive.
mod outbox;
use crate::{Receipt, Workspace};
use outbox::Outbox;
use serde::Serialize;

#[derive(Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Viewing {
    pub phase: Phase,
    pub error: Option<&'static str>,
    pub workspace: Option<Workspace>,
    pub operation: Option<Receipt>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    #[default]
    Offline,
    Connecting,
    Online,
    Blocked,
    Incompatible,
}

mod devices;
mod driver;
mod phone;
pub use devices::Devices;
pub use driver::{Viewer, ViewerSession};
pub use phone::PhoneSessions;
mod terminal;
pub use terminal::{Frames, HistoryClient, Input};
