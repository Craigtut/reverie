//! Peer protocol for session messaging. A registration is an opaque handle.
//! No helper credentials, local session IDs or agent-supplied RPCs cross it.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub token: Uuid,
    pub agent: String,
    pub project: Option<String>,
    pub topic: String,
    pub title: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exchange {
    pub epoch: Uuid,
    pub receiver: Option<Uuid>,
    pub directory: Option<Vec<Registration>>,
    pub received: u64,
    // A closed route still consumes the index, but cannot confirm delivery.
    pub reply_stored: bool,
    pub next: Option<(u64, Event)>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Event {
    Invite {
        from: Uuid,
        to: Uuid,
        offer: Uuid,
        reason: String,
        expires: String,
    },
    Decision {
        offer: Uuid,
        accepted: Option<Uuid>,
    },
    // The accepting device orders messages. A submitter receives a commit
    // for its own text or a message authored by the accepting device.
    Submit {
        channel: Uuid,
        id: Uuid,
        body: String,
    },
    Commit {
        channel: Uuid,
        id: Uuid,
    },
    Message {
        channel: Uuid,
        body: String,
    },
    Close {
        channel: Uuid,
    },
    Cancelled,
}
