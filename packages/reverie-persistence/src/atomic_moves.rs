use super::*;
use reverie_core::WorkspaceService;
use std::sync::Arc;

fn seeded() -> Arc<SqliteWorkspaceRepository> {
    let repo = Arc::new(SqliteWorkspaceRepository::open_in_memory().unwrap());
    repo.ensure_seeded(&Workspace::new("Local", "General"))
        .unwrap();
    repo
}

#[test]
fn reorder_rolls_back_when_the_second_update_fails() {
    let repo = seeded();
    let service = WorkspaceService::new(repo.clone());
    let mut a = Project::new("A", "/a".into());
    let mut b = Project::new("B", "/b".into());
    a.sort_order = 1;
    b.sort_order = 2;
    repo.upsert_project(&a).unwrap();
    repo.upsert_project(&b).unwrap();
    repo.conn()
        .unwrap()
        .execute_batch(
            "CREATE TEMP TRIGGER interrupt BEFORE UPDATE OF sort_order ON projects
         WHEN NEW.sort_order = 10 BEGIN SELECT RAISE(ABORT, 'interrupt'); END;",
        )
        .unwrap();
    assert!(service.reorder_projects(vec![b.id, a.id]).is_err());
    assert_eq!(repo.load_snapshot().unwrap().projects[1].sort_order, 2);
    repo.conn()
        .unwrap()
        .execute_batch("DROP TRIGGER interrupt")
        .unwrap();
    let snapshot = service.reorder_projects(vec![b.id, a.id]).unwrap();
    assert_eq!(snapshot.projects[0].id, b.id);
    assert_eq!(snapshot.projects[1].sort_order, 10);
}

#[test]
fn session_move_commits_parent_and_reordered_neighbors_together() {
    let repo = seeded();
    let service = WorkspaceService::new(repo.clone());
    let source = Focus::general("Source", 0);
    let dest = Focus::general("Destination", 10);
    repo.upsert_focus(&source).unwrap();
    repo.upsert_focus(&dest).unwrap();
    service.reorder_focuses(vec![dest.id, source.id]).unwrap();
    assert_eq!(repo.load_snapshot().unwrap().focuses[0].id, dest.id);
    let [a, b, moved] = [dest.id, dest.id, source.id].map(|parent| {
        let s = Session::new(parent, "S", AgentKind::CortexCode, "/repo".into());
        repo.upsert_session(&s).unwrap();
        s.id
    });
    service.reorder_sessions(vec![b, a]).unwrap();
    repo.conn()
        .unwrap()
        .execute_batch(
            "CREATE TEMP TRIGGER interrupt BEFORE UPDATE OF sort_order ON sessions
         WHEN NEW.sort_order = 20 BEGIN SELECT RAISE(ABORT, 'interrupt'); END;",
        )
        .unwrap();
    assert!(service.move_session(moved, dest.id, 1).is_err());
    assert_eq!(
        repo.get_session(moved).unwrap().unwrap().focus_id,
        source.id
    );
    assert_eq!(repo.get_session(a).unwrap().unwrap().sort_order, 10);
    repo.conn()
        .unwrap()
        .execute_batch("DROP TRIGGER interrupt")
        .unwrap();
    let snapshot = service.move_session(moved, dest.id, 1).unwrap();
    assert_eq!(
        snapshot.sessions.iter().map(|s| s.id).collect::<Vec<_>>(),
        [b, moved, a]
    );
    assert!(snapshot.sessions.iter().all(|s| s.focus_id == dest.id));
}

#[test]
fn relocation_rolls_back_project_and_earlier_cwds() {
    let repo = seeded();
    let mut project = Project::new("Old", "/old".into());
    repo.upsert_project(&project).unwrap();
    let mut focus = Focus::general("Topic", 0);
    focus.project_id = Some(project.id);
    repo.upsert_focus(&focus).unwrap();
    let [a, b] = ["A", "B"].map(|title| {
        let s = Session::new(focus.id, title, AgentKind::CortexCode, "/old".into());
        repo.upsert_session(&s).unwrap();
        s.id
    });
    project.name = "New".into();
    project.path = "/new".into();
    let cwds = [(a, project.path.clone()), (b, project.path.clone())];
    repo.conn()
        .unwrap()
        .execute_batch(
            "CREATE TEMP TRIGGER interrupt BEFORE UPDATE OF cwd ON sessions
         WHEN OLD.title = 'B' BEGIN SELECT RAISE(ABORT, 'interrupt'); END;",
        )
        .unwrap();
    assert!(repo.relocate_project(&project, &cwds).is_err());
    let snapshot = repo.load_snapshot().unwrap();
    assert_eq!(snapshot.projects[0].name, "Old");
    assert_eq!(snapshot.projects[0].path, Path::new("/old"));
    assert!(snapshot.sessions.iter().all(|s| s.cwd == Path::new("/old")));
    repo.conn()
        .unwrap()
        .execute_batch("DROP TRIGGER interrupt")
        .unwrap();
    repo.relocate_project(&project, &cwds).unwrap();
    let snapshot = repo.load_snapshot().unwrap();
    assert_eq!(snapshot.projects[0].path, project.path);
    assert!(snapshot.sessions.iter().all(|s| s.cwd == project.path));
}
