//! A viewer only knows projected records and the scoped peer protocol.
//! No workspace repository, Tauri, PTY, or local supervision dependencies.
pub mod agents;
mod control;
mod policy;
pub use policy::{LaunchPolicy, PermissionMode, SandboxMode};
pub mod ssh;
pub mod terminal;
mod viewer;
pub mod wire;
pub use control::*;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant, SystemTime};
use uuid::Uuid;

/// Local deadline for short-lived user actions. A monotonic clock can pause
/// during sleep. A wall clock change must never extend the authorization.
pub struct Deadline {
    monotonic: Instant,
    wall: SystemTime,
    limit: Duration,
}
impl Deadline {
    pub fn after(limit: Duration) -> Self {
        Self {
            monotonic: Instant::now(),
            wall: SystemTime::now(),
            limit,
        }
    }

    pub fn expired(&self) -> bool {
        self.monotonic.elapsed() >= self.limit
            || self.wall.elapsed().map_or(true, |age| age >= self.limit)
    }
}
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
    pub launch_policy: LaunchPolicy,
    pub id: Uuid,
    pub project_id: Option<Uuid>,
    pub title: String,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Session {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_policy_override: Option<LaunchPolicy>,
    pub id: Uuid,
    pub topic_id: Uuid,
    pub title: String,
    pub agent: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    pub custom_title: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub working_since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resting_since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_viewed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flagged_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_aside_at: Option<String>,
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
