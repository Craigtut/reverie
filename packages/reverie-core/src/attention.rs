//! Agent-raised attention: an agent "waving" at the user.
//!
//! A CLI's own lifecycle only surfaces the asks it models (a permission gate, a
//! question picker). An agent that wants a decision, a review or an answer in
//! the middle of a long autonomous run has no such gate: it asks inline and the
//! question scrolls away. Through the `attention` bridge tool the agent raises a
//! [`SessionAttention`] on its own session instead. The session then reads as
//! needing you (the amber tier) even while the agent keeps working, and the
//! notice router may send a system notification.
//!
//! The record is stored verbatim and never cleared by the activity pipeline.
//! Whether it is still pending is derived on read (see [`SessionAttention::is_pending`]),
//! the same way the follow-up flag is: a turn that started after the raise means
//! the user replied, which answers the wave. The user can also dismiss it, and the
//! agent can withdraw it.

use serde::{Deserialize, Serialize};

use crate::domain::SessionStateTimeline;

/// Longest message an agent may attach, in characters. Long enough for one
/// clear question, short enough to fit a notification and a status line.
pub const MAX_ATTENTION_MESSAGE_CHARS: usize = 300;

/// A pending "please look at me" an agent raised on its own session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionAttention {
    /// What the agent needs, in its own words, already normalized to one line.
    pub message: String,
    /// When the agent raised it (ISO 8601, desktop clock).
    pub raised_at: String,
}

impl SessionAttention {
    /// Validate and normalize an agent-supplied message. Whitespace runs
    /// (including newlines) collapse to single spaces so the message reads as one
    /// line everywhere it is shown; control characters are rejected rather than
    /// stripped so a garbled payload fails loudly.
    pub fn new(message: &str, raised_at: String) -> Result<Self, AttentionError> {
        if message
            .chars()
            .any(|c| c.is_control() && !c.is_whitespace())
        {
            return Err(AttentionError::ControlCharacters);
        }
        let message = message.split_whitespace().collect::<Vec<_>>().join(" ");
        if message.is_empty() {
            return Err(AttentionError::Empty);
        }
        if message.chars().count() > MAX_ATTENTION_MESSAGE_CHARS {
            return Err(AttentionError::TooLong);
        }
        Ok(Self { message, raised_at })
    }

    /// Whether the wave still stands: no turn has started since it was raised.
    /// A turn starting after the raise means the user replied (or answered a
    /// gate), which is the response the agent asked for. An unparseable stamp
    /// keeps the wave pending; dismissing it is always available.
    pub fn is_pending(&self, timeline: &SessionStateTimeline) -> bool {
        let raised = crate::time::iso8601_to_epoch_millis(&self.raised_at);
        let worked = timeline
            .working_since
            .as_deref()
            .and_then(crate::time::iso8601_to_epoch_millis);
        match (raised, worked) {
            (Some(raised), Some(worked)) => worked <= raised,
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AttentionError {
    #[error("message must not be empty")]
    Empty,
    #[error("message must be at most {MAX_ATTENTION_MESSAGE_CHARS} characters")]
    TooLong,
    #[error("message must not contain control characters")]
    ControlCharacters,
}

/// What an agent asked the bridge to do with its attention flag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttentionCall {
    Raise { message: String },
    Withdraw,
}

impl AttentionCall {
    /// Parse the `attention` tool's arguments: `{ "message": "..." }` raises,
    /// `{ "clear": true }` withdraws. Exactly one of the two.
    pub fn from_params(params: &serde_json::Value) -> Result<Self, String> {
        let message = params.get("message").and_then(|v| v.as_str());
        let clear = params
            .get("clear")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        match (message, clear) {
            (Some(_), true) => Err("Pass either message or clear, not both".into()),
            (Some(message), false) => Ok(Self::Raise {
                message: message.to_owned(),
            }),
            (None, true) => Ok(Self::Withdraw),
            (None, false) => Err("Pass a message, or clear: true to withdraw".into()),
        }
    }
}

/// The desktop's handler for agent attention calls arriving over the bridge.
/// The bridge only authenticates and routes; persistence, UI refresh and
/// notification delivery belong to the implementor.
pub trait AttentionHandler: Send + Sync {
    fn handle(
        &self,
        session: crate::domain::SessionId,
        call: AttentionCall,
    ) -> anyhow::Result<serde_json::Value>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn timeline(working_since: Option<&str>) -> SessionStateTimeline {
        SessionStateTimeline {
            working_since: working_since.map(str::to_owned),
            ..SessionStateTimeline::default()
        }
    }

    #[test]
    fn normalizes_whitespace_to_one_line() {
        let a = SessionAttention::new("  Which\n\n  schema   should I use? ", "t".into()).unwrap();
        assert_eq!(a.message, "Which schema should I use?");
    }

    #[test]
    fn rejects_empty_long_and_control_messages() {
        assert_eq!(
            SessionAttention::new(" \n ", "t".into()),
            Err(AttentionError::Empty)
        );
        let long = "x".repeat(MAX_ATTENTION_MESSAGE_CHARS + 1);
        assert_eq!(
            SessionAttention::new(&long, "t".into()),
            Err(AttentionError::TooLong)
        );
        assert_eq!(
            SessionAttention::new("hi\u{1b}[31m", "t".into()),
            Err(AttentionError::ControlCharacters)
        );
    }

    #[test]
    fn a_turn_after_the_raise_answers_it() {
        let a = SessionAttention::new("Ready for review", "2026-12-13T10:00:00.000Z".into())
            .unwrap();
        assert!(a.is_pending(&timeline(None)));
        assert!(a.is_pending(&timeline(Some("2026-12-13T09:59:00.000Z"))));
        assert!(!a.is_pending(&timeline(Some("2026-12-13T10:00:01.000Z"))));
    }

    #[test]
    fn parses_raise_and_withdraw() {
        assert_eq!(
            AttentionCall::from_params(&json!({"message": "hi"})),
            Ok(AttentionCall::Raise {
                message: "hi".into()
            })
        );
        assert_eq!(
            AttentionCall::from_params(&json!({"clear": true})),
            Ok(AttentionCall::Withdraw)
        );
        assert!(AttentionCall::from_params(&json!({})).is_err());
        assert!(AttentionCall::from_params(&json!({"message": "x", "clear": true})).is_err());
    }
}
