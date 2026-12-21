//! SQLite owns pending work and the attempt budget. A live registration
//! supplies the only route to one running harness. Never replay unread history.
use super::*;
use crate::mailbox::{PAGE, Pause};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

mod monitor;
#[cfg(test)]
mod tests;

const WINDOW_MS: i64 = 600_000;
const LIMIT: usize = 4;
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeResult {
    HandedOff,
    Uncertain,
    WaitingApproval,
    Interrupted,
    Unavailable,
}

#[derive(Debug, Serialize)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum WakeStatus {
    Acknowledged,
    NextTurn,
    HandedOff { attempted_at_ms: i64 },
    Uncertain { attempted_at_ms: i64 },
    Closed,
    RunUnavailable,
    Paused { reason: Pause },
    WaitingForEligibility,
    WaitingForListener { agent: AgentKind },
    Deferred { retry_at_ms: i64 },
    Retrying,
    Queued,
}

pub trait WakeDriver: Send + Sync {
    fn available(&self) -> bool;
    /// Run all preflight checks first. Claim once, immediately before writing.
    fn try_start(&self, payload: &str, claim: &dyn Fn() -> bool) -> WakeResult;
}

struct Target {
    run: String,
    kind: AgentKind,
    driver: Mutex<Option<Arc<dyn WakeDriver>>>,
    monitor_seen: Mutex<Option<Instant>>,
    retry: Mutex<Option<(WakeResult, Instant)>>,
    dispatch: Mutex<()>,
}

impl Target {
    fn connected(&self) -> bool {
        match self.kind {
            AgentKind::ClaudeCode => self
                .monitor_seen
                .lock()
                .unwrap()
                .is_some_and(|t| t.elapsed() < Duration::from_secs(35)),
            AgentKind::CodexCli => self
                .driver
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|d| d.available()),
            AgentKind::CortexCode => false,
        }
    }
}

#[derive(Default)]
pub(super) struct Scheduler(Mutex<HashMap<SessionId, Arc<Target>>>);
impl Scheduler {
    pub(super) fn register(&self, session: &RegisteredSession) {
        let run = format!(
            "{:x}",
            Sha256::digest(format!("{}:{}", session.session_id, session.secret))
        );
        self.0.lock().unwrap().insert(
            session.session_id,
            Arc::new(Target {
                run,
                kind: session.address.agent_kind,
                driver: Mutex::default(),
                monitor_seen: Mutex::default(),
                retry: Mutex::default(),
                dispatch: Mutex::default(),
            }),
        );
    }
    fn target(&self, id: SessionId) -> Option<Arc<Target>> {
        self.0.lock().unwrap().get(&id).cloned()
    }
    pub(super) fn retire(&self, id: SessionId) {
        self.0.lock().unwrap().remove(&id);
    }
}

struct Batch {
    attempt: Uuid,
    messages: Vec<ConnectionMessage>,
}

impl Batch {
    fn payload(&self, monitor: bool) -> String {
        let rows = self
            .messages
            .iter()
            .map(|m| {
                json!({
                    "id":m.id,"from":m.from_session,"conversationId":m.connection_id,
                    "replyTo":m.reply_to,"text":m.body
                })
            })
            .collect::<Vec<_>>();
        let body = json!({"reveriePeerMessages":rows}).to_string();
        // Leave room for the harness envelope and avoid a truncated JSON batch.
        if !monitor && body.len() <= 8192 {
            return body;
        }
        // Claude truncates lines near 500 characters and may combine events.
        // Never let peer text close the surrounding task-notification element.
        if monitor {
            let escaped = body
                .replace('&', "\\u0026")
                .replace('<', "\\u003c")
                .replace('>', "\\u003e")
                .replace('\u{2028}', "\\u2028")
                .replace('\u{2029}', "\\u2029");
            if escaped.len() <= 420 {
                return escaped;
            }
        }
        json!({"reveriePeerMessagesPending":self.messages.len(),"firstId":self.messages[0].id,
            "action":"Read full peer messages with inbox before replying or acknowledging."})
        .to_string()
    }
}

impl ConnectionService {
    pub fn attach_wake(&self, id: SessionId, driver: Arc<dyn WakeDriver>) {
        if let Some(t) = self
            .wakes
            .target(id)
            .filter(|t| t.kind == AgentKind::CodexCli)
        {
            *t.driver.lock().unwrap() = Some(driver);
        }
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

    pub(super) fn wake_run(&self, m: &ConnectionMessage) -> Option<String> {
        let t = self.wakes.target(m.to_session)?;
        ((cfg!(any(test, target_os = "macos")) && t.kind != AgentKind::CortexCode)
            && self.automatic_pair(m.to_session, m.from_session))
        .then(|| t.run.clone())
    }
    fn next_attempt(&self, t: &Target, now: i64) -> Result<Option<i64>> {
        let times = self.repo.wake_attempts(&t.run, now - WINDOW_MS)?;
        let next = if times.len() >= LIMIT {
            times[times.len() - LIMIT] + WINDOW_MS
        } else {
            times.last().copied().unwrap_or_default() + 3000
        };
        Ok((next > now).then_some(next))
    }
    pub(super) fn automatic(&self, id: SessionId) -> bool {
        self.wakes.target(id).is_some_and(|t| {
            // A live monitor authenticates afresh after reattachment. The MCP
            // helper may not repeat its startup handshake until the next call.
            t.connected()
                && (t.kind == AgentKind::ClaudeCode || self.mailbox.is_ready(id))
                && !t
                    .retry
                    .lock()
                    .unwrap()
                    .is_some_and(|(_, until)| Instant::now() < until)
                && matches!(self.repo.wake_pause(&t.run), Ok(None))
        })
    }

    /// Same projection for MCP receipts and the desktop transcript. Paired
    /// operations use their own transport receipts and skip this projection.
    pub fn wake_status(&self, m: &ConnectionMessage) -> Result<WakeStatus> {
        use WakeStatus::*;
        if m.delivered_at.is_some() {
            return Ok(Acknowledged);
        }
        let Some(ticket) = self.repo.wake_ticket(m.id)? else {
            return Ok(NextTurn);
        };
        if let Some(attempted_at_ms) = ticket.started_ms {
            return Ok(if ticket.confirmed {
                HandedOff { attempted_at_ms }
            } else {
                Uncertain { attempted_at_ms }
            });
        }
        if !self
            .repo
            .get_connection(m.connection_id)?
            .is_some_and(|c| c.is_open())
        {
            return Ok(Closed);
        }
        let Some(t) = self
            .wakes
            .target(m.to_session)
            .filter(|t| t.run == ticket.run)
        else {
            return Ok(RunUnavailable);
        };
        if let Some(reason) = self.repo.wake_pause(&t.run)? {
            return Ok(Paused { reason });
        }
        if !self.automatic_pair(m.to_session, m.from_session) {
            return Ok(WaitingForEligibility);
        }
        if !t.connected() {
            return Ok(WaitingForListener { agent: t.kind });
        }
        if let Some(retry_at_ms) = self.next_attempt(&t, now_ms())? {
            return Ok(Deferred { retry_at_ms });
        }
        Ok(match *t.retry.lock().unwrap() {
            Some((WakeResult::WaitingApproval, _)) => Paused {
                reason: Pause::Approval,
            },
            Some((WakeResult::Interrupted, _)) => Paused {
                reason: Pause::Interrupted,
            },
            Some((WakeResult::Unavailable, _)) => Retrying,
            _ => Queued,
        })
    }

    fn eligible(&self, id: SessionId, t: &Target, m: &ConnectionMessage) -> bool {
        m.to_session == id
            && self
                .wakes
                .target(id)
                .is_some_and(|current| std::ptr::eq(current.as_ref(), t))
            && self.automatic_pair(id, m.from_session)
            && self
                .repo
                .get_connection(m.connection_id)
                .ok()
                .flatten()
                .is_some_and(|c| {
                    c.is_open() && !c.is_remote() && c.other_participant(id) == Some(m.from_session)
                })
    }

    fn batch(&self, id: SessionId, t: &Target) -> Result<Option<Batch>> {
        let mut pending = self.repo.pending_wakes(&t.run, None)?;
        if pending.is_empty()
            || self.repo.wake_pause(&t.run)?.is_some()
            || self.next_attempt(t, now_ms())?.is_some()
        {
            return Ok(None);
        }
        // After a runtime restart a sender may still be offline. Its backlog
        // must not block another sender beyond the first page.
        loop {
            let next = (pending.len() == PAGE).then(|| pending[PAGE - 1].id);
            let messages: Vec<_> = pending
                .into_iter()
                .filter(|m| self.eligible(id, t, m))
                .take(8)
                .collect();
            if !messages.is_empty() {
                return Ok(Some(Batch {
                    attempt: Uuid::new_v4(),
                    messages,
                }));
            }
            let Some(cursor) = next else { return Ok(None) };
            pending = self.repo.pending_wakes(&t.run, Some(cursor))?;
        }
    }

    fn claim(&self, id: SessionId, t: &Target, batch: &Batch) -> Result<bool> {
        let _transition = self.transitions.lock().unwrap();
        if !batch.messages.iter().all(|m| self.eligible(id, t, m)) {
            return Ok(false);
        }
        let ids = batch.messages.iter().map(|m| m.id).collect::<Vec<_>>();
        Ok(self
            .repo
            .claim_wake(&t.run, &ids, batch.attempt, now_ms())?)
    }

    // Only the maintenance worker talks to Codex. Monitor reads are driven
    // from their own authenticated IPC streams and never wait on this I/O.
    pub fn dispatch_wakes(&self) {
        let targets: Vec<_> = self
            .wakes
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, t)| t.kind == AgentKind::CodexCli)
            .map(|(&id, t)| (id, t.clone()))
            .collect();
        for (id, t) in targets {
            if let Err(e) = self.dispatch_codex(id, &t) {
                eprintln!("[reverie-bridge] delivery for {id}: {e}")
            }
        }
    }
    fn dispatch_codex(&self, id: SessionId, t: &Target) -> Result<()> {
        let Ok(_guard) = t.dispatch.try_lock() else {
            return Ok(());
        };
        if t.retry
            .lock()
            .unwrap()
            .is_some_and(|(_, until)| Instant::now() < until)
        {
            return Ok(());
        }
        let Some(driver) = t.driver.lock().unwrap().clone().filter(|d| d.available()) else {
            return Ok(());
        };
        let Some(batch) = self.batch(id, t)? else {
            return Ok(());
        };
        let result = driver.try_start(&batch.payload(false), &|| {
            self.claim(id, t, &batch).unwrap_or(false)
        });
        *t.retry.lock().unwrap() = match result {
            WakeResult::HandedOff | WakeResult::Uncertain => None,
            _ => Some((result, Instant::now() + Duration::from_secs(3))),
        };
        if result == WakeResult::HandedOff {
            self.repo.confirm_wake(&t.run, batch.attempt)?
        }
        Ok(())
    }
}
