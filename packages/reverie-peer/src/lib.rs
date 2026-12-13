//! A viewer only knows projected records and the scoped peer protocol.
//! No workspace repository, Tauri, PTY, or local supervision dependencies.
pub mod agents;
mod control;
pub mod ssh;
pub mod terminal;
mod viewer;
pub mod wire;
pub use control::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
pub use viewer::{Outbox, Phase, Viewing};

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Project {
    pub id: Uuid,
    pub name: String,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Topic {
    pub id: Uuid,
    pub project_id: Option<Uuid>,
    pub title: String,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Session {
    pub id: Uuid,
    pub topic_id: Uuid,
    pub title: String,
    pub agent: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub machine_id: Uuid,
    pub projects: Vec<Project>,
    pub topics: Vec<Topic>,
    pub sessions: Vec<Session>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control: Option<Control>,
}

#[derive(Copy, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Installation {
    Mac,
    MacDev,
    Windows,
    WindowsDev,
}
