//! Operation receipts are scoped to an authenticated viewer and grant.
//! The grant ID is a public identifier. Credentials stay with the owner.

use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

use super::{
    Focus, PersistenceError, RepoResult, RowWrite, Session, SqliteWorkspaceRepository, backend,
    parse_uuid_row, write_focus_row, write_session_row,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerKey {
    pub grant: Uuid,
    pub viewer: Uuid,
    pub operation: Uuid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerRecord {
    /// A keyed digest computed by the owner over the original request.
    pub digest: Vec<u8>,
    /// Topic ID for TopicCreated, session ID for all other outcomes.
    pub subject: Uuid,
    pub terminal: Uuid,
    pub status: PeerStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum PeerStatus {
    Starting = 0,
    Started = 1,
    StartFailed = 2,
    Stopping = 3,
    Stopped = 4,
    StopFailed = 5,
    Edited = 6,
    TopicCreated = 7,
}

impl PeerStatus {
    fn decode(value: i64) -> rusqlite::Result<Self> {
        use PeerStatus::*;
        [
            Starting,
            Started,
            StartFailed,
            Stopping,
            Stopped,
            StopFailed,
            Edited,
            TopicCreated,
        ]
        .into_iter()
        .find(|status| *status as i64 == value)
        .ok_or(rusqlite::Error::IntegralValueOutOfRange(3, value))
    }
}

impl SqliteWorkspaceRepository {
    pub fn peer_record(&self, key: &PeerKey) -> RepoResult<Option<PeerRecord>> {
        self.conn()?
            .query_row(
                "SELECT digest, subject_id, terminal_id, status FROM peer_operations
                 WHERE grant_id=?1 AND viewer_id=?2 AND operation_id=?3",
                params![
                    key.grant.to_string(),
                    key.viewer.to_string(),
                    key.operation.to_string()
                ],
                |row| {
                    Ok(PeerRecord {
                        digest: row.get(0)?,
                        subject: parse_uuid_row(row.get(1)?)?,
                        terminal: parse_uuid_row(row.get(2)?)?,
                        status: PeerStatus::decode(row.get(3)?)?,
                    })
                },
            )
            .optional()
            .map_err(backend)
    }

    /// Hold the repository writer from authorization through reservation.
    /// Duplicate keys fail even if the request matches. Replay via peer_record.
    pub fn reserve_peer_operation(
        &self,
        key: &PeerKey,
        record: &PeerRecord,
        create: Option<&Session>,
    ) -> RepoResult<()> {
        if !matches!(record.status, PeerStatus::Starting | PeerStatus::Stopping)
            || create.is_some_and(|session| {
                session.id != record.subject || record.status != PeerStatus::Starting
            })
        {
            return Err(PersistenceError::Backend(
                "Invalid peer reservation.".into(),
            ));
        }
        self.insert_operation(key, record, |tx| {
            if let Some(session) = create {
                write_session_row(tx, session, RowWrite::Insert)?;
            }
            Ok(())
        })
    }

    pub fn commit_peer_topic(
        &self,
        key: &PeerKey,
        digest: Vec<u8>,
        focus: &Focus,
    ) -> RepoResult<PeerRecord> {
        let record = PeerRecord {
            digest,
            subject: focus.id,
            terminal: Uuid::nil(),
            status: PeerStatus::TopicCreated,
        };
        self.insert_operation(key, &record, |tx| {
            write_focus_row(tx, focus, RowWrite::Insert)
        })?;
        Ok(record)
    }

    /// Write the freshly authorized row and its outcome together. A live
    /// archive has already reserved its exact stop before releasing the writer.
    pub fn commit_peer_edit(
        &self,
        key: &PeerKey,
        record: &PeerRecord,
        session: &Session,
    ) -> RepoResult<()> {
        if session.id != record.subject || record.status != PeerStatus::Edited {
            return Err(PersistenceError::Backend("Invalid peer edit.".into()));
        }
        if record.terminal.is_nil() {
            return self.insert_operation(key, record, |tx| {
                write_session_row(tx, session, RowWrite::Upsert)
            });
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(backend)?;
        let changed = tx
            .execute(
                "UPDATE peer_operations SET status = ?1
             WHERE grant_id = ?2 AND viewer_id = ?3 AND operation_id = ?4
             AND digest = ?5 AND subject_id = ?6 AND terminal_id = ?7 AND status = ?8",
                params![
                    PeerStatus::Edited as i64,
                    key.grant.to_string(),
                    key.viewer.to_string(),
                    key.operation.to_string(),
                    record.digest,
                    record.subject.to_string(),
                    record.terminal.to_string(),
                    PeerStatus::Stopping as i64
                ],
            )
            .map_err(backend)?;
        if changed != 1 || !session.archived {
            return Err(PersistenceError::Backend(
                "Missing archive reservation.".into(),
            ));
        }
        write_session_row(&tx, session, RowWrite::Upsert)?;
        tx.commit().map_err(backend)
    }

    fn insert_operation(
        &self,
        key: &PeerKey,
        record: &PeerRecord,
        write: impl FnOnce(&rusqlite::Transaction) -> RepoResult<()>,
    ) -> RepoResult<()> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(backend)?;
        tx.execute(
            "INSERT INTO peer_operations
             (grant_id, viewer_id, operation_id, digest, subject_id, terminal_id, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                key.grant.to_string(),
                key.viewer.to_string(),
                key.operation.to_string(),
                record.digest,
                record.subject.to_string(),
                record.terminal.to_string(),
                record.status as i64
            ],
        )
        .map_err(backend)?;
        write(&tx)?;
        tx.commit().map_err(backend)
    }

    pub fn finish_peer_operation(&self, key: &PeerKey, status: PeerStatus) -> RepoResult<()> {
        use PeerStatus::*;
        let pending = match status {
            Started | StartFailed => Starting,
            Stopped | StopFailed => Stopping,
            Starting | Stopping | Edited | TopicCreated => {
                return Err(PersistenceError::Backend(
                    "Expected a final peer outcome.".into(),
                ));
            }
        };
        let changed = self
            .conn()?
            .execute(
                "UPDATE peer_operations SET status=?4
                 WHERE grant_id=?1 AND viewer_id=?2 AND operation_id=?3 AND status IN (?4, ?5)",
                params![
                    key.grant.to_string(),
                    key.viewer.to_string(),
                    key.operation.to_string(),
                    status as i64,
                    pending as i64
                ],
            )
            .map_err(backend)?;
        if changed == 0 {
            return Err(PersistenceError::Backend(
                "Missing or conflicting peer operation.".into(),
            ));
        }
        Ok(())
    }

    /// Evidence of run origin only. The owner must also check the live run.
    pub fn peer_started_run(
        &self,
        grant: Uuid,
        viewer: Uuid,
        session: Uuid,
        terminal: Uuid,
    ) -> RepoResult<bool> {
        self.conn()?
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM peer_operations
                 WHERE grant_id=?1 AND viewer_id=?2 AND subject_id=?3 AND terminal_id=?4 AND status=?5)",
                params![
                    grant.to_string(),
                    viewer.to_string(),
                    session.to_string(),
                    terminal.to_string(),
                    PeerStatus::Started as i64
                ],
                |row| row.get(0),
            )
            .map_err(backend)
    }

    /// Historical starts, including runs that have since exited.
    pub fn peer_started_runs(&self, grant: Uuid, viewer: Uuid) -> RepoResult<Vec<(Uuid, Uuid)>> {
        let conn = self.conn()?;
        let mut query = conn
            .prepare(
                "SELECT subject_id, terminal_id FROM peer_operations
                 WHERE grant_id=?1 AND viewer_id=?2 AND status=?3
                 ORDER BY subject_id, terminal_id",
            )
            .map_err(backend)?;
        query
            .query_map(
                params![
                    grant.to_string(),
                    viewer.to_string(),
                    PeerStatus::Started as i64
                ],
                |row| Ok((parse_uuid_row(row.get(0)?)?, parse_uuid_row(row.get(1)?)?)),
            )
            .map_err(backend)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(backend)
    }

    /// Only between grants, after fencing requests from the previous grant.
    pub fn purge_peer_operations(&self) -> RepoResult<()> {
        self.conn()?
            .execute("DELETE FROM peer_operations", [])
            .map_err(backend)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AgentKind, Focus, WorkspaceRepository};

    #[test]
    fn run_list_orders_only_successful_starts_for_the_viewer_and_grant() {
        let repo = SqliteWorkspaceRepository::open_in_memory().unwrap();
        let _writer = repo.begin_write().unwrap();
        let grant = Uuid::new_v4();
        let viewer = Uuid::new_v4();
        let session = Uuid::new_v4();
        let start = |grant, viewer, terminal, outcome| {
            let key = PeerKey {
                grant,
                viewer,
                operation: Uuid::new_v4(),
            };
            let record = PeerRecord {
                digest: vec![5; 32],
                subject: session,
                terminal: Uuid::from_u128(terminal),
                status: PeerStatus::Starting,
            };
            repo.reserve_peer_operation(&key, &record, None).unwrap();
            repo.finish_peer_operation(&key, outcome).unwrap();
        };
        start(grant, viewer, 4, PeerStatus::Started);
        start(grant, Uuid::new_v4(), 3, PeerStatus::Started);
        start(Uuid::new_v4(), viewer, 2, PeerStatus::Started);
        start(grant, viewer, 1, PeerStatus::Started);
        start(grant, viewer, 5, PeerStatus::StartFailed);
        assert_eq!(
            repo.peer_started_runs(grant, viewer).unwrap(),
            vec![(session, Uuid::from_u128(1)), (session, Uuid::from_u128(4))]
        );
    }

    #[test]
    fn reservation_is_atomic_and_run_origin_is_scoped() {
        let repo = SqliteWorkspaceRepository::open_in_memory().unwrap();
        let _writer = repo.begin_write().unwrap();
        let focus = Focus::general("General", 0);
        repo.upsert_focus(&focus).unwrap();
        let mut session = Session::new(focus.id, "First", AgentKind::CodexCli, "/repo".into());
        let key = PeerKey {
            grant: Uuid::new_v4(),
            viewer: Uuid::new_v4(),
            operation: Uuid::new_v4(),
        };
        let mut record = PeerRecord {
            digest: vec![7; 32],
            subject: session.id,
            terminal: Uuid::new_v4(),
            status: PeerStatus::Starting,
        };
        repo.reserve_peer_operation(&key, &record, Some(&session))
            .unwrap();
        assert!(repo.reserve_peer_operation(&key, &record, None).is_err());
        let other = PeerKey {
            viewer: Uuid::new_v4(),
            ..key
        };
        session.title = "Replacement".into();
        assert!(
            repo.reserve_peer_operation(&other, &record, Some(&session))
                .is_err()
        );
        assert_eq!(
            repo.get_session(session.id).unwrap().unwrap().title,
            "First"
        );
        assert!(repo.peer_record(&other).unwrap().is_none());
        assert_eq!(repo.peer_record(&key).unwrap(), Some(record.clone()));

        let started = |k: PeerKey| {
            repo.peer_started_run(k.grant, k.viewer, session.id, record.terminal)
                .unwrap()
        };
        assert!(!started(key));
        assert!(
            repo.finish_peer_operation(&key, PeerStatus::Stopped)
                .is_err()
        );
        repo.finish_peer_operation(&key, PeerStatus::Started)
            .unwrap();
        repo.finish_peer_operation(&key, PeerStatus::Started)
            .unwrap();
        assert!(
            repo.finish_peer_operation(&key, PeerStatus::StartFailed)
                .is_err()
        );
        assert!(started(key));
        assert!(!started(other));
        assert!(!started(PeerKey {
            grant: Uuid::new_v4(),
            ..key
        }));
        repo.delete_session(session.id).unwrap();
        record.status = PeerStatus::Started;
        assert_eq!(repo.peer_record(&key).unwrap(), Some(record));
        repo.purge_peer_operations().unwrap();
        assert!(repo.peer_record(&key).unwrap().is_none());
    }
}
