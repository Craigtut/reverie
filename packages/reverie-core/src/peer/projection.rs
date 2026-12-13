//! The peer can see display labels and lifecycle state for the active graph.
//! Keep this allowlist independent of the serialized local workspace.
use std::collections::HashSet;

use reverie_peer::{Project, Session, Topic, Workspace};
use uuid::Uuid;

use crate::agents::{ClaudeCodeAdapter, CodexCliAdapter, CortexAdapter};
use crate::{AgentAdapter, AgentKind, SessionStatus, WorkspaceSnapshot};

pub(super) fn project(machine_id: Uuid, snapshot: &WorkspaceSnapshot) -> Workspace {
    let projects: Vec<_> = snapshot
        .projects
        .iter()
        .filter(|p| !p.archived)
        .map(|p| Project {
            id: p.id,
            name: label(&p.name),
        })
        .collect();
    let project_ids: HashSet<_> = projects.iter().map(|p| p.id).collect();

    // General has no project. All other topics need a visible parent.
    let topics: Vec<_> = snapshot
        .focuses
        .iter()
        .filter(|f| !f.archived && f.project_id.is_none_or(|id| project_ids.contains(&id)))
        .map(|f| Topic {
            launch_policy: f
                .default_launch_policy
                .unwrap_or_default()
                .inherit(snapshot.workspace.default_launch_policy),
            id: f.id,
            project_id: f.project_id,
            title: label(&f.title),
        })
        .collect();
    let topic_ids: HashSet<_> = topics.iter().map(|t| t.id).collect();

    let sessions = snapshot
        .sessions
        .iter()
        .filter(|s| !s.archived && topic_ids.contains(&s.focus_id))
        .map(|s| Session {
            launch_policy_override: s.launch_policy_override,
            id: s.id,
            activity: s.latest_activity.as_ref().and_then(|a| {
                serde_json::to_value(a.status)
                    .ok()?
                    .as_str()
                    .map(str::to_owned)
            }),
            updated_at: s
                .latest_activity
                .as_ref()
                .map(|a| label(&a.updated_at))
                .or_else(|| s.state_timeline.created_at.as_deref().map(label)),
            topic_id: s.focus_id,
            custom_title: s.custom_title.is_some(),
            working_since: s.state_timeline.working_since.as_deref().map(label),
            resting_since: s.state_timeline.resting_since.as_deref().map(label),
            last_viewed_at: s.last_viewed_at.as_deref().map(label),
            flagged_at: s.flagged_at.as_deref().map(label),
            set_aside_at: s.set_aside_at.as_deref().map(label),
            title: label(s.custom_title.as_deref().unwrap_or(&s.title)),
            agent: match s.agent_kind {
                AgentKind::ClaudeCode => ClaudeCodeAdapter.display_name(),
                AgentKind::CodexCli => CodexCliAdapter.display_name(),
                AgentKind::CortexCode => CortexAdapter.display_name(),
            }
            .to_owned(),
            status: match s.status {
                SessionStatus::NotStarted => "Not started",
                SessionStatus::Running => "Running",
                SessionStatus::Exited => "Exited",
                SessionStatus::Restorable => "Restorable",
                SessionStatus::RestoreFailed => "Restore failed",
            }
            .to_owned(),
        })
        .collect();

    Workspace {
        control: None,
        machine_id,
        projects,
        topics,
        sessions,
    }
}

fn label(value: &str) -> String {
    let text: String = value
        .chars()
        .take(160)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    match text.trim() {
        "" => "Untitled".to_owned(),
        title => title.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Focus;

    #[test]
    fn only_visible_sessions_with_complete_ancestry_reach_the_peer() {
        let machine_id = Uuid::new_v4();
        let active = crate::Project::new("Work", "/private/work".into());
        let mut archived = crate::Project::new("Old", "/private/old".into());
        archived.archived = true;
        let topic = Focus::for_project(active.id, "Plans", 0);
        let general = Focus::general("General", 0);
        let hidden = Focus::for_project(archived.id, "Hidden", 0);
        let mut closed = Focus::for_project(active.id, "Closed", 1);
        closed.archived = true;
        let orphan = Focus::for_project(Uuid::new_v4(), "Orphan", 0);
        let session =
            |id| crate::Session::new(id, "Automatic", AgentKind::CodexCli, "/private".into());
        let mut pinned = session(topic.id);
        pinned.custom_title = Some("My\nplan".into());
        pinned.status = SessionStatus::Running;
        let mut retired = session(general.id);
        retired.archived = true;
        let scratch = session(general.id);
        let snapshot = WorkspaceSnapshot {
            workspace: crate::Workspace::new("Local", "General"),
            projects: vec![archived, active],
            sessions: vec![
                pinned,
                session(hidden.id),
                retired,
                session(orphan.id),
                session(closed.id),
                session(Uuid::new_v4()),
                scratch,
            ],
            focuses: vec![general, hidden, topic, orphan, closed],
        };

        let view = project(machine_id, &snapshot);
        assert_eq!(view.machine_id, machine_id);
        assert_eq!(view.projects.len(), 1);
        assert_eq!(view.projects[0].name, "Work");
        assert_eq!(view.topics.len(), 2);
        assert_eq!(view.topics[0].project_id, None);
        assert_eq!(view.topics[1].project_id, Some(view.projects[0].id));
        assert_eq!(view.sessions.len(), 2);
        assert_eq!(view.sessions[0].topic_id, view.topics[1].id);
        assert_eq!(view.sessions[0].title, "My plan");
        assert_eq!(view.sessions[0].agent, "Codex CLI");
        assert_eq!(view.sessions[0].status, "Running");
        assert_eq!(view.sessions[1].topic_id, view.topics[0].id);
        assert_eq!(view.sessions[1].title, "Automatic");
    }
}
