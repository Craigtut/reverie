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

pub trait MailboxRepository: Send + Sync {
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
    ) -> RepoResult<()>;
}
