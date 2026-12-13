//! Both local and remote Cortex cards use the current owner-side question.
//! Publish exactly one complete decision file even when both screens respond.
use reverie_core::{
    AgentKind, Session,
    activity::{ActivityState, ActivityStatus, PermissionRequest},
    approval::ApprovalDecision,
};
use std::{io::Write, path::PathBuf};

fn component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 192
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

fn target(session: &Session, question: &PermissionRequest) -> Option<PathBuf> {
    if session.agent_kind != AgentKind::CortexCode || !component(&question.id) {
        return None;
    }
    let native = session.native_session_ref.as_ref()?.session_id.as_ref()?;
    if !component(native) {
        return None;
    }
    let root = super::cortex_home_dir().ok()?.join("sessions").join(native);
    let file = crate::session_files::read(&root.join("activity/state.json")).ok()?;
    if file.metadata().ok()?.len() > 1024 * 1024 {
        return None;
    }
    let state: ActivityState = serde_json::from_reader(std::io::BufReader::new(file)).ok()?;
    let path = root.join("control").join(format!("{}.json", question.id));
    (state.session_id == *native
        && state.status == ActivityStatus::AwaitingPermission
        && state.awaiting_permission.as_ref() == Some(question)
        && !path.try_exists().ok()?)
    .then_some(path)
}

pub(crate) fn cortex_question_pending(session: &Session, question: &PermissionRequest) -> bool {
    target(session, question).is_some()
}

pub(crate) fn answer_cortex_question(
    session: &Session,
    question: &PermissionRequest,
    decision: ApprovalDecision,
) -> bool {
    let Some(path) = target(session, question) else {
        return false;
    };
    publish(&path, decision)
}

fn publish(path: &std::path::Path, decision: ApprovalDecision) -> bool {
    let Some(dir) = path.parent() else {
        return false;
    };
    let body = match decision {
        ApprovalDecision::Allow => br#"{"decision":"allow"}"#.as_slice(),
        ApprovalDecision::Deny => br#"{"decision":"deny"}"#.as_slice(),
    };
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let temp = dir.join(format!(".{}.pending", uuid::Uuid::new_v4()));
        let mut file = std::fs::File::create_new(&temp)?;
        let result = file.write_all(body).and_then(|_| {
            drop(file);
            std::fs::hard_link(&temp, path)
        });
        let _ = std::fs::remove_file(&temp);
        result
    };
    write().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simultaneous_decisions_publish_one_complete_answer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("question.json");
        let (allow, deny) = std::thread::scope(|scope| {
            let first = scope.spawn(|| publish(&path, ApprovalDecision::Allow));
            let second = scope.spawn(|| publish(&path, ApprovalDecision::Deny));
            (first.join().unwrap(), second.join().unwrap())
        });
        assert_ne!(allow, deny);
        let body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(body["decision"], if allow { "allow" } else { "deny" });
    }
}
