//! Storage contract for the session mailbox. Message IDs also serve as
//! opaque page cursors. The store resolves them within a recipient's view.
use crate::{
    ConnectionId, ConnectionMessage, ConnectionPolicy, MessageId,
    domain::{FocusId, SessionId},
    repository::RepoResult,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Collaboration {
    pub policy: Option<ConnectionPolicy>,
    pub topics: HashMap<FocusId, ConnectionPolicy>,
}

impl Collaboration {
    // Older versions allowed narrower scopes. Never expand those permissions
    // or start automatic turns until the user opts into workspace messaging.
    pub(crate) fn workspace_messaging(self) -> Self {
        let workspace = ConnectionPolicy::AutoAllowWorkspace;
        let enabled = self.policy == Some(workspace)
            && self.topics.values().all(|policy| *policy == workspace);
        Self {
            policy: Some(if enabled {
                workspace
            } else {
                ConnectionPolicy::Off
            }),
            topics: HashMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Pending,
    Stored,
    Denied,
    Expired,
    Unavailable,
    Uncertain,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Submission {
    pub id: Uuid,
    pub sender: SessionId,
    pub conversation: ConnectionId,
    pub key: Option<String>,
    pub digest: String,
    pub state: Delivery,
    pub message: Option<MessageId>,
    pub reply_to: Option<MessageId>,
    pub queued_text: Option<String>,
}

pub const PAGE: usize = 32;

#[derive(Clone, Copy)]
pub enum View {
    Unread(SessionId, Option<ConnectionId>),
    History(ConnectionId),
}

/// A run is a one-way fingerprint of a live registration, never its credential.
#[derive(Clone, Debug)]
pub struct WakeTicket {
    pub run: String,
    pub attempt: Option<Uuid>,
    pub started_ms: Option<i64>,
    pub confirmed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pause {
    Interrupted,
    Approval,
}

pub trait MailboxRepository: Send + Sync {
    fn wake_ticket(&self, id: MessageId) -> RepoResult<Option<WakeTicket>>;
    fn pending_wakes(
        &self,
        run: &str,
        after: Option<MessageId>,
    ) -> RepoResult<Vec<ConnectionMessage>>;
    fn wake_attempts(&self, run: &str, since_ms: i64) -> RepoResult<Vec<i64>>;
    /// Reserve the entire batch before crossing the harness boundary. If the
    /// process dies here, a missing confirmation must not allow a second start.
    fn claim_wake(&self, run: &str, ids: &[MessageId], attempt: Uuid, ms: i64) -> RepoResult<bool>;
    fn confirm_wake(&self, run: &str, attempt: Uuid) -> RepoResult<()>;
    fn wake_pause(&self, run: &str) -> RepoResult<Option<Pause>>;
    fn set_wake_pause(&self, run: &str, reason: Option<Pause>) -> RepoResult<()>;
    fn collaboration(&self) -> RepoResult<Collaboration>;
    fn save_collaboration(&self, settings: &Collaboration) -> RepoResult<()>;
    fn message(&self, id: MessageId) -> RepoResult<Option<ConnectionMessage>>;
    fn page(&self, view: View, after: Option<MessageId>) -> RepoResult<Vec<ConnectionMessage>>;
    fn unread_by_conversation(&self, recipient: SessionId) -> RepoResult<Vec<(ConnectionId, u64)>>;
    fn submission(&self, sender: SessionId, lookup: &str) -> RepoResult<Option<Submission>>;
    fn pending_submissions(&self) -> RepoResult<Vec<Submission>>;
    fn recent_submissions(&self, sender: SessionId) -> RepoResult<Vec<Submission>>;
    fn save_submission(&self, item: &Submission) -> RepoResult<()>;
    /// Allocate the next position and commit a local send, its receipt
    /// and the acknowledgement of any reply target in one transaction.
    fn commit_local(
        &self,
        message: &ConnectionMessage,
        receipt: Option<&Submission>,
        wake_run: Option<&str>,
    ) -> RepoResult<()>;
}
