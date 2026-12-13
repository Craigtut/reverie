//! The owner offers ordinary launches across its topics and rechecks each
//! choice at reservation. No peer can override the local launch policy.
use crate::{
    AgentAdapter, Session, WorkspaceService, WorkspaceSnapshot,
    agents::{built_in_adapters, require_detected},
    domain::{Focus, LaunchPolicy},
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

    pub(super) fn folder(snapshot: &WorkspaceSnapshot, id: Uuid) -> Option<&Path> {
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
        Some(policy)
    }

    fn executable(snapshot: &WorkspaceSnapshot, adapter: &dyn AgentAdapter) -> Option<PathBuf> {
        if snapshot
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
        topic: &Focus,
        adapter: &dyn AgentAdapter,
        exe: &Path,
    ) -> Option<(Target, Option<PathBuf>)> {
        let policy = self.policy(snapshot, topic)?;
        // Only a project-less topic can request a fresh scratch directory.
        // Missing or archived projects must never fall back to General.
        let folder = match topic.project_id {
            Some(id) => Some(Self::folder(snapshot, id)?.to_owned()),
            None => None,
        };
        let resolved = folder
            .as_ref()
            .map(|path| path.canonicalize())
            .transpose()
            .ok()?;
        let fields = serde_json::to_vec(&(
            topic.project_id,
            &folder,
            resolved,
            topic.id,
            adapter.kind(),
            exe,
            policy,
        ))
        .ok()?;
        let revision = self.fingerprint(&fields);
        let target = Target {
            topic_id: topic.id,
            agent: adapter.display_name().to_owned(),
            supports_initial_prompt: adapter.supports_initial_prompt_arg(),
            policy_revision: Uuid::from_slice(&revision[..16]).ok()?.to_string(),
        };
        Some((target, folder))
    }

    pub fn targets(&self, snapshot: &WorkspaceSnapshot) -> Vec<Target> {
        let mut targets = vec![];
        for adapter in built_in_adapters() {
            let Some(exe) = Self::executable(snapshot, adapter.as_ref()) else {
                continue;
            };
            targets.extend(snapshot.focuses.iter().filter_map(|topic| {
                self.offer(snapshot, topic, adapter.as_ref(), &exe)
                    .map(|(target, _)| target)
            }));
        }
        targets
    }

    pub fn prepare(
        &self,
        snapshot: &WorkspaceSnapshot,
        action: &Action,
        provision_general: impl FnOnce() -> Result<PathBuf>,
    ) -> Result<(Session, AgentLaunch)> {
        self.prepare_with(snapshot, action, provision_general, Self::executable)
    }

    fn prepare_with(
        &self,
        snapshot: &WorkspaceSnapshot,
        action: &Action,
        provision_general: impl FnOnce() -> Result<PathBuf>,
        executable: impl FnOnce(&WorkspaceSnapshot, &dyn AgentAdapter) -> Option<PathBuf>,
    ) -> Result<(Session, AgentLaunch)> {
        let Action::Create {
            project_id,
            topic_id,
            agent,
            policy_revision,
            launch_policy_override,
            prompt,
        } = action
        else {
            anyhow::bail!("Expected a launch.")
        };
        ensure!(
            prompt.len() <= MAX_PROMPT_BYTES && !prompt.contains('\0'),
            "Invalid launch request."
        );
        let topic = snapshot
            .focuses
            .iter()
            .find(|t| t.id == *topic_id && t.project_id == *project_id)
            .context("Unknown topic.")?;
        let adapter = built_in_adapters()
            .into_iter()
            .find(|a| a.display_name() == agent)
            .context("Unknown agent.")?;
        let exe = executable(snapshot, adapter.as_ref()).context("Agent unavailable.")?;
        let (target, folder) = self
            .offer(snapshot, topic, adapter.as_ref(), &exe)
            .context("Topic unavailable.")?;
        ensure!(
            target.policy_revision == *policy_revision,
            "Launch policy changed."
        );
        // Deferred PTY input could answer an unexpected trust question.
        ensure!(
            prompt.is_empty() || target.supports_initial_prompt,
            "This agent must start without a prompt."
        );
        let cwd = match folder {
            Some(path) => path,
            None => provision_general()?,
        };
        ensure!(cwd.is_absolute() && cwd.is_dir(), "Folder unavailable.");
        let session = WorkspaceService::new_session(
            snapshot,
            *topic_id,
            agent.clone(),
            adapter.kind(),
            cwd,
            *launch_policy_override,
        );
        // Keep even a flag or subcommand name in the positional prompt.
        // Hook arguments are appended later, so an option terminator here
        // would make those arguments part of the prompt too.
        let input = (!prompt.trim().is_empty())
            .then(|| format!("Request from a paired device\n\n{prompt}"));
        let launch = WorkspaceService::prepare_launch(
            snapshot,
            &session,
            adapter.as_ref(),
            exe,
            120,
            32,
            input,
        )?;
        Ok((session, launch))
    }

    pub fn can_control(&self, snapshot: &WorkspaceSnapshot, session_id: Uuid) -> bool {
        snapshot
            .sessions
            .iter()
            .any(|s| s.id == session_id && snapshot.can_run(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Project, Workspace,
        agents::{CodexCliAdapter, CortexAdapter},
        domain::{PermissionMode, SandboxMode},
    };

    #[test]
    fn general_uses_owner_scratch_only_after_rechecking_the_offer() {
        let scratch = tempfile::tempdir().unwrap();
        let exe = scratch.path().join("agent");
        let snapshot = WorkspaceSnapshot {
            workspace: Workspace::new("Test", "General"),
            projects: vec![],
            focuses: vec![Focus::general("General", 0)],
            sessions: vec![],
        };
        let grant = LaunchGrant::new(&[2; 32]);
        let create = |adapter: &dyn AgentAdapter, prompt: &str| {
            let (target, folder) = grant
                .offer(&snapshot, &snapshot.focuses[0], adapter, &exe)
                .unwrap();
            assert!(folder.is_none());
            Action::Create {
                launch_policy_override: None,
                project_id: None,
                topic_id: target.topic_id,
                agent: target.agent,
                policy_revision: target.policy_revision,
                prompt: prompt.to_owned(),
            }
        };
        let detect = |_: &WorkspaceSnapshot, _: &dyn AgentAdapter| Some(exe.clone());
        let reject = |action: &Action| {
            assert!(
                grant
                    .prepare_with(&snapshot, action, || panic!("scratch allocated"), detect)
                    .is_err()
            );
        };
        reject(&create(&CortexAdapter, "y"));
        let mut stale = create(&CortexAdapter, "");
        if let Action::Create {
            policy_revision, ..
        } = &mut stale
        {
            policy_revision.clear();
        }
        reject(&stale);
        let mut mismatch = create(&CodexCliAdapter, "");
        if let Action::Create { project_id, .. } = &mut mismatch {
            *project_id = Some(Uuid::new_v4());
        }
        reject(&mismatch);

        let provision = || Ok(scratch.path().to_owned());
        let cortex = create(&CortexAdapter, "");
        assert!(
            grant
                .prepare_with(&snapshot, &cortex, || anyhow::bail!("unavailable"), detect)
                .is_err()
        );
        let (session, launch) = grant
            .prepare_with(&snapshot, &cortex, provision, detect)
            .unwrap();
        assert_eq!(session.cwd, scratch.path());
        assert_eq!(launch.spec.command.cwd, session.cwd);
        assert!(launch.spec.initial_input.is_none());

        let codex = create(&CodexCliAdapter, "--help");
        let (_, launch) = grant
            .prepare_with(&snapshot, &codex, provision, detect)
            .unwrap();
        assert!(launch.spec.initial_input.is_none());
        assert_eq!(
            launch.spec.command.args.last().unwrap(),
            "Request from a paired device\n\n--help"
        );
    }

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
                .offer(s, &s.focuses[0], &CodexCliAdapter, Path::new("codex"))
                .map(|(t, _)| t.policy_revision)
        };
        let first = revision(&snapshot).unwrap();
        snapshot.workspace.default_launch_policy.permission = Some(PermissionMode::Bypass);
        let elevated = revision(&snapshot).unwrap();
        assert_ne!(first, elevated);
        let make = |launch_policy_override| Action::Create {
            project_id: Some(project_id),
            topic_id: snapshot.focuses[0].id,
            agent: CodexCliAdapter.display_name().into(),
            policy_revision: elevated.clone(),
            prompt: String::new(),
            launch_policy_override,
        };
        let prepare = |policy| {
            grant
                .prepare_with(
                    &snapshot,
                    &make(policy),
                    || panic!("not General"),
                    |_, _| Some(PathBuf::from("codex")),
                )
                .unwrap()
        };
        let (session, launch) = prepare(None);
        assert!(
            launch
                .spec
                .command
                .args
                .iter()
                .any(|a| a.contains("bypass"))
        );
        let (_, launch) = prepare(Some(LaunchPolicy {
            permission: Some(PermissionMode::Ask),
            sandbox: None,
        }));
        assert!(launch.spec.command.args.iter().any(|a| a == "on-request"));
        snapshot.sessions.push(session);
        assert!(grant.can_control(&snapshot, snapshot.sessions[0].id));
        snapshot.focuses[0].default_launch_policy = Some(LaunchPolicy {
            permission: Some(PermissionMode::Ask),
            sandbox: None,
        });
        assert_ne!(revision(&snapshot).unwrap(), first);
        snapshot.workspace.default_launch_policy.sandbox = Some(SandboxMode::Off);
        assert!(revision(&snapshot).is_some());
        snapshot.workspace.default_launch_policy.sandbox = Some(SandboxMode::On);
        snapshot.projects[0].archived = true;
        assert!(revision(&snapshot).is_none());
        snapshot.projects[0].archived = false;
        let project_revision = revision(&snapshot).unwrap();
        snapshot.focuses[0].project_id = None;
        assert_ne!(revision(&snapshot).unwrap(), project_revision);
        snapshot.focuses[0].project_id = Some(project_id);
        let previous = revision(&snapshot).unwrap();
        let moved = tempfile::tempdir().unwrap();
        snapshot.projects[0].path = moved.path().to_owned();
        assert_ne!(revision(&snapshot).unwrap(), previous);
    }
}
