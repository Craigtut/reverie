//! The owner's scoped offers and the only actions a viewer can submit.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_PROMPT_BYTES: usize = 8192;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Control {
    pub connection: Uuid,
    pub targets: Vec<Target>,
    pub runs: Vec<Run>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    pub topic_id: Uuid,
    pub agent: String,
    pub policy_revision: String,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Run {
    pub session_id: Uuid,
    pub terminal_id: Uuid,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Command {
    pub owner: Uuid,
    pub connection: Uuid,
    pub operation_id: Uuid,
    pub action: Action,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
    Create {
        project_id: Uuid,
        topic_id: Uuid,
        agent: String,
        policy_revision: String,
        prompt: String,
    },
    Stop {
        session_id: Uuid,
        terminal_id: Uuid,
    },
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Receipt {
    pub operation_id: Uuid,
    pub status: Status,
    pub session_id: Option<Uuid>,
    pub terminal_id: Option<Uuid>,
    pub message: Option<String>,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Status {
    Pending,
    Started,
    StartFailed,
    Stopped,
    StopFailed,
    Rejected,
    Unknown,
}
