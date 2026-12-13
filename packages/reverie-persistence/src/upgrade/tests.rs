use std::path::PathBuf;

use super::*;
use crate::{NativeSessionRef, SqliteWorkspaceRepository, WorkspaceRepository};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("reverie-upgrade-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> PathBuf {
        self.0.join("workspace-shell.v1.sqlite3")
    }

    fn backups(&self) -> Vec<PathBuf> {
        fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("workspace-before-")
            })
            .collect()
    }

    fn at_version(&self, version: usize) -> Connection {
        let db = Connection::open(self.path()).unwrap();
        for sql in &MIGRATIONS[..version] {
            db.execute_batch(sql).unwrap();
        }
        db.pragma_update(None, "user_version", version as i64)
            .unwrap();
        db
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn upgrade_captures_wal_and_reopens_without_copying_again() {
    let fixture = Fixture::new();
    let legacy = fixture.at_version(29);
    let session = Uuid::new_v4();
    let focus = Uuid::new_v4();
    let reference = NativeSessionRef::cortex("fixture-native-id", None);
    let encoded = serde_json::to_string(&reference).unwrap();
    let timeline = r#"{"createdAt":"2026-10-10T11:00:00Z","exitedAt":"2026-10-10T11:30:00Z"}"#;
    legacy
        .execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
        .unwrap();
    legacy
        .execute(
            "INSERT INTO workspace (id, name, general_label) VALUES (?1, 'Fixture', 'General')",
            [Uuid::new_v4().to_string()],
        )
        .unwrap();
    legacy
        .execute(
            "INSERT INTO focuses (id, title, sort_order, archived) VALUES (?1, 'Topic', 1, 0)",
            [focus.to_string()],
        )
        .unwrap();
    legacy.execute("INSERT INTO sessions
        (id, focus_id, title, agent_kind, cwd, launch_mode, status, archived, native_session_ref_json, state_timeline_json, custom_title)
        VALUES (?1, ?2, 'Session', 'cortex_code', '/tmp', 'new', 'restorable', 1, ?3, ?4, 'Pinned')",
        rusqlite::params![session.to_string(), focus.to_string(), encoded, timeline]).unwrap();

    // Keep the old connection open so the last committed records only exist in WAL.
    assert!(
        fs::metadata(fixture.path().with_extension("sqlite3-wal"))
            .unwrap()
            .len()
            > 32
    );
    for _ in 0..2 {
        let repo = SqliteWorkspaceRepository::open(fixture.path()).unwrap();
        let snapshot = repo.load_snapshot().unwrap();
        assert_eq!(version(&repo.conn().unwrap()).unwrap(), MIGRATIONS.len());
        let [saved] = snapshot.sessions.as_slice() else {
            panic!("expected one session")
        };
        assert_eq!(saved.id, session);
        assert_eq!(saved.focus_id, focus);
        assert_eq!(saved.custom_title.as_deref(), Some("Pinned"));
        assert!(saved.archived);
        assert_eq!(saved.native_session_ref.as_ref(), Some(&reference));
        assert_eq!(
            saved.state_timeline.exited_at.as_deref(),
            Some("2026-10-10T11:30:00Z")
        );
    }
    let backups = fixture.backups();
    assert_eq!(backups.len(), 1, "{backups:?}");
    let backup =
        Connection::open_with_flags(&backups[0], OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(version(&backup).unwrap(), 29);
    let original: (String, String) = backup
        .query_row(
            "SELECT native_session_ref_json, state_timeline_json FROM sessions WHERE id=?1",
            [session.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(original, (encoded, timeline.to_string()));
}

#[test]
fn failed_upgrade_rolls_back_every_pending_step_and_stamp() {
    let fixture = Fixture::new();
    let legacy = fixture.at_version(28);
    // v29 can complete, but v30 will fail after v29's destructive column changes.
    legacy
        .execute_batch("ALTER TABLE sessions ADD COLUMN set_aside_at TEXT")
        .unwrap();
    assert!(SqliteWorkspaceRepository::open(fixture.path()).is_err());
    assert_eq!(version(&legacy).unwrap(), 28);
    legacy
        .prepare("SELECT dangerous_mode_override FROM sessions")
        .unwrap();
    assert!(
        legacy
            .prepare("SELECT launch_policy_override FROM sessions")
            .is_err()
    );
    assert_eq!(fixture.backups().len(), 1);
}

#[test]
fn future_schema_is_refused_before_changing_journal_mode() {
    let fixture = Fixture::new();
    let db = Connection::open(fixture.path()).unwrap();
    db.pragma_update(None, "user_version", MIGRATIONS.len() as i64 + 1)
        .unwrap();
    drop(db);
    assert!(SqliteWorkspaceRepository::open(fixture.path()).is_err());
    assert!(fixture.backups().is_empty());
    let db = Connection::open(fixture.path()).unwrap();
    let journal: String = db
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal, "delete");
    assert_eq!(version(&db).unwrap(), MIGRATIONS.len() + 1);
}

#[test]
fn invalid_relationship_blocks_backup_publication_and_migration() {
    let fixture = Fixture::new();
    let legacy = fixture.at_version(29);
    legacy
        .execute_batch(
            "PRAGMA foreign_keys = OFF;
         INSERT INTO sessions (id, focus_id, title, agent_kind, cwd, launch_mode, status)
         VALUES ('session', 'missing', 'Fixture', 'cortex_code', '/tmp', 'new', 'not_started');",
        )
        .unwrap();
    assert!(SqliteWorkspaceRepository::open(fixture.path()).is_err());
    assert_eq!(version(&legacy).unwrap(), 29);
    assert!(legacy.prepare("SELECT set_aside_at FROM sessions").is_err());
    assert!(fixture.backups().is_empty());
}

#[test]
fn v30_upgrade_preserves_a_pending_stop_across_reopen() {
    use crate::{PeerKey, PeerRecord, PeerStatus};

    let fixture = Fixture::new();
    drop(fixture.at_version(30));
    let key = PeerKey {
        grant: Uuid::new_v4(),
        viewer: Uuid::new_v4(),
        operation: Uuid::new_v4(),
    };
    let mut record = PeerRecord {
        digest: vec![4; 32],
        subject: Uuid::new_v4(),
        terminal: Uuid::new_v4(),
        status: PeerStatus::Stopping,
    };
    {
        let repo = SqliteWorkspaceRepository::open(fixture.path()).unwrap();
        let _writer = repo.begin_write().unwrap();
        repo.reserve_peer_operation(&key, &record, None).unwrap();
    }
    let repo = SqliteWorkspaceRepository::open(fixture.path()).unwrap();
    assert_eq!(fixture.backups().len(), 1);
    assert_eq!(repo.peer_record(&key).unwrap(), Some(record.clone()));
    record.status = PeerStatus::Stopped;
    repo.finish_peer_operation(&key, record.status).unwrap();
    assert_eq!(repo.peer_record(&key).unwrap(), Some(record));
}

#[test]
fn v31_upgrade_preserves_receipts_and_rejects_replayed_edits() {
    use crate::{AgentKind, Focus, PeerKey, PeerRecord, PeerStatus, Session};
    let fixture = Fixture::new();
    let db = fixture.at_version(31);
    let key = PeerKey {
        grant: Uuid::new_v4(),
        viewer: Uuid::new_v4(),
        operation: Uuid::new_v4(),
    };
    let focus = Focus::general("General", 0);
    let mut session = Session::new(focus.id, "First", AgentKind::CodexCli, "/repo".into());
    let terminal = Uuid::new_v4();
    db.execute(
        "INSERT INTO peer_operations VALUES (?1, ?2, ?3, X'FF', ?4, ?5, 1)",
        rusqlite::params![
            key.grant.to_string(),
            key.viewer.to_string(),
            key.operation.to_string(),
            session.id.to_string(),
            terminal.to_string()
        ],
    )
    .unwrap();
    drop(db);
    let repo = SqliteWorkspaceRepository::open(fixture.path()).unwrap();
    let _writer = repo.begin_write().unwrap();
    assert_eq!(repo.peer_record(&key).unwrap().unwrap().terminal, terminal);
    assert_eq!(fixture.backups().len(), 1);
    repo.upsert_focus(&focus).unwrap();
    repo.upsert_session(&session).unwrap();
    let edit = PeerKey {
        operation: Uuid::new_v4(),
        ..key
    };
    let record = PeerRecord {
        subject: session.id,
        digest: vec![9; 32],
        terminal: Uuid::nil(),
        status: PeerStatus::Edited,
    };
    session.custom_title = Some("Saved".into());
    repo.commit_peer_edit(&edit, &record, &session).unwrap();
    session.custom_title = None;
    assert!(repo.commit_peer_edit(&edit, &record, &session).is_err());
    assert_eq!(
        repo.get_session(session.id)
            .unwrap()
            .unwrap()
            .custom_title
            .as_deref(),
        Some("Saved")
    );
    let closing = PeerKey {
        operation: Uuid::new_v4(),
        ..key
    };
    let mut close = PeerRecord {
        terminal,
        status: PeerStatus::Stopping,
        ..record
    };
    repo.reserve_peer_operation(&closing, &close, None).unwrap();
    close.status = PeerStatus::Edited;
    session.archived = true;
    repo.commit_peer_edit(&closing, &close, &session).unwrap();
    assert!(repo.get_session(session.id).unwrap().unwrap().archived);
    assert_eq!(repo.peer_record(&closing).unwrap().unwrap(), close);
}

#[test]
fn v32_preserves_edits_and_commits_topic_with_receipt_once() {
    use crate::{Focus, PeerKey, PeerRecord, PeerStatus, Project};
    let fixture = Fixture::new();
    let db = fixture.at_version(32);
    let key = PeerKey {
        grant: Uuid::new_v4(),
        viewer: Uuid::new_v4(),
        operation: Uuid::new_v4(),
    };
    let old = PeerRecord {
        digest: vec![9; 32],
        subject: Uuid::new_v4(),
        terminal: Uuid::nil(),
        status: PeerStatus::Edited,
    };
    db.execute(
        "INSERT INTO peer_operations VALUES (?1, ?2, ?3, ?4, ?5, ?6, 6)",
        rusqlite::params![
            key.grant.to_string(),
            key.viewer.to_string(),
            key.operation.to_string(),
            old.digest,
            old.subject.to_string(),
            old.terminal.to_string()
        ],
    )
    .unwrap();
    drop(db);
    let create = PeerKey {
        operation: Uuid::new_v4(),
        ..key
    };
    let project = Project::new("Project", "/repo".into());
    let mut topic = Focus::for_project(project.id, "Topic", 0);
    let receipt = {
        let repo = SqliteWorkspaceRepository::open(fixture.path()).unwrap();
        let _writer = repo.begin_write().unwrap();
        assert_eq!(repo.peer_record(&key).unwrap(), Some(old));
        repo.ensure_seeded(&crate::Workspace::new("Fixture", "General"))
            .unwrap();
        repo.upsert_project(&project).unwrap();
        assert!(repo.commit_peer_topic(&key, vec![1], &topic).is_err());
        let saved = repo.commit_peer_topic(&create, vec![1], &topic).unwrap();
        assert_eq!(saved.status, PeerStatus::TopicCreated);
        assert_eq!(saved.subject, topic.id);
        let other = PeerKey {
            operation: Uuid::new_v4(),
            ..key
        };
        topic.title = "Changed".into();
        assert!(repo.commit_peer_topic(&other, vec![2], &topic).is_err());
        assert!(repo.peer_record(&other).unwrap().is_none());
        topic.id = Uuid::new_v4();
        assert!(repo.commit_peer_topic(&create, vec![1], &topic).is_err());
        saved
    };
    let repo = SqliteWorkspaceRepository::open(fixture.path()).unwrap();
    assert_eq!(fixture.backups().len(), 1);
    assert_eq!(repo.peer_record(&create).unwrap(), Some(receipt));
    let topics = repo.load_snapshot().unwrap().focuses;
    assert_eq!(topics.len(), 1);
    assert_eq!(topics[0].title, "Topic");
}

#[test]
fn v33_upgrade_lists_sessions_newest_first_and_keeps_the_original_order_in_the_backup() {
    let fixture = Fixture::new();
    let legacy = fixture.at_version(33);
    let focus = Uuid::new_v4();
    let older = Uuid::new_v4();
    let newer = Uuid::new_v4();
    legacy
        .execute(
            "INSERT INTO workspace (id, name, general_label) VALUES (?1, 'Fixture', 'General')",
            [Uuid::new_v4().to_string()],
        )
        .unwrap();
    legacy
        .execute(
            "INSERT INTO focuses (id, title, sort_order, archived) VALUES (?1, 'Topic', 0, 0)",
            [focus.to_string()],
        )
        .unwrap();
    for (id, title, order) in [(older, "Older", 0), (newer, "Newer", 10)] {
        legacy
            .execute(
                "INSERT INTO sessions
                (id, focus_id, title, agent_kind, cwd, launch_mode, status, archived, sort_order)
                VALUES (?1, ?2, ?3, 'cortex_code', '/tmp', 'new', 'restorable', 0, ?4)",
                rusqlite::params![id.to_string(), focus.to_string(), title, order],
            )
            .unwrap();
    }
    drop(legacy);

    let repo = SqliteWorkspaceRepository::open(fixture.path()).unwrap();
    let titles: Vec<String> = repo
        .load_snapshot()
        .unwrap()
        .sessions
        .into_iter()
        .map(|session| session.title)
        .collect();
    assert_eq!(titles, vec!["Newer", "Older"]);

    let backups = fixture.backups();
    assert_eq!(backups.len(), 1, "{backups:?}");
    let backup =
        Connection::open_with_flags(&backups[0], OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let original: i64 = backup
        .query_row(
            "SELECT sort_order FROM sessions WHERE id=?1",
            [newer.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(original, 10);
}

#[test]
fn mailbox_migration_preserves_tied_messages_and_settings_survive_reopen() {
    use reverie_core::{
        ConnectionPolicy, ConnectionRepository,
        mailbox::{Collaboration, MailboxRepository},
    };
    let fixture = Fixture::new();
    let db = fixture.at_version(34);
    let (id, a, b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.execute("INSERT INTO connections(id,participant_a,participant_b,initiator_json,status,reason_opened,policy_at_open,created_at,sequence) VALUES(?1,?2,?3,'{}','open','test','always_ask','now',0)",[id.to_string(),a.to_string(),b.to_string()]).unwrap();
    for body in ["first", "second"] {
        db.execute(
            "INSERT INTO connection_messages VALUES(?1,?2,?3,?4,?5,'now',NULL,1)",
            [
                Uuid::new_v4().to_string(),
                id.to_string(),
                a.to_string(),
                b.to_string(),
                body.into(),
            ],
        )
        .unwrap();
    }
    drop(db);
    let repo = SqliteWorkspaceRepository::open(fixture.path()).unwrap();
    let rows = repo.messages_after(id, 0).unwrap();
    assert_eq!(
        rows.iter()
            .map(|m| (&*m.body, m.sequence))
            .collect::<Vec<_>>(),
        [("first", 1), ("second", 2)]
    );
    repo.save_collaboration(&Collaboration {
        policy: Some(ConnectionPolicy::AutoAllowProject),
        topics: [(a, ConnectionPolicy::AlwaysAsk)].into(),
    })
    .unwrap();
    drop(repo);
    let settings = SqliteWorkspaceRepository::open(fixture.path())
        .unwrap()
        .collaboration()
        .unwrap();
    assert_eq!(settings.policy, Some(ConnectionPolicy::AutoAllowProject));
    assert_eq!(settings.topics[&a], ConnectionPolicy::AlwaysAsk);
}
