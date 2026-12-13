//! Offer only currently answerable questions. The viewer sends back a
//! run-specific digest, never a native file name or an arbitrary hook ID.
use super::DesktopHost;
use reverie_core::{
    AgentKind, Session,
    activity::{ActivityStatus, PermissionRequest},
    approval::ApprovalDecision,
    hook_server::HookServerControl,
};
use reverie_peer::{Approval, Run};
use tauri::Manager;

fn pending(session: &Session) -> Option<&PermissionRequest> {
    let state = session.latest_activity.as_ref()?;
    let question = state.awaiting_permission.as_ref()?;
    if state.status != ActivityStatus::AwaitingPermission
        || question.id.is_empty()
        || question.id.len() > 256
        || question.tool_name.trim().is_empty()
        || question.tool_name.len() > 128
        || question.display_summary.trim().is_empty()
        || question.display_summary.len() > 8192
    {
        return None;
    }
    Some(question)
}

impl DesktopHost {
    pub(super) fn question(
        &self,
        grant: &reverie_core::peer::LaunchGrant,
        session: &Session,
        run: Run,
    ) -> Option<Approval> {
        let question = pending(session)?;
        if session.agent_kind == AgentKind::CortexCode {
            if !crate::commands::cortex_question_pending(session, question) {
                return None;
            }
        } else if !self
            .app
            .try_state::<HookServerControl>()?
            .approvals
            .is_pending(&(session.id, question.id.clone()))
        {
            return None;
        }
        Some(Approval {
            session_id: session.id,
            terminal_id: run.terminal_id,
            request_id: grant.approval_revision(run, question).ok()?,
            tool_name: question.tool_name.clone(),
            display_summary: question.display_summary.clone(),
        })
    }
    pub(super) fn answer(&self, session: &Session, allow: bool) -> bool {
        let Some(question) = pending(session) else {
            return false;
        };
        let decision = if allow {
            ApprovalDecision::Allow
        } else {
            ApprovalDecision::Deny
        };
        if session.agent_kind == AgentKind::CortexCode {
            return crate::commands::answer_cortex_question(session, question, decision);
        }
        self.app
            .try_state::<HookServerControl>()
            .is_some_and(|control| {
                control
                    .approvals
                    .resolve(&(session.id, question.id.clone()), decision)
            })
    }
}
