//! Indexed inbox reads and atomic local sends. The paired route supplies
//! its own sequence number, so it shares the insert but not the allocator.
use super::*;
use reverie_core::mailbox::*;
use rusqlite::{OptionalExtension, TransactionBehavior};

pub(super) fn insert(conn: &Connection, m: &ConnectionMessage, position: u64) -> RepoResult<()> {
    conn.execute("INSERT INTO connection_messages(id,connection_id,from_session,to_session,body,sent_at,delivered_at,sequence,reply_to)
                  VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![m.id.to_string(),m.connection_id.to_string(),m.from_session.to_string(),m.to_session.to_string(),m.body,m.sent_at,m.delivered_at,position,m.reply_to.map(|id|id.to_string())]).map_err(backend)?;
    Ok(())
}

fn encode(v: &impl serde::Serialize) -> RepoResult<String> {
    serde_json::to_string(v).map_err(|e| PersistenceError::Serialization(e.to_string()))
}
fn save(conn: &Connection, s: &Submission) -> RepoResult<()> {
    conn.execute(
        "INSERT INTO message_submissions(id,sender,retry_key,pending,record) VALUES(?1,?2,?3,?4,?5)
        ON CONFLICT(id) DO UPDATE SET pending=excluded.pending,record=excluded.record",
        params![
            s.id.to_string(),
            s.sender.to_string(),
            s.key,
            s.state == Delivery::Pending,
            encode(s)?
        ],
    )
    .map_err(backend)?;
    Ok(())
}

fn receipt(row: &rusqlite::Row<'_>) -> rusqlite::Result<Submission> {
    serde_json::from_str(&row.get::<_, String>(0)?).map_err(conversion_failure)
}

impl MailboxRepository for SqliteWorkspaceRepository {
    fn wake_ticket(&self, id: MessageId) -> RepoResult<Option<WakeTicket>> {
        self.conn()?
            .query_row(
                "SELECT run,attempt,started_ms,confirmed FROM message_wakes WHERE id=?1",
                [id.to_string()],
                |r| {
                    Ok(WakeTicket {
                        run: r.get(0)?,
                        attempt: r
                            .get::<_, Option<String>>(1)?
                            .map(|a| a.parse())
                            .transpose()
                            .map_err(conversion_failure)?,
                        started_ms: r.get(2)?,
                        confirmed: r.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(backend)
    }
    fn pending_wakes(
        &self,
        run: &str,
        after: Option<MessageId>,
    ) -> RepoResult<Vec<ConnectionMessage>> {
        let db = self.conn()?;
        let mut stmt=db.prepare("SELECT m.id,m.connection_id,m.from_session,m.to_session,m.body,m.sent_at,m.delivered_at,m.sequence,m.reply_to
            FROM message_wakes w JOIN connection_messages m ON m.id=w.id
            JOIN connections c ON c.id=m.connection_id
            WHERE w.run=?1 AND w.attempt IS NULL AND m.delivered_at IS NULL AND c.status='open'
            AND w.rowid > COALESCE((SELECT rowid FROM message_wakes WHERE id=?3 AND run=?1),0)
            ORDER BY w.rowid LIMIT ?2").map_err(backend)?;
        stmt.query_map(
            params![run, PAGE, after.map(|id| id.to_string())],
            read_message_row,
        )
        .map_err(backend)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(backend)
    }
    fn wake_attempts(&self, run: &str, since: i64) -> RepoResult<Vec<i64>> {
        let db = self.conn()?;
        let mut stmt=db.prepare("SELECT DISTINCT started_ms,attempt FROM message_wakes WHERE run=?1 AND started_ms>?2 ORDER BY started_ms").map_err(backend)?;
        stmt.query_map(params![run, since], |r| r.get(0))
            .map_err(backend)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(backend)
    }
    fn claim_wake(
        &self,
        run: &str,
        ids: &[MessageId],
        attempt: uuid::Uuid,
        ms: i64,
    ) -> RepoResult<bool> {
        let mut db = self.conn()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(backend)?;
        for id in ids {
            let changed=tx.execute("UPDATE message_wakes SET attempt=?3,started_ms=?4
                WHERE id=?1 AND run=?2 AND attempt IS NULL
                AND NOT EXISTS (SELECT 1 FROM wake_pauses WHERE id=?2)
                AND EXISTS (SELECT 1 FROM connection_messages m JOIN connections c ON c.id=m.connection_id
                    WHERE m.id=?1 AND m.delivered_at IS NULL AND c.status='open')",
                params![id.to_string(),run,attempt.to_string(),ms]).map_err(backend)?;
            if changed != 1 {
                return Ok(false);
            }
        }
        tx.commit().map_err(backend)?;
        Ok(true)
    }
    fn confirm_wake(&self, run: &str, attempt: uuid::Uuid) -> RepoResult<()> {
        self.conn()?
            .execute(
                "UPDATE message_wakes SET confirmed=1 WHERE run=?1 AND attempt=?2",
                params![run, attempt.to_string()],
            )
            .map_err(backend)?;
        Ok(())
    }
    fn wake_pause(&self, run: &str) -> RepoResult<Option<Pause>> {
        self.conn()?
            .query_row("SELECT reason FROM wake_pauses WHERE id=?1", [run], |r| {
                serde_json::from_str(&r.get::<_, String>(0)?).map_err(conversion_failure)
            })
            .optional()
            .map_err(backend)
    }
    fn set_wake_pause(&self, run: &str, reason: Option<Pause>) -> RepoResult<()> {
        if let Some(reason) = reason {
            self.conn()?.execute("INSERT INTO wake_pauses VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET reason=excluded.reason",params![run,encode(&reason)?]).map_err(backend)?;
        } else {
            self.conn()?
                .execute("DELETE FROM wake_pauses WHERE id=?1", [run])
                .map_err(backend)?;
        }
        Ok(())
    }
    fn collaboration(&self) -> RepoResult<Collaboration> {
        let raw: Option<String> = self
            .conn()?
            .query_row(
                "SELECT settings FROM collaboration_settings WHERE singleton=1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(backend)?;
        Ok(raw
            .map(|s| serde_json::from_str(&s))
            .transpose()
            .map_err(|e| PersistenceError::Serialization(e.to_string()))?
            .unwrap_or_default())
    }
    fn save_collaboration(&self, settings: &Collaboration) -> RepoResult<()> {
        self.conn()?.execute("INSERT INTO collaboration_settings VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET settings=excluded.settings",[encode(settings)?]).map_err(backend)?;
        Ok(())
    }
    fn message(&self, id: MessageId) -> RepoResult<Option<ConnectionMessage>> {
        self.conn()?
            .query_row(
                &format!(
                    "SELECT {CONNECTION_MESSAGE_COLUMNS} FROM connection_messages WHERE id=?1"
                ),
                [id.to_string()],
                read_message_row,
            )
            .optional()
            .map_err(backend)
    }
    fn page(&self, view: View, after: Option<MessageId>) -> RepoResult<Vec<ConnectionMessage>> {
        let db = self.conn()?;
        let (owner, conversation, position, filter) = match view {
            View::Unread(who, c) => (
                Some(who.to_string()),
                c,
                "rowid",
                "AND delivered_at IS NULL",
            ),
            View::History(c) => (None, Some(c), "sequence", ""),
        };
        let scope = match view {
            View::Unread(_, None) => "to_session=?1 AND ?2 IS NULL",
            View::Unread(_, Some(_)) => "to_session=?1 AND connection_id=?2",
            View::History(_) => "?1 IS NULL AND connection_id=?2",
        };
        let c = conversation.map(|id| id.to_string());
        let start: i64 = if let Some(cursor) = after {
            db.query_row(
                &format!("SELECT {position} FROM connection_messages WHERE {scope} AND id=?3"),
                params![owner, c, cursor.to_string()],
                |r| r.get(0),
            )
            .map_err(|_| PersistenceError::Backend("Invalid page cursor".into()))?
        } else {
            0
        };
        let mut stmt=db.prepare(&format!("SELECT {CONNECTION_MESSAGE_COLUMNS} FROM connection_messages WHERE {scope} {filter} AND {position}>?3 ORDER BY {position} LIMIT ?4")).map_err(backend)?;
        stmt.query_map(params![owner, c, start, PAGE + 1], read_message_row)
            .map_err(backend)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(backend)
    }
    fn unread_by_conversation(&self, recipient: SessionId) -> RepoResult<Vec<(ConnectionId, u64)>> {
        let db = self.conn()?;
        let mut stmt = db
            .prepare(
                "SELECT connection_id,COUNT(*) FROM connection_messages
            WHERE to_session=?1 AND delivered_at IS NULL GROUP BY connection_id",
            )
            .map_err(backend)?;
        stmt.query_map([recipient.to_string()], |r| {
            Ok((
                r.get::<_, String>(0)?.parse().map_err(conversion_failure)?,
                r.get(1)?,
            ))
        })
        .map_err(backend)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(backend)
    }
    fn submission(&self, sender: SessionId, lookup: &str) -> RepoResult<Option<Submission>> {
        self.conn()?.query_row("SELECT record FROM message_submissions WHERE sender=?1 AND (id=?2 OR retry_key=?2)",params![sender.to_string(),lookup],receipt).optional().map_err(backend)
    }
    fn pending_submissions(&self) -> RepoResult<Vec<Submission>> {
        let db = self.conn()?;
        let mut stmt = db
            .prepare("SELECT record FROM message_submissions WHERE pending=1 ORDER BY rowid")
            .map_err(backend)?;
        stmt.query_map([], receipt)
            .map_err(backend)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(backend)
    }
    fn recent_submissions(&self, sender: SessionId) -> RepoResult<Vec<Submission>> {
        let db = self.conn()?;
        let mut stmt=db.prepare("SELECT record FROM message_submissions WHERE sender=?1 ORDER BY rowid DESC LIMIT ?2").map_err(backend)?;
        stmt.query_map(params![sender.to_string(), PAGE], receipt)
            .map_err(backend)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(backend)
    }
    fn save_submission(&self, item: &Submission) -> RepoResult<()> {
        save(&*self.conn()?, item)
    }
    fn commit_local(
        &self,
        m: &ConnectionMessage,
        receipt: Option<&Submission>,
        wake_run: Option<&str>,
    ) -> RepoResult<()> {
        let mut db = self.conn()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(backend)?;
        let id = m.connection_id.to_string();
        let position:u64=tx.query_row("SELECT 1+COALESCE((SELECT MAX(sequence) FROM connection_messages WHERE connection_id=?1),0)
            FROM connections WHERE id=?1 AND status='open'",[&id],|r|r.get(0)).map_err(backend)?;
        if let Some(target) = m.reply_to {
            let changed = tx
                .execute(
                    "UPDATE connection_messages SET delivered_at=COALESCE(delivered_at,?1)
                WHERE id=?2 AND connection_id=?3 AND to_session=?4",
                    params![
                        m.sent_at,
                        target.to_string(),
                        id,
                        m.from_session.to_string()
                    ],
                )
                .map_err(backend)?;
            if changed != 1 {
                return Err(PersistenceError::Backend("Invalid reply target".into()));
            }
        }
        insert(&tx, m, position)?;
        if let Some(run) = wake_run {
            tx.execute(
                "INSERT INTO message_wakes(id,run) VALUES(?1,?2)",
                params![m.id.to_string(), run],
            )
            .map_err(backend)?;
        }
        if let Some(s) = receipt {
            save(&tx, s)?;
        }
        tx.commit().map_err(backend)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reverie_core::ConnectionPolicy;
    use uuid::Uuid;
    #[test]
    fn tickets_reopen_claim_atomically_and_count_batches_once() {
        let dir = std::env::temp_dir().join(format!("reverie-mail-{}", Uuid::new_v4()));
        let path = dir.join("mail.db");
        let db = SqliteWorkspaceRepository::open(&path).unwrap();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let c =
            DomainConnection::user_opened(a, b, "test", ConnectionPolicy::AutoAllowWorkspace, "t");
        db.upsert_connection(&c).unwrap();
        let create = |run| {
            let msg = ConnectionMessage::new(c.id, a, b, "hi", "now", 0);
            db.commit_local(&msg, None, run).unwrap();
            msg.id
        };
        let history = create(None);
        let (first, second, third) = (
            create(Some("run")),
            create(Some("run")),
            create(Some("run")),
        );
        db.mark_message_delivered(third, "ack").unwrap();
        db.set_wake_pause("run", Some(Pause::Interrupted)).unwrap();
        drop(db);
        let db = SqliteWorkspaceRepository::open(&path).unwrap();
        assert!(db.wake_ticket(history).unwrap().is_none());
        assert!(db.pending_wakes("new", None).unwrap().is_empty());
        let attempt = Uuid::new_v4();
        assert!(!db.claim_wake("run", &[first], attempt, 10).unwrap());
        db.set_wake_pause("run", None).unwrap();
        assert!(!db.claim_wake("run", &[first, third], attempt, 10).unwrap());
        assert_eq!(
            db.pending_wakes("run", None)
                .unwrap()
                .iter()
                .map(|m| m.id)
                .collect::<Vec<_>>(),
            [first, second]
        );
        assert_eq!(db.pending_wakes("run", Some(first)).unwrap()[0].id, second);
        assert!(db.claim_wake("run", &[first, second], attempt, 10).unwrap());
        drop(db);
        let db = SqliteWorkspaceRepository::open(&path).unwrap();
        assert_eq!(db.wake_attempts("run", 0).unwrap(), [10]);
        assert!(db.wake_attempts("run", 10).unwrap().is_empty());
        assert!(db.pending_wakes("run", None).unwrap().is_empty());
        assert!(!db.claim_wake("run", &[first], Uuid::new_v4(), 12).unwrap());
        assert!(!db.wake_ticket(first).unwrap().unwrap().confirmed);
        db.confirm_wake("run", attempt).unwrap();
        assert!(db.wake_ticket(second).unwrap().unwrap().confirmed);
        assert_eq!(db.unread_by_conversation(b).unwrap(), [(c.id, 3)]);
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn concurrent_writers_get_distinct_positions_and_stable_pages() {
        let db = SqliteWorkspaceRepository::open_in_memory().unwrap();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let c = DomainConnection::user_opened(a, b, "test", ConnectionPolicy::AlwaysAsk, "t");
        db.upsert_connection(&c).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..10 {
                        db.commit_local(
                            &ConnectionMessage::new(c.id, a, b, "message", "now", 0),
                            None,
                            None,
                        )
                        .unwrap();
                    }
                });
            }
        });
        let all = db.messages_after(c.id, 0).unwrap();
        assert_eq!(
            all.iter().map(|m| m.sequence).collect::<Vec<_>>(),
            (1..=80).collect::<Vec<u64>>()
        );
        let view = View::Unread(b, None);
        let first = db.page(view, None).unwrap();
        assert_eq!(first.len(), PAGE + 1);
        let cursor = first[PAGE - 1].id;
        db.mark_message_delivered(cursor, "now").unwrap();
        assert_eq!(db.page(view, Some(cursor)).unwrap()[0].sequence, 33);
        assert!(db.page(View::Unread(a, None), Some(cursor)).is_err());
    }
}
