//! Authorize the two ends independently. Paired invites always use their
//! destination's decision flow, regardless of local auto-allow settings.
use super::*;
use crate::{Clock, SystemClock};

pub(super) fn expired(deadline: &str, now: &str) -> bool {
    // Production clocks emit UTC with second precision. Fixed test clocks
    // also support opaque instants, which cannot be compared as dates.
    deadline.ends_with('Z') && now.ends_with('Z') && deadline <= now
}
impl ConnectionService {
    pub(super) fn retire_local(&self, id: SessionId) -> Result<()> {
        for c in self
            .repo
            .list_connections_for(id)?
            .into_iter()
            .filter(|c| !c.is_remote())
        {
            if c.is_open() {
                self.close_inner(
                    ConnectionCaller::SessionEnded(id),
                    c.id,
                    SystemClock.now_iso8601(),
                    None,
                )?;
            } else if let Some(req) = c.pending_request
                && self.poll_decision(req.request_id).is_none()
            {
                self.deny_inner(
                    req.request_id,
                    DecisionBy::Policy {
                        reason: "Session ended".into(),
                    },
                    SystemClock.now_iso8601(),
                    Some("Session ended".into()),
                )?;
            }
        }
        Ok(())
    }

    pub fn refresh_addresses(&self, resolve: impl Fn(SessionId) -> Option<SessionAddress>) {
        let _transition = self.transitions.lock().unwrap();
        let current = self
            .sessions
            .lock()
            .unwrap()
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for mut session in current {
            let id = session.session_id;
            let Some(addr) = resolve(id) else {
                self.retire_session(id);
                continue;
            };
            if self.effective_policy_for(&addr) == ConnectionPolicy::Off {
                self.retire_session(id);
                continue;
            }
            if session.address == addr {
                continue;
            }
            let same_scope = session.address.focus_id == addr.focus_id
                && session.address.project_id == addr.project_id;
            if !same_scope && self.retire_local(id).is_err() {
                self.retire_session(id);
                continue;
            }
            session.address = addr;
            let mut sessions = self.sessions.lock().unwrap();
            self.paired
                .lock()
                .unwrap()
                .register(self, &session, same_scope);
            sessions.insert(id, session);
        }
    }
    pub fn disable_agent(&self, kind: AgentKind) {
        let _transition = self.transitions.lock().unwrap();
        let ids = self
            .sessions
            .lock()
            .unwrap()
            .values()
            .filter(|s| s.address.agent_kind == kind)
            .map(|s| s.session_id)
            .collect::<Vec<_>>();
        for id in ids {
            self.retire_session(id);
        }
    }
    pub fn agent_messaging_enabled(&self) -> bool {
        self.current_policy() == ConnectionPolicy::AutoAllowWorkspace
    }
    pub fn set_agent_messaging_enabled(&self, enabled: bool) -> Result<()> {
        self.set_policy(if enabled {
            ConnectionPolicy::AutoAllowWorkspace
        } else {
            ConnectionPolicy::Off
        })
    }
    pub fn current_policy(&self) -> ConnectionPolicy {
        self.settings
            .lock()
            .unwrap()
            .policy
            .unwrap_or(ConnectionPolicy::AlwaysAsk)
    }
    pub fn set_policy(&self, policy: ConnectionPolicy) -> Result<()> {
        let _lock = self.transitions.lock().unwrap();
        self.update_settings(|s| {
            s.policy = Some(policy);
            s.topics.clear();
        })?;
        if policy == ConnectionPolicy::Off {
            let ids = self
                .sessions
                .lock()
                .unwrap()
                .keys()
                .copied()
                .collect::<Vec<_>>();
            for id in ids {
                self.retire_session(id);
            }
        }
        Ok(())
    }
    fn update_settings(&self, change: impl FnOnce(&mut Collaboration)) -> Result<()> {
        let mut settings = self.settings.lock().unwrap();
        let mut next = settings.clone();
        change(&mut next);
        self.repo.save_collaboration(&next)?;
        *settings = next;
        Ok(())
    }
    pub fn set_focus_policy_override(
        &self,
        id: FocusId,
        policy: Option<ConnectionPolicy>,
    ) -> Result<()> {
        let _lock = self.transitions.lock().unwrap();
        self.update_settings(|s| match policy {
            Some(p) => {
                s.topics.insert(id, p);
            }
            None => {
                s.topics.remove(&id);
            }
        })?;
        if policy == Some(ConnectionPolicy::Off) {
            let ids = self
                .sessions
                .lock()
                .unwrap()
                .values()
                .filter(|s| s.address.focus_id == id)
                .map(|s| s.session_id)
                .collect::<Vec<_>>();
            for session in ids {
                self.retire_session(session);
            }
        }
        Ok(())
    }
    pub fn focus_policy_override(&self, id: FocusId) -> Option<ConnectionPolicy> {
        self.settings.lock().unwrap().topics.get(&id).copied()
    }
    pub fn effective_policy_for(&self, a: &SessionAddress) -> ConnectionPolicy {
        let s = self.settings.lock().unwrap();
        match s.policy {
            Some(ConnectionPolicy::Off) => ConnectionPolicy::Off,
            _ => s
                .topics
                .get(&a.focus_id)
                .copied()
                .or(s.policy)
                .unwrap_or(ConnectionPolicy::AlwaysAsk),
        }
    }
    pub fn evaluate_policy(&self, a: &SessionAddress, b: &SessionAddress) -> PolicyDecision {
        self.evaluate_policy_with(self.current_policy(), a, b)
    }
    pub fn evaluate_policy_with(
        &self,
        policy: ConnectionPolicy,
        a: &SessionAddress,
        b: &SessionAddress,
    ) -> PolicyDecision {
        let allow = match policy {
            ConnectionPolicy::Off | ConnectionPolicy::AlwaysAsk => false,
            ConnectionPolicy::AutoAllowFocus => a.focus_id == b.focus_id,
            ConnectionPolicy::AutoAllowProject => a.project_id == b.project_id,
            ConnectionPolicy::AutoAllowWorkspace => true,
        };
        if allow {
            PolicyDecision::Allow
        } else {
            PolicyDecision::RequireDecision
        }
    }
    pub(super) fn require_active(&self, id: SessionId) -> Result<()> {
        let sessions = self.sessions.lock().unwrap();
        let session = sessions
            .get(&id)
            .ok_or_else(|| anyhow!("Session {id} is not registered"))?;
        anyhow::ensure!(
            self.effective_policy_for(&session.address) != ConnectionPolicy::Off,
            "Collaboration disabled"
        );
        Ok(())
    }
}
