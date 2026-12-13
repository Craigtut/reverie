//! The owner offers ordinary launches across its projects and rechecks each
//! choice at reservation. No peer can override the local launch policy.
use crate::{
    AgentAdapter, Session, WorkspaceService, WorkspaceSnapshot,
    agents::{built_in_adapters, require_detected},
    domain::{Focus, LaunchPolicy, PermissionMode, SandboxMode},
    workspace_service::AgentLaunch,
};
use anyhow::{Context, Result, ensure};
use reverie_peer::{Action, MAX_PROMPT_BYTES, Target};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub struct LaunchGrant {
    secret: [u8; 32],
}
impl LaunchGrant {
    pub fn new(identity: &[u8; 32]) -> Self {
        Self {
            secret: Sha256::new()
                .chain_update(b"reverie peer operations v2")
                .chain_update(identity)
                .finalize()
                .into(),
        }
    }

    // Hash a fixed-size digest with an owner-only installation secret so a
    // database copy cannot be used to check guesses about a prompt or path.
    pub(super) fn fingerprint(&self, data: &[u8]) -> Vec<u8> {
        Sha256::new()
            .chain_update(self.secret)
            .chain_update(Sha256::digest(data))
            .finalize()
            .to_vec()
    }

    pub fn digest(&self, action: &Action) -> Result<Vec<u8>> {
        Ok(self.fingerprint(&serde_json::to_vec(action)?))
    }

    pub fn approval_revision(
        &self,
        run: reverie_peer::Run,
        request: &crate::activity::PermissionRequest,
    ) -> Result<String> {
        let fields = serde_json::to_vec(&("approval", run, request))?;
        Ok(Uuid::from_slice(&self.fingerprint(&fields)[..16])?.to_string())
    }

    fn folder(snapshot: &WorkspaceSnapshot, id: Uuid) -> Option<&Path> {
        snapshot
            .projects
            .iter()
            .find(|p| !p.archived && p.id == id && p.path.is_absolute() && p.path.is_dir())
            .map(|p| p.path.as_path())
    }

    fn policy(&self, snapshot: &WorkspaceSnapshot, topic: &Focus) -> Option<LaunchPolicy> {
        if topic.archived {
            return None;
        }
        let policy = topic
            .default_launch_policy
            .unwrap_or_default()
            .inherit(snapshot.workspace.default_launch_policy);
        (policy.permission != Some(PermissionMode::Bypass)
            && policy.sandbox != Some(SandboxMode::Off))
        .then_some(policy)
    }

    fn executable(snapshot: &WorkspaceSnapshot, adapter: &dyn AgentAdapter) -> Option<PathBuf> {
        // Never type a prompt into a terminal that might be awaiting trust.
        if !adapter.supports_initial_prompt_arg()
            || snapshot
                .workspace
                .disabled_agent_kinds
                .contains(&adapter.kind())
        {
            return None;
        }
        let exe = require_detected(adapter).ok()?;
        exe.is_absolute().then_some(exe)
    }

    fn offer(
        &self,
        snapshot: &WorkspaceSnapshot,
        path: &Path,
        topic: &Focus,
        adapter: &dyn AgentAdapter,
        exe: &Path,
    ) -> Option<Target> {
        let policy = self.policy(snapshot, topic)?;
        let fields = serde_json::to_vec(&(
            topic.project_id?,
            path,
            path.canonicalize().ok()?,
            topic.id,
            adapter.kind(),
            exe,
            policy,
        ))
        .ok()?;
        let revision = self.fingerprint(&fields);
        Some(Target {
            topic_id: topic.id,
            agent: adapter.display_name().to_owned(),
            policy_revision: Uuid::from_slice(&revision[..16]).ok()?.to_string(),
        })
    }

    pub fn targets(&self, snapshot: &WorkspaceSnapshot) -> Vec<Target> {
        let mut targets = vec![];
        for adapter in built_in_adapters() {
            let Some(exe) = Self::executable(snapshot, adapter.as_ref()) else {
                continue;
            };
            targets.extend(snapshot.focuses.iter().filter_map(|topic| {
                self.offer(
                    snapshot,
                    Self::folder(snapshot, topic.project_id?)?,
                    topic,
                    adapter.as_ref(),
                    &exe,
                )
            }));
        }
        targets
    }

    pub fn prepare(
        &self,
        snapshot: &WorkspaceSnapshot,
        action: &Action,
    ) -> Result<(Session, AgentLaunch)> {
        let Action::Create {
            project_id,
            topic_id,
            agent,
            policy_revision,
            prompt,
        } = action
        else {
            anyhow::bail!("Expected a launch.")
        };
        ensure!(
            !prompt.trim().is_empty() && prompt.len() <= MAX_PROMPT_BYTES && !prompt.contains('\0'),
            "Invalid launch request."
        );
        let cwd = Self::folder(snapshot, *project_id).context("Project folder changed.")?;
        let topic = snapshot
            .focuses
            .iter()
            .find(|t| t.id == *topic_id && t.project_id == Some(*project_id))
            .context("Unknown topic.")?;
        let adapter = built_in_adapters()
            .into_iter()
            .find(|a| a.display_name() == agent)
            .context("Unknown agent.")?;
        let exe = Self::executable(snapshot, adapter.as_ref()).context("Agent unavailable.")?;
        let target = self
            .offer(snapshot, cwd, topic, adapter.as_ref(), &exe)
            .context("Topic unavailable.")?;
        ensure!(
            target.policy_revision == *policy_revision,
            "Launch policy changed."
        );
        let mut session = WorkspaceService::new_session(
            snapshot,
            *topic_id,
            format!("Remote · {agent}"),
            adapter.kind(),
            cwd.to_owned(),
            None,
        );
        // Distinguish concurrent launches without copying prompt text into
        // the workspace projection.
        session
            .title
            .push_str(&format!(" · {}", &session.id.simple().to_string()[..6]));
        // Keep even a flag or subcommand name in the positional prompt.
        // Hook arguments are appended later, so an option terminator here
        // would make those arguments part of the prompt too.
        let input = format!("Request from a paired device\n\n{prompt}");
        let launch = WorkspaceService::prepare_launch(
            snapshot,
            &session,
            adapter.as_ref(),
            exe,
            120,
            32,
            Some(input),
        )?;
        Ok((session, launch))
    }

    pub fn can_control(&self, snapshot: &WorkspaceSnapshot, session_id: Uuid) -> bool {
        snapshot
            .sessions
            .iter()
            .find(|s| s.id == session_id)
            .is_some_and(|session| self.can_control_session(snapshot, session))
    }

    pub(super) fn can_control_session(
        &self,
        snapshot: &WorkspaceSnapshot,
        session: &Session,
    ) -> bool {
        let Some(topic) = snapshot.focuses.iter().find(|t| t.id == session.focus_id) else {
            return false;
        };
        let Some(policy) = self.policy(snapshot, topic) else {
            return false;
        };
        let effective = session
            .launch_policy_override
            .unwrap_or_default()
            .inherit(policy);
        effective.permission != Some(PermissionMode::Bypass)
            && effective.sandbox != Some(SandboxMode::Off)
            && snapshot.can_run(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Project, Workspace, agents::CodexCliAdapter};

    #[test]
    fn offers_follow_the_project_folder_and_effective_owner_policy() {
        let folder = tempfile::tempdir().unwrap();
        let project = Project::new("Shared", folder.path().to_path_buf());
        let project_id = project.id;
        let topic = Focus::for_project(project.id, "Work", 0);
        let mut snapshot = WorkspaceSnapshot {
            workspace: Workspace::new("Test", "General"),
            projects: vec![project],
            focuses: vec![topic],
            sessions: vec![],
        };
        let grant = LaunchGrant::new(&[1; 32]);
        let revision = |s: &WorkspaceSnapshot| {
            grant
                .offer(
                    s,
                    LaunchGrant::folder(s, project_id)?,
                    &s.focuses[0],
                    &CodexCliAdapter,
                    Path::new("codex"),
                )
                .map(|t| t.policy_revision)
        };
        let first = revision(&snapshot).unwrap();
        snapshot.workspace.default_launch_policy.permission = Some(PermissionMode::Bypass);
        assert!(revision(&snapshot).is_none());
        snapshot.focuses[0].default_launch_policy = Some(LaunchPolicy {
            permission: Some(PermissionMode::Ask),
            sandbox: None,
        });
        assert_ne!(revision(&snapshot).unwrap(), first);
        snapshot.workspace.default_launch_policy.sandbox = Some(SandboxMode::Off);
        assert!(revision(&snapshot).is_none());
        snapshot.workspace.default_launch_policy.sandbox = Some(SandboxMode::On);
        snapshot.focuses[0].project_id = None;
        assert!(revision(&snapshot).is_none());
        snapshot.focuses[0].project_id = Some(project_id);
        let previous = revision(&snapshot).unwrap();
        let moved = tempfile::tempdir().unwrap();
        snapshot.projects[0].path = moved.path().to_owned();
        assert_ne!(revision(&snapshot).unwrap(), previous);
    }
}
