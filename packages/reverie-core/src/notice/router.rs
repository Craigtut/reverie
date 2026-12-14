//! Fans a [`Notice`] out to every registered [`NoticeSink`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use crate::domain::SessionId;

use super::{Notice, NoticeKind, NoticePreferences, NoticeSink};

/// The same kind of notice for the same session is not repeated within this
/// window. An agent re-raising attention, or a CLI flapping between a question
/// and working, updates the in-app state without buzzing the user again.
pub const COOLDOWN: Duration = Duration::from_secs(20);

#[derive(Default)]
pub struct NoticeRouter {
    preferences: RwLock<NoticePreferences>,
    sinks: RwLock<Vec<Arc<dyn NoticeSink>>>,
    recent: Mutex<HashMap<(SessionId, NoticeKind), Instant>>,
}

impl NoticeRouter {
    pub fn new(preferences: NoticePreferences) -> Self {
        Self {
            preferences: RwLock::new(preferences),
            ..Self::default()
        }
    }

    pub fn add_sink(&self, sink: Arc<dyn NoticeSink>) {
        self.sinks
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(sink);
    }

    pub fn preferences(&self) -> NoticePreferences {
        self.preferences
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_preferences(&self, preferences: NoticePreferences) {
        *self.preferences.write().unwrap_or_else(|e| e.into_inner()) = preferences;
    }

    /// Deliver `notice` to every sink unless the user turned its kind off or the
    /// same notice just went out. Returns whether it was delivered.
    pub fn publish(&self, notice: &Notice) -> bool {
        self.publish_at(notice, Instant::now())
    }

    fn publish_at(&self, notice: &Notice, now: Instant) -> bool {
        let preferences = self.preferences();
        if !preferences.allows(notice.kind) {
            return false;
        }
        {
            let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
            recent.retain(|_, at| now.saturating_duration_since(*at) < COOLDOWN);
            let key = (notice.session_id, notice.kind);
            if recent.contains_key(&key) {
                return false;
            }
            recent.insert(key, now);
        }
        for sink in self.sinks() {
            sink.deliver(notice, &preferences);
        }
        true
    }

    /// Withdraw any delivered notice for `session_id` from every channel.
    pub fn withdraw(&self, session_id: SessionId) {
        self.recent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(session, _), _| *session != session_id);
        for sink in self.sinks() {
            sink.withdraw(session_id);
        }
    }

    fn sinks(&self) -> Vec<Arc<dyn NoticeSink>> {
        self.sinks
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[derive(Default)]
    struct Recording {
        delivered: Mutex<Vec<Notice>>,
        withdrawn: Mutex<Vec<SessionId>>,
    }
    impl NoticeSink for Recording {
        fn deliver(&self, notice: &Notice, _: &NoticePreferences) {
            self.delivered.lock().unwrap().push(notice.clone());
        }
        fn withdraw(&self, session_id: SessionId) {
            self.withdrawn.lock().unwrap().push(session_id);
        }
    }

    fn notice(session: SessionId, kind: NoticeKind) -> Notice {
        Notice::compose(session, kind, "s".into(), None, None, "t".into())
    }

    fn router() -> (NoticeRouter, Arc<Recording>) {
        let router = NoticeRouter::new(NoticePreferences::default());
        let sink = Arc::new(Recording::default());
        router.add_sink(sink.clone());
        (router, sink)
    }

    #[test]
    fn repeats_within_the_cooldown_are_dropped() {
        let (router, sink) = router();
        let id = Uuid::new_v4();
        let t0 = Instant::now();
        assert!(router.publish_at(&notice(id, NoticeKind::Question), t0));
        assert!(!router.publish_at(&notice(id, NoticeKind::Question), t0 + Duration::from_secs(5)));
        // A different kind, or another session, is not a repeat.
        assert!(router.publish_at(&notice(id, NoticeKind::Permission), t0));
        assert!(router.publish_at(&notice(Uuid::new_v4(), NoticeKind::Question), t0));
        assert!(router.publish_at(&notice(id, NoticeKind::Question), t0 + COOLDOWN));
        assert_eq!(sink.delivered.lock().unwrap().len(), 4);
    }

    #[test]
    fn disabled_kinds_never_reach_a_sink() {
        let (router, sink) = router();
        assert!(!router.publish(&notice(Uuid::new_v4(), NoticeKind::Finished)));
        router.set_preferences(NoticePreferences {
            enabled: false,
            ..NoticePreferences::default()
        });
        assert!(!router.publish(&notice(Uuid::new_v4(), NoticeKind::Errored)));
        assert!(sink.delivered.lock().unwrap().is_empty());
    }

    #[test]
    fn withdrawing_resets_the_cooldown() {
        let (router, sink) = router();
        let id = Uuid::new_v4();
        assert!(router.publish(&notice(id, NoticeKind::AgentAttention)));
        router.withdraw(id);
        assert!(router.publish(&notice(id, NoticeKind::AgentAttention)));
        assert_eq!(sink.withdrawn.lock().unwrap().as_slice(), &[id]);
    }
}
