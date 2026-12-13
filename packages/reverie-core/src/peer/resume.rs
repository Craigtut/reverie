//! A remote resume references an existing owner-side conversation. The
//! viewer never supplies a native session ID, working directory or CLI flags.
use super::LaunchGrant;
use crate::{
    Session, SessionStatus, WorkspaceService, WorkspaceSnapshot,
    agents::{built_in_adapters, require_detected},
    workspace_service::AgentLaunch,
};
use anyhow::{Context, Result, ensure};
use reverie_peer::Resume;
use std::path::Path;
use uuid::Uuid;

impl LaunchGrant {
    fn unavailable_session(snapshot: &WorkspaceSnapshot, s: &Session) -> Option<&'static str> {
        if snapshot
            .workspace
            .disabled_agent_kinds
            .contains(&s.agent_kind)
        {
            return Some("Enable this agent on the other computer.");
        }
        if s.status == SessionStatus::NotStarted && !crate::agents::session_should_resume(s) {
            return None;
        }
        let valid = s
            .native_session_ref
            .as_ref()
            .filter(|native| native.kind == s.agent_kind)
            .and_then(|native| native.session_id.as_deref())
            .is_some_and(|id| {
                !id.is_empty()
                    && id.len() <= 256
                    && !id.starts_with('-')
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            });
        (!valid).then_some("The saved conversation ID is missing or invalid. Check this session on the other computer.")
    }

    fn resume_offer(
        &self,
        snapshot: &WorkspaceSnapshot,
        s: &Session,
        exe: &Path,
    ) -> Option<Resume> {
        if s.status == SessionStatus::Running
            || !snapshot.can_run(s)
            || !exe.is_absolute()
            || !s.cwd.is_absolute()
            || !s.cwd.is_dir()
            || Self::unavailable_session(snapshot, s).is_some()
        {
            return None;
        }
        let topic = snapshot.focuses.iter().find(|t| t.id == s.focus_id)?;
        let fields = serde_json::to_vec(&(
            "resume",
            s.id,
            &s.native_session_ref,
            s.launch_mode,
            s.status,
            s.focus_id,
            topic.project_id,
            &s.cwd,
            exe,
            snapshot.workspace.default_launch_policy,
            topic.default_launch_policy,
            s.launch_policy_override,
            &s.state_timeline,
            s.latest_activity.as_ref().map(|a| &a.updated_at),
        ))
        .ok()?;
        Some(Resume {
            session_id: s.id,
            revision: Uuid::from_slice(&self.fingerprint(&fields)[..16])
                .ok()?
                .to_string(),
        })
    }

    pub fn resumes(&self, snapshot: &WorkspaceSnapshot) -> Vec<Resume> {
        let mut offers = vec![];
        for adapter in built_in_adapters() {
            let Ok(exe) = require_detected(adapter.as_ref()) else {
                continue;
            };
            offers.extend(
                snapshot
                    .sessions
                    .iter()
                    .filter(|s| s.agent_kind == adapter.kind())
                    .filter_map(|s| self.resume_offer(snapshot, s, &exe)),
            );
        }
        offers
    }

    // Give the viewer an actionable reason without exposing the owner's
    // filesystem, CLI arguments or native conversation identifiers.
    pub fn explain_unavailable(
        &self,
        snapshot: &WorkspaceSnapshot,
        control: &mut reverie_peer::Control,
    ) {
        use reverie_peer::Unavailable;
        use std::collections::HashSet;
        let adapters = built_in_adapters();
        let topics: HashSet<_> = control.targets.iter().map(|t| t.topic_id).collect();
        let available: HashSet<_> = control
            .runs
            .iter()
            .map(|r| r.session_id)
            .chain(control.resumes.iter().map(|r| r.session_id))
            .collect();
        for t in &snapshot.focuses {
            if t.archived || topics.contains(&t.id) {
                continue;
            }
            if t.project_id
                .is_some_and(|id| !snapshot.projects.iter().any(|p| p.id == id && !p.archived))
            {
                continue;
            }
            let reason = if t
                .project_id
                .is_some_and(|id| Self::folder(snapshot, id).is_none())
            {
                "The project folder is missing on the other computer."
            } else {
                "Install or enable an agent on the other computer."
            };
            control.unavailable.push(Unavailable {
                topic_id: Some(t.id),
                session_id: None,
                reason: reason.into(),
            });
        }
        for s in &snapshot.sessions {
            if available.contains(&s.id) || !snapshot.can_run(s) {
                continue;
            }
            if s.status == SessionStatus::Running {
                continue;
            }
            let reason = if !s.cwd.is_absolute() || !s.cwd.is_dir() {
                "The session folder is missing on the other computer."
            } else if let Some(issue) = Self::unavailable_session(snapshot, s) {
                issue
            } else if !control.targets.iter().any(|t| {
                t.topic_id == s.focus_id
                    && adapters
                        .iter()
                        .any(|a| a.kind() == s.agent_kind && a.display_name() == t.agent)
            }) {
                "Check that this agent is installed and the project folder is available on the other computer."
            } else {
                "The other computer is still resolving this session. Try again shortly."
            };
            control.unavailable.push(Unavailable {
                topic_id: None,
                session_id: Some(s.id),
                reason: reason.into(),
            });
        }
    }

    pub fn prepare_resume(
        &self,
        snapshot: &WorkspaceSnapshot,
        session_id: Uuid,
        revision: &str,
    ) -> Result<AgentLaunch> {
        let session = snapshot
            .sessions
            .iter()
            .find(|s| s.id == session_id)
            .context("Missing session")?;
        let adapter = built_in_adapters()
            .into_iter()
            .find(|a| a.kind() == session.agent_kind)
            .context("Agent unavailable")?;
        let exe = require_detected(adapter.as_ref())?;
        let current = self
            .resume_offer(snapshot, session, &exe)
            .context("Resume unavailable")?;
        ensure!(
            current.revision == revision && session.cwd.is_dir(),
            "Session changed"
        );
        WorkspaceService::prepare_launch(snapshot, session, adapter.as_ref(), exe, 120, 32, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AgentKind, Focus, NativeSessionRef, Project, Workspace,
        domain::{LaunchPolicy, PermissionMode},
    };
    #[test]
    fn resume_is_specific_to_the_native_conversation_and_owner_policy() {
        let root = tempfile::tempdir().unwrap();
        let project = Project::new("Project", root.path().into());
        let topic = Focus::for_project(project.id, "Work", 0);
        let mut session = Session::new(topic.id, "Work", AgentKind::CodexCli, root.path().into());
        session.status = SessionStatus::Restorable;
        let mut snapshot = WorkspaceSnapshot {
            workspace: Workspace::new("Workspace", "General"),
            projects: vec![project],
            focuses: vec![topic],
            sessions: vec![session],
        };
        let grant = LaunchGrant::new(&[7; 32]);
        let offer = |s: &WorkspaceSnapshot| {
            grant.resume_offer(s, &s.sessions[0], &root.path().join("codex"))
        };
        assert!(offer(&snapshot).is_none());
        snapshot.sessions[0].native_session_ref = Some(NativeSessionRef::codex("original", None));
        let original = offer(&snapshot).unwrap();
        snapshot.sessions[0].native_session_ref =
            Some(NativeSessionRef::codex("replacement", None));
        assert_ne!(original.revision, offer(&snapshot).unwrap().revision);
        snapshot.sessions[0].status = SessionStatus::Running;
        assert!(offer(&snapshot).is_none());
        snapshot.sessions[0].status = SessionStatus::Exited;
        snapshot.sessions[0].launch_policy_override = Some(LaunchPolicy {
            permission: Some(PermissionMode::Bypass),
            sandbox: None,
        });
        assert!(offer(&snapshot).is_some());
        snapshot.sessions[0].native_session_ref = None;
        assert!(offer(&snapshot).is_none());
        snapshot.sessions[0].status = SessionStatus::NotStarted;
        assert!(offer(&snapshot).is_some());
        snapshot.sessions[0].launch_mode = crate::domain::LaunchMode::Resume;
        assert!(offer(&snapshot).is_none());
    }
}
