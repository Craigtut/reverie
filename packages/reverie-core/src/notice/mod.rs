//! Notices: "a session needs you" messages delivered outside the main window.
//!
//! This module owns what a notice is, which session changes produce one, which
//! the user wants, and how they reach delivery channels. It knows nothing about
//! any operating system. Delivery is a [`NoticeSink`]: the desktop registers a
//! system-notification sink (macOS / Windows), and a future mobile push relay is
//! one more sink. Policy never moves when a channel is added.
//!
//! Flow: an event source (the activity spine, the agent `attention` tool) asks
//! [`policy`] whether the change is notice-worthy, composes a [`Notice`], and
//! hands it to the [`NoticeRouter`]. The router applies the user's
//! [`NoticePreferences`] and a short per-session cooldown, then fans out to every
//! sink. Each sink decides presence for its own channel (the desktop sink stays
//! quiet while the Reverie window has focus, because the in-app state already
//! says it).

pub mod policy;
mod router;

pub use router::NoticeRouter;

use serde::{Deserialize, Serialize};

use crate::domain::SessionId;

/// Why a session is asking for the user. Ordered loudest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    /// Unrecoverable error: the agent is stuck.
    Errored,
    /// Blocked on a tool-permission decision.
    Permission,
    /// Blocked on a question or plan approval in the CLI's own picker.
    Question,
    /// The agent called the `attention` tool: it wants you, gate or not.
    AgentAttention,
    /// A turn finished. Invitational, off by default.
    Finished,
}

/// A delivery-ready notice. Text is final; sinks render it as-is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub session_id: SessionId,
    pub kind: NoticeKind,
    /// The session's display name.
    pub title: String,
    /// Where the session lives ("Project / Topic"), when known.
    pub subtitle: Option<String>,
    pub body: String,
    pub created_at: String,
}

impl Notice {
    /// One live notice per session: a newer notice replaces the older one in
    /// the OS tray instead of stacking, and clearing the session withdraws it.
    pub fn thread_id(&self) -> String {
        notice_thread_id(self.session_id)
    }

    /// Compose the user-facing text for a notice. `detail` is the kind's
    /// specific line: the agent's message, the permission summary or the error.
    pub fn compose(
        session_id: SessionId,
        kind: NoticeKind,
        title: String,
        subtitle: Option<String>,
        detail: Option<&str>,
        created_at: String,
    ) -> Self {
        let detail = detail.map(str::trim).filter(|d| !d.is_empty());
        let body = match (kind, detail) {
            (NoticeKind::AgentAttention, Some(message)) => message.to_owned(),
            (NoticeKind::AgentAttention, None) => "Wants your attention".to_owned(),
            (NoticeKind::Permission, Some(summary)) => format!("Needs your approval: {summary}"),
            (NoticeKind::Permission, None) => "Needs your approval".to_owned(),
            (NoticeKind::Question, _) => "Has a question for you".to_owned(),
            (NoticeKind::Errored, Some(error)) => format!("Stopped with an error: {error}"),
            (NoticeKind::Errored, None) => "Stopped with an error".to_owned(),
            (NoticeKind::Finished, _) => "Finished and ready for you".to_owned(),
        };
        Self {
            session_id,
            kind,
            title,
            subtitle,
            body: truncate_chars(&body, 240),
            created_at,
        }
    }
}

pub fn notice_thread_id(session_id: SessionId) -> String {
    format!("reverie.session.{session_id}")
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// What the user wants to be notified about. Stored on the workspace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NoticePreferences {
    /// Master switch for every channel.
    pub enabled: bool,
    pub agent_attention: bool,
    pub permission: bool,
    pub question: bool,
    pub errored: bool,
    pub finished: bool,
    /// Play the platform's default notification sound.
    pub sound: bool,
}

impl Default for NoticePreferences {
    fn default() -> Self {
        Self {
            enabled: true,
            agent_attention: true,
            permission: true,
            question: true,
            errored: true,
            finished: false,
            sound: true,
        }
    }
}

impl NoticePreferences {
    pub fn allows(&self, kind: NoticeKind) -> bool {
        self.enabled
            && match kind {
                NoticeKind::AgentAttention => self.agent_attention,
                NoticeKind::Permission => self.permission,
                NoticeKind::Question => self.question,
                NoticeKind::Errored => self.errored,
                NoticeKind::Finished => self.finished,
            }
    }
}

/// A delivery channel. Implementations must not block for long: the router
/// calls them on the thread that observed the event (the activity spine or a
/// bridge connection). Failures are the sink's to log; they never propagate.
pub trait NoticeSink: Send + Sync {
    fn deliver(&self, notice: &Notice, preferences: &NoticePreferences);
    /// Remove any delivered notice for this session (the user handled it).
    fn withdraw(&self, session_id: SessionId);
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn composes_kind_specific_bodies() {
        let id = Uuid::nil();
        let wave = Notice::compose(
            id,
            NoticeKind::AgentAttention,
            "Auth refactor".into(),
            None,
            Some("Pick a migration strategy"),
            "t".into(),
        );
        assert_eq!(wave.body, "Pick a migration strategy");
        let ask = Notice::compose(
            id,
            NoticeKind::Permission,
            "s".into(),
            None,
            Some("Run shell: rm -rf build"),
            "t".into(),
        );
        assert_eq!(ask.body, "Needs your approval: Run shell: rm -rf build");
        let bare = Notice::compose(id, NoticeKind::Permission, "s".into(), None, Some("  "), "t".into());
        assert_eq!(bare.body, "Needs your approval");
    }

    #[test]
    fn long_bodies_are_truncated() {
        let long = "y".repeat(500);
        let n = Notice::compose(
            Uuid::nil(),
            NoticeKind::AgentAttention,
            "s".into(),
            None,
            Some(&long),
            "t".into(),
        );
        assert_eq!(n.body.chars().count(), 240);
        assert!(n.body.ends_with('…'));
    }

    #[test]
    fn preferences_default_to_blocking_kinds_only() {
        let prefs = NoticePreferences::default();
        assert!(prefs.allows(NoticeKind::AgentAttention));
        assert!(prefs.allows(NoticeKind::Permission));
        assert!(!prefs.allows(NoticeKind::Finished));
        let off = NoticePreferences {
            enabled: false,
            ..prefs
        };
        assert!(!off.allows(NoticeKind::Errored));
    }

    #[test]
    fn missing_preference_fields_take_defaults() {
        let prefs: NoticePreferences = serde_json::from_str(r#"{"finished":true}"#).unwrap();
        assert!(prefs.finished);
        assert!(prefs.enabled && prefs.agent_attention);
    }
}
