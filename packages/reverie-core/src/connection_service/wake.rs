//! Only a newly committed inbound message can schedule a turn. The desktop
//! supplies an adapter for a specific live run. No adapter owns mail or acks.
use super::*;
use crate::bridge_protocol::HookWake;
use std::sync::mpsc;
use uuid::Uuid;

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

// Claude's async hook supplies a one-shot receiver. Keep its lifetime
// separate from the registration so rearming cannot reset the wake budget.
struct IdleHook {
    token: Uuid,
    waiter: Option<mpsc::Sender<()>>,
}
enum Driver {
    Managed(Arc<dyn WakeDriver>),
    Claude(Mutex<Option<IdleHook>>),
}

impl Driver {
    fn available(&self) -> bool {
        match self {
            Self::Managed(driver) => driver.available(),
            Self::Claude(slot) => slot
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|h| h.waiter.is_some()),
        }
    }

    fn try_start(&self, pending: &dyn Fn() -> bool) -> WakeResult {
        match self {
            Self::Managed(driver) => driver.try_start(pending),
            Self::Claude(slot) => {
                if !pending() {
                    return WakeResult::Unavailable;
                }
                let mut slot = slot.lock().unwrap();
                if let Some(tx) = slot.as_mut().and_then(|h| h.waiter.take())
                    && tx.send(()).is_ok()
                {
                    slot.take();
                    WakeResult::Attempted
                } else {
                    WakeResult::Busy
                }
            }
        }
    }
}

struct Target {
    driver: Arc<Driver>,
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
    fn install(&self, id: SessionId, driver: Driver) {
        self.0.lock().unwrap().insert(
            id,
            Target {
                driver: Arc::new(driver),
                pending: HashMap::new(),
                started: Vec::new(),
                retry_at: Instant::now(),
                busy: false,
            },
        );
    }

    pub(super) fn register_claude(&self, id: SessionId) {
        self.install(id, Driver::Claude(Mutex::default()));
    }

    pub(super) fn disarm(&self, id: SessionId) {
        if let Some(target) = self.0.lock().unwrap().get(&id)
            && let Driver::Claude(slot) = target.driver.as_ref()
        {
            slot.lock().unwrap().take();
        }
    }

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
        self.wakes.install(id, Driver::Managed(driver));
    }

    // Waiting is private host IPC. Never expose it as an agent tool. Replacing
    // the sender cancels a previous hook, including one on a superseded run.
    pub(crate) fn wait_for_claude_wake(
        &self,
        id: SessionId,
        renew: Option<Uuid>,
        timeout: Duration,
    ) -> Result<HookWake> {
        let token = Uuid::new_v4();
        let (tx, rx) = mpsc::channel();
        let driver = {
            let targets = self.wakes.0.lock().unwrap();
            let target = targets
                .get(&id)
                .ok_or_else(|| anyhow!("Inactive session"))?;
            let Driver::Claude(slot) = target.driver.as_ref() else {
                bail!("Expected Claude session");
            };
            let mut current = slot.lock().unwrap();
            if let Some(previous) = renew
                && !current
                    .as_ref()
                    .is_some_and(|h| h.token == previous && h.waiter.is_none())
            {
                return Ok(HookWake::Cancel);
            }
            *current = Some(IdleHook {
                token,
                waiter: Some(tx),
            });
            Arc::downgrade(&target.driver)
        };
        let outcome = rx.recv_timeout(timeout);
        drop(rx);
        let Some(driver) = driver.upgrade() else {
            return Ok(HookWake::Cancel);
        };
        match outcome {
            Ok(()) if self.require_active(id).is_ok() => return Ok(HookWake::Wake),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Driver::Claude(slot) = driver.as_ref()
                    && let Some(hook) = slot.lock().unwrap().as_mut().filter(|h| h.token == token)
                {
                    hook.waiter = None;
                    return Ok(HookWake::Renew(token));
                }
            }
            _ => {}
        }
        Ok(HookWake::Cancel)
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
                if t.pending.is_empty()
                    || t.busy
                    || Instant::now() < t.retry_at
                    || (matches!(t.driver.as_ref(), Driver::Claude(_))
                        && (!t.driver.available() || !self.mailbox.is_ready(id)))
                {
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

    fn pair(kind: AgentKind) -> (Arc<ConnectionService>, Uuid, Uuid) {
        let svc = ConnectionService::new(Arc::new(InMemoryConnectionRepository::new()));
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        svc.set_agent_messaging_enabled(true).unwrap();
        for id in [a, b] {
            svc.register_session(RegisteredSession {
                session_id: id,
                secret: "s".into(),
                address: SessionAddress {
                    agent_kind: if id == a { AgentKind::CodexCli } else { kind },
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
        (Arc::new(svc), a, b)
    }

    #[test]
    fn claude_wait_survives_renewal_but_never_a_prompt_or_disabling_messaging() {
        let (svc, a, b) = pair(AgentKind::ClaudeCode);
        let renew = || {
            let HookWake::Renew(token) = svc.wait_for_claude_wake(b, None, Duration::ZERO).unwrap()
            else {
                panic!("expected renewal")
            };
            token
        };
        let wait = |token| {
            let service = svc.clone();
            let join = std::thread::spawn(move || {
                service
                    .wait_for_claude_wake(b, Some(token), Duration::from_secs(3))
                    .unwrap()
            });
            let start = Instant::now();
            while !svc.wakes.automatic(b) {
                assert!(start.elapsed() < Duration::from_secs(2));
                std::thread::yield_now();
            }
            join
        };
        assert!(svc.wait_for_claude_wake(a, None, Duration::ZERO).is_err());
        let stale = renew();
        let first = wait(renew());
        assert_eq!(
            svc.wait_for_claude_wake(b, Some(stale), Duration::ZERO)
                .unwrap(),
            HookWake::Cancel
        );
        svc.pre_turn_nudge_for(b);
        assert_eq!(first.join().unwrap(), HookWake::Cancel);
        let send = || {
            svc.mail_call(a, "mail.send", json!({"to":b,"text":"test"}), &SystemClock)
                .unwrap()
        };
        send();
        svc.dispatch_wakes();
        let idle = wait(renew());
        svc.mailbox.retire(b);
        svc.dispatch_wakes();
        assert!(svc.wakes.automatic(b));
        svc.mail_call(b, "mail.ready", json!({}), &SystemClock)
            .unwrap();
        svc.dispatch_wakes();
        assert_eq!(idle.join().unwrap(), HookWake::Wake);
        assert!(!svc.wakes.automatic(b));
        assert_eq!(svc.repo.unread_by_conversation(b).unwrap()[0].1, 1);
        let next = wait(renew());
        svc.wakes.0.lock().unwrap().get_mut(&b).unwrap().retry_at = Instant::now();
        svc.dispatch_wakes();
        assert!(svc.wakes.automatic(b));
        svc.set_agent_messaging_enabled(false).unwrap();
        assert_eq!(next.join().unwrap(), HookWake::Cancel);
    }

    #[test]
    fn coalesces_and_caps_new_turns_without_consuming_mail() {
        let (svc, a, b) = pair(AgentKind::CodexCli);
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
