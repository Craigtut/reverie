use super::*;
use serde_json::json;
use tempfile::tempdir;

fn live() -> Viewing {
    let project = Uuid::new_v4();
    let topic = Uuid::new_v4();
    let session = Uuid::new_v4();
    let workspace: Workspace = serde_json::from_value(json!({
        "machineId": Uuid::new_v4(),
        "projects": [{"id":project, "name":"Sample"}],
        "topics": [{"id":topic, "projectId":project, "title":"Research", "launchPolicy":{"permission":"bypass"}}],
        "sessions": [{
            "id":session, "topicId":topic, "title":"Review outline", "agent":"Codex CLI",
            "customTitle":true, "status":"Running", "activity":"awaiting_permission",
            "updatedAt":"2026-12-15T10:01:00Z", "flaggedAt":"flag-marker"
        }],
        "control":{
            "connection":Uuid::new_v4(), "runs":[], "resumes":[], "targets":[], "unavailable":[],
            "approvals":[{"sessionId":session, "terminalId":Uuid::new_v4(),
            "requestId":"request-marker","toolName":"tool-marker","displaySummary":"private-marker"}]
        }
    })).unwrap();
    Viewing {
        phase: Phase::Online,
        workspace: Some(workspace),
        ..Default::default()
    }
}

#[test]
fn restart_returns_names_only_until_first_fresh_workspace() {
    let dir = tempdir().unwrap();
    let id = Uuid::new_v4();
    let mut cache = PreviewCache::new(dir.path().into());
    let mut online = live();
    assert!(cache.update([(id, &online)].into_iter(), 100).is_empty());
    let path = cache.path(id);
    let file = fs::read_to_string(&path).unwrap();
    for excluded in [
        "control",
        "approval",
        "activity",
        "marker",
        "updatedAt",
        "Running",
        "status",
        "launchPolicy",
        "machineId",
        "bypass",
        "terminalId",
    ] {
        assert!(!file.contains(excluded));
    }
    online.workspace.as_mut().unwrap().control = None;
    cache.update([(id, &online)].into_iter(), 110);
    assert_eq!(fs::read_to_string(&path).unwrap(), file);
    drop(cache);
    let mut cache = PreviewCache::new(dir.path().into());
    let waiting = Viewing {
        phase: Phase::Connecting,
        ..Default::default()
    };
    let saved = cache.update([(id, &waiting)].into_iter(), 120);
    let preview = &saved[&id];
    assert_eq!(preview.saved_at, 100);
    assert_eq!(preview.sessions[0].title, "Review outline");
    assert_eq!(preview.topics[0].title, "Research");
    assert_eq!(preview.projects[0].name, "Sample");
    online.workspace.as_mut().unwrap().sessions.clear();
    assert!(cache.update([(id, &online)].into_iter(), 130).is_empty());
    let offline = Viewing::default();
    assert!(
        cache.update([(id, &offline)].into_iter(), 140)[&id]
            .sessions
            .is_empty()
    );
    assert!(!fs::read_to_string(path).unwrap().contains("Review outline"));
}

#[test]
fn removal_reset_and_repair_never_restore_an_old_pairing() {
    let dir = tempdir().unwrap();
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let new = Uuid::new_v4();
    let mut cache = PreviewCache::new(dir.path().into());
    let online = live();
    cache.update([(a, &online), (b, &online)].into_iter(), 100);
    let path = cache.path(a);
    let staged = path.with_extension("pending");
    fs::copy(&path, &staged).unwrap();
    fs::copy(&path, cache.path(new)).unwrap();
    cache.forget(a).unwrap();
    assert!(!path.exists() && !staged.exists());
    let mut cache = PreviewCache::new(dir.path().into());
    let offline = Viewing::default();
    let result = cache.update([(b, &offline), (new, &offline)].into_iter(), 101);
    assert_eq!(result.len(), 1);
    assert!(result.contains_key(&b));
    assert!(!cache.path(new).exists());
    let unrelated = dir.path().join("unrelated");
    fs::write(&unrelated, b"keep").unwrap();
    PreviewCache::clear(dir.path()).unwrap();
    assert!(unrelated.exists());
    assert!(!cache.path(b).exists());
}

#[test]
fn stale_untrusted_corrupt_and_abandoned_records_are_discarded() {
    let dir = tempdir().unwrap();
    let id = Uuid::new_v4();
    let online = live();
    let offline = Viewing::default();
    let open = || PreviewCache::new(dir.path().into());
    let path = open().path(id);
    for phase in [Phase::Blocked, Phase::Incompatible] {
        let mut cache = open();
        cache.update([(id, &online)].into_iter(), 100);
        let denied = Viewing {
            phase,
            ..Default::default()
        };
        assert!(cache.update([(id, &denied)].into_iter(), 101).is_empty());
        assert!(!path.exists());
    }
    for bytes in [b"{".to_vec(), vec![b' '; LIMIT as usize + 1]] {
        fs::write(&path, bytes).unwrap();
        assert!(open().update([(id, &offline)].into_iter(), 101).is_empty());
        assert!(!path.exists());
    }
    for now in [99, 100 + WEEK] {
        open().update([(id, &online)].into_iter(), 100);
        assert!(open().update([(id, &offline)].into_iter(), now).is_empty());
        assert!(!path.exists());
    }
    open().update([(id, &online)].into_iter(), 100);
    open().update(std::iter::empty(), 101);
    assert!(!path.exists());
}
