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
    pub resumes: Vec<Resume>,
    pub approvals: Vec<Approval>,
    pub unavailable: Vec<Unavailable>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Unavailable {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topic_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<Uuid>,
    pub reason: String,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Resume {
    pub session_id: Uuid,
    pub revision: String,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Approval {
    pub session_id: Uuid,
    pub terminal_id: Uuid,
    pub request_id: String,
    pub tool_name: String,
    pub display_summary: String,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    pub topic_id: Uuid,
    pub agent: String,
    pub policy_revision: String,
    pub supports_initial_prompt: bool,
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
    CreateTopic {
        project_id: Uuid,
        title: String,
    },
    Create {
        project_id: Option<Uuid>,
        topic_id: Uuid,
        agent: String,
        policy_revision: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        launch_policy_override: Option<crate::LaunchPolicy>,
        prompt: String,
    },
    Resume {
        session_id: Uuid,
        revision: String,
    },
    Decide {
        session_id: Uuid,
        terminal_id: Uuid,
        request_id: String,
        allow: bool,
    },
    Edit {
        topic_id: Uuid,
        session_id: Uuid,
        change: SessionEdit,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topic_id: Option<Uuid>,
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
    Answered,
    Edited,
    TopicCreated,
    Stopped,
    StopFailed,
    Rejected,
    Unknown,
}

/// Stay within the projection's display limit so the owner and viewer see
/// the same title. The owner trims surrounding spaces before saving.
pub fn valid_topic_title(title: &str) -> bool {
    !title.trim().is_empty() && title.chars().count() <= 160 && !title.chars().any(char::is_control)
}

/// An archive of a running session is also a stop of one exact run.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum SessionEdit {
    Rename { title: String },
    FollowUp { marked: bool },
    SetAside,
    SetLaunchPolicy { policy: crate::LaunchPolicy },
    Archive { terminal_id: Option<Uuid> },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn topic_creation_allows_only_project_and_title() {
        let project = Uuid::new_v4();
        let mut request = json!({"kind":"createTopic", "projectId":project, "title":"Review"});
        assert!(matches!(
            serde_json::from_value::<Action>(request.clone()),
            Ok(Action::CreateTopic { project_id, title }) if project_id == project && title == "Review"
        ));
        request["topicId"] = json!(Uuid::new_v4());
        assert!(serde_json::from_value::<Action>(request).is_err());
        let topic = Uuid::new_v4();
        let receipt = Receipt {
            operation_id: Uuid::new_v4(),
            status: Status::TopicCreated,
            topic_id: Some(topic),
            session_id: None,
            terminal_id: None,
            message: None,
        };
        let reply = serde_json::to_value(receipt).unwrap();
        assert_eq!(reply["status"], "topicCreated");
        assert_eq!(reply["topicId"], json!(topic));
    }
}
