//! Decide when a verified live session can be parked. The supervisor owns
//! run identity and the clock. Platform adapters supply power and pressure.
use std::time::Duration;

use crate::domain::{SessionId, SessionStatus, WorkspaceSnapshot};
use crate::{ActivityStatus, TurnStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleBudget {
    WallPower,
    Battery,
    MemoryPressure,
}

impl IdleBudget {
    fn grace(self) -> Duration {
        let minutes = match self {
            Self::WallPower => 60,
            Self::Battery => 30,
            Self::MemoryPressure => 10,
        };
        Duration::from_secs(minutes * 60)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    Archived,
    Idle,
}

/// `idle_for` is measured since the most recent input, output or reconnection.
/// Callers must verify ownership again before dispatching a stop.
pub fn decision(
    snapshot: &WorkspaceSnapshot,
    session_id: SessionId,
    foreground: bool,
    idle_for: Duration,
    budget: IdleBudget,
) -> Option<StopReason> {
    let session = snapshot.sessions.iter().find(|s| s.id == session_id)?;
    // Only a positive archive flag authorizes stopping an active agent.
    // A missing ancestor also blocks launch and proves nothing about intent.
    let focus = snapshot.focuses.iter().find(|f| f.id == session.focus_id)?;
    let project = match focus.project_id {
        Some(id) => Some(snapshot.projects.iter().find(|p| p.id == id)?),
        None => None,
    };
    if snapshot.effectively_archived(session)? {
        return Some(StopReason::Archived);
    }
    if foreground
        || idle_for < budget.grace()
        || session.status != SessionStatus::Running
        || project.is_some_and(|p| p.folder_missing)
    {
        return None;
    }

    // Silence alone cannot distinguish a resting CLI from a stalled agent.
    // Require a positive signal for this exact resumable conversation.
    let native = session.native_session_ref.as_ref()?;
    let id = native.session_id.as_deref()?;
    let state = session.latest_activity.as_ref()?;
    if native.kind != session.agent_kind
        || id.trim().is_empty()
        || state.session_id != id
        || !matches!(
            state.status,
            ActivityStatus::Idle | ActivityStatus::AwaitingInput | ActivityStatus::Done
        )
        || state.awaiting_permission.is_some()
        || !state.active_tools.is_empty()
        || state
            .turn
            .as_ref()
            .is_some_and(|turn| turn.status == TurnStatus::Running)
    {
        return None;
    }
    Some(StopReason::Idle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ActivityState, ActivityTurn, AgentKind, Focus, NativeSessionRef, Project, Session,
        Workspace,
    };

    fn workspace() -> WorkspaceSnapshot {
        let project = Project::new("Project", "/tmp/reverie".into());
        let focus = Focus::for_project(project.id, "Topic", 0);
        let mut session = Session::new(
            focus.id,
            "Session",
            AgentKind::ClaudeCode,
            "/tmp/reverie".into(),
        );
        session.mark_restorable(NativeSessionRef::claude("native", None));
        session.status = SessionStatus::Running;
        session.latest_activity = Some(ActivityState {
            version: 1,
            session_id: "native".into(),
            status: ActivityStatus::AwaitingInput,
            updated_at: "2026-01-01T00:00:00Z".into(),
            sequence: 1,
            cwd: "/tmp/reverie".into(),
            turn: None,
            active_tools: vec![],
            awaiting_permission: None,
            last_error: None,
            final_exit: None,
            work_in_flight: None,
        });
        WorkspaceSnapshot {
            workspace: Workspace::new("Test", "General"),
            projects: vec![project],
            focuses: vec![focus],
            sessions: vec![session],
        }
    }

    fn under_pressure(snapshot: &WorkspaceSnapshot) -> Option<StopReason> {
        decision(
            snapshot,
            snapshot.sessions[0].id,
            false,
            Duration::from_secs(7200),
            IdleBudget::MemoryPressure,
        )
    }

    #[test]
    fn only_explicit_archival_is_a_stop_instruction() {
        for level in 0..3 {
            let mut snapshot = workspace();
            match level {
                0 => snapshot.sessions[0].archived = true,
                1 => snapshot.focuses[0].archived = true,
                _ => snapshot.projects[0].archived = true,
            }
            assert_eq!(under_pressure(&snapshot), Some(StopReason::Archived));
        }
        let mut snapshot = workspace();
        snapshot.projects[0].folder_missing = true;
        assert_eq!(under_pressure(&snapshot), None);
        snapshot.projects.clear();
        assert_eq!(under_pressure(&snapshot), None);
        snapshot.focuses.clear();
        assert_eq!(under_pressure(&snapshot), None);
    }

    #[test]
    fn foreground_and_grace_apply_even_under_pressure() {
        let snapshot = workspace();
        for (budget, minutes) in [
            (IdleBudget::WallPower, 60),
            (IdleBudget::Battery, 30),
            (IdleBudget::MemoryPressure, 10),
        ] {
            let grace = Duration::from_secs(minutes * 60);
            let check = |foreground, idle| {
                decision(&snapshot, snapshot.sessions[0].id, foreground, idle, budget)
            };
            assert_eq!(check(false, grace), Some(StopReason::Idle));
            assert_eq!(check(true, grace), None);
            assert_eq!(check(false, grace - Duration::from_secs(1)), None);
        }
    }

    #[test]
    fn missing_or_mismatched_evidence_cannot_authorize_parking() {
        let mut snapshot = workspace();
        snapshot.sessions[0].native_session_ref = None;
        assert_eq!(under_pressure(&snapshot), None);
        for id in ["", "another"] {
            snapshot.sessions[0].native_session_ref = Some(NativeSessionRef::claude(id, None));
            assert_eq!(under_pressure(&snapshot), None);
        }
        snapshot.sessions[0].native_session_ref = Some(NativeSessionRef::codex("native", None));
        assert_eq!(under_pressure(&snapshot), None);
        let mut snapshot = workspace();
        snapshot.sessions[0].status = SessionStatus::Restorable;
        assert_eq!(under_pressure(&snapshot), None);
        snapshot.sessions[0].status = SessionStatus::Running;
        snapshot.sessions[0].latest_activity = None;
        assert_eq!(under_pressure(&snapshot), None);
    }

    #[test]
    fn protects_work_decisions_and_unfinished_turns() {
        let mut snapshot = workspace();
        for status in [
            ActivityStatus::Working,
            ActivityStatus::AwaitingPermission,
            ActivityStatus::AwaitingResponse,
            ActivityStatus::Error,
        ] {
            snapshot.sessions[0]
                .latest_activity
                .as_mut()
                .unwrap()
                .status = status;
            assert_eq!(under_pressure(&snapshot), None);
        }
        let state = snapshot.sessions[0].latest_activity.as_mut().unwrap();
        state.status = ActivityStatus::Idle;
        state.turn = Some(ActivityTurn {
            id: "turn".into(),
            status: TurnStatus::Running,
            started_at: state.updated_at.clone(),
            ended_at: None,
        });
        assert_eq!(under_pressure(&snapshot), None);
    }
}
