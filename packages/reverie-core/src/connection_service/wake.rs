//! Only a newly committed inbound message can schedule a turn. The desktop
//! supplies an adapter for a specific live run. No adapter owns mail or acks.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WakeResult {
    Attempted,
    Busy,
    Unavailable,
}

pub trait WakeDriver: Send + Sync {
    fn available(&self) -> bool;
    /// Check again immediately before starting a turn. Never retry a
    /// turn whose result is unknown.
    fn try_start(&self, pending: &dyn Fn() -> bool) -> WakeResult;
}

struct Target {
    driver: Arc<dyn WakeDriver>,
    pending: HashMap<ConnectionId, MessageId>,
    started: Vec<Instant>,
    retry_at: Instant,
    busy: bool,
}
impl Target {
    fn allowed(&self) -> bool {
        self.started
            .iter()
            .filter(|t| t.elapsed() < Duration::from_secs(600))
            .count()
            < 4
    }
}
#[derive(Default)]
pub(super) struct Scheduler(Mutex<HashMap<SessionId, Target>>);

impl Scheduler {
    pub(super) fn retire(&self, id: SessionId) {
        self.0.lock().unwrap().remove(&id);
    }
    pub(super) fn schedule(&self, message: &ConnectionMessage) {
        if let Some(t) = self.0.lock().unwrap().get_mut(&message.to_session)
            && t.allowed()
        {
            t.pending.insert(message.connection_id, message.id);
        }
    }
    pub(super) fn automatic(&self, id: SessionId) -> bool {
        self.0
            .lock()
            .unwrap()
            .get(&id)
            .is_some_and(|t| t.allowed() && t.driver.available())
    }
}

impl ConnectionService {
    pub fn attach_wake(&self, id: SessionId, driver: Arc<dyn WakeDriver>) {
        if !self.sessions.lock().unwrap().contains_key(&id) {
            return;
        }
        self.wakes.0.lock().unwrap().insert(
            id,
            Target {
                driver,
                pending: HashMap::new(),
                started: Vec::new(),
                busy: false,
                retry_at: Instant::now(),
            },
        );
    }
    fn can_wake(&self, who: SessionId, conversation: ConnectionId, message: MessageId) -> bool {
        let Ok(Some(c)) = self.get_connection(conversation) else {
            return false;
        };
        if !c.is_open() || c.is_remote() {
            return false;
        }
        let Some(other) = c.other_participant(who) else {
            return false;
        };
        let Ok(Some(m)) = self.repo.message(message) else {
            return false;
        };
        if m.to_session != who || m.delivered_at.is_some() {
            return false;
        }
        self.automatic_pair(who, other)
    }
    pub(super) fn automatic_pair(&self, who: SessionId, other: SessionId) -> bool {
        let sessions = self.sessions.lock().unwrap();
        let (Some(a), Some(b)) = (sessions.get(&who), sessions.get(&other)) else {
            return false;
        };
        [&a.address, &b.address].into_iter().all(|addr| {
            self.evaluate_policy_with(self.effective_policy_for(addr), &a.address, &b.address)
                == PolicyDecision::Allow
        })
    }

    /// Called by the single maintenance worker. Slow harness I/O stays off
    /// the UI, bridge request threads and the queue lock.
    pub fn dispatch_wakes(&self) {
        let ids = self
            .wakes
            .0
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect::<Vec<_>>();
        for id in ids {
            let (driver, batch) = {
                let mut targets = self.wakes.0.lock().unwrap();
                let Some(t) = targets.get_mut(&id) else {
                    continue;
                };
                if t.pending.is_empty() || t.busy || Instant::now() < t.retry_at {
                    continue;
                }
                t.busy = true;
                (t.driver.clone(), std::mem::take(&mut t.pending))
            };
            let pending = || {
                batch.iter().any(|(&c, &m)| self.can_wake(id, c, m))
                    && self
                        .wakes
                        .0
                        .lock()
                        .unwrap()
                        .get(&id)
                        .is_some_and(|t| Arc::ptr_eq(&t.driver, &driver) && t.allowed())
            };
            let outcome = if pending() {
                driver.try_start(&pending)
            } else {
                WakeResult::Unavailable
            };
            let mut targets = self.wakes.0.lock().unwrap();
            let Some(t) = targets
                .get_mut(&id)
                .filter(|t| Arc::ptr_eq(&t.driver, &driver))
            else {
                continue;
            };
            t.busy = false;
            match outcome {
                WakeResult::Busy => {
                    for (c, m) in batch {
                        t.pending.entry(c).or_insert(m);
                    }
                    t.retry_at = Instant::now() + Duration::from_secs(3);
                }
                WakeResult::Attempted => {
                    t.started.retain(|t| t.elapsed() < Duration::from_secs(600));
                    t.started.push(Instant::now());
                    t.retry_at = Instant::now() + Duration::from_secs(3);
                }
                WakeResult::Unavailable => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InMemoryConnectionRepository, SystemClock};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use uuid::Uuid;
    #[derive(Default)]
    struct Driver(AtomicUsize);
    impl WakeDriver for Driver {
        fn available(&self) -> bool {
            true
        }
        fn try_start(&self, check: &dyn Fn() -> bool) -> WakeResult {
            assert!(check());
            self.0.fetch_add(1, Ordering::SeqCst);
            WakeResult::Attempted
        }
    }

    #[test]
    fn coalesces_and_caps_new_turns_without_consuming_mail() {
        let svc = ConnectionService::new(Arc::new(InMemoryConnectionRepository::new()));
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        svc.set_policy(ConnectionPolicy::AutoAllowFocus).unwrap();
        for id in [a, b] {
            svc.register_session(RegisteredSession {
                session_id: id,
                secret: "s".into(),
                address: SessionAddress {
                    agent_kind: AgentKind::CodexCli,
                    focus_id: b,
                    project_id: None,
                    project_name: None,
                    focus_title: "f".into(),
                    session_title: "t".into(),
                },
            });
            svc.mail_call(id, "mail.ready", json!({}), &SystemClock)
                .unwrap();
        }
        let driver = Arc::new(Driver::default());
        svc.attach_wake(b, driver.clone());
        let send = || {
            svc.mail_call(
                a,
                "mail.send",
                json!({"to":b,"text":"question"}),
                &SystemClock,
            )
            .unwrap()
        };
        let first = send();
        svc.mail_call(
            b,
            "mail.inbox",
            json!({"ack":[first["messageId"]]}),
            &SystemClock,
        )
        .unwrap();
        svc.dispatch_wakes();
        assert_eq!(driver.0.load(Ordering::SeqCst), 0);
        for _ in 0..5 {
            svc.wakes.0.lock().unwrap().get_mut(&b).unwrap().retry_at = Instant::now();
            send();
            send();
            svc.dispatch_wakes();
            svc.dispatch_wakes();
        }
        assert_eq!(driver.0.load(Ordering::SeqCst), 4);
        assert_eq!(svc.repo.unread_by_conversation(b).unwrap()[0].1, 10);
        assert!(!svc.wakes.automatic(b));
        svc.set_policy(ConnectionPolicy::Off).unwrap();
        assert!(
            svc.mail_call(a, "mail.peers", json!({}), &SystemClock)
                .is_err()
        );
    }
}
