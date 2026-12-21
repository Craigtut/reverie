//! Upgrade one workspace in place. A failed migration rolls back its own
//! transaction. Installing a retained backup is always a separate decision.

use std::fs::{self, OpenOptions};
use std::path::Path;

use rusqlite::{Connection, MAIN_DB, OpenFlags, backup::NO_PROGRESS};
use uuid::Uuid;

use super::{MIGRATIONS, PersistenceError, RepoResult, backend};

pub(super) fn migrate(conn: &Connection) -> RepoResult<()> {
    // The first read pins the same snapshot for the online backup and the
    // subsequent migration. A competing WAL commit makes the write fail
    // with SQLITE_BUSY_SNAPSHOT instead of upgrading an unprotected revision.
    let tx = conn.unchecked_transaction().map_err(backend)?;
    let current = version(&tx)?;
    if current == MIGRATIONS.len() {
        return tx.commit().map_err(backend);
    }
    if current > MIGRATIONS.len() {
        return Err(PersistenceError::Backend(format!(
            "Workspace schema v{current} is newer than this build supports (v{}). Open it with a newer version of Reverie.",
            MIGRATIONS.len()
        )));
    }

    let path = tx.path().ok_or_else(|| {
        PersistenceError::Backend("Cannot determine the workspace location for backup.".into())
    })?;
    // Pre-versioned installations have user_version 0 too. Only an empty
    // catalog is a new database.
    let existing: bool = tx
        .query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema)", [], |row| {
            row.get(0)
        })
        .map_err(backend)?;
    let backup = if !path.is_empty() && (existing || current > 0) {
        Some(
            backup_workspace(&tx, Path::new(path), current).map_err(|error| {
                PersistenceError::Backend(format!(
                    "Cannot verify a workspace backup. Upgrade cancelled. {error}"
                ))
            })?,
        )
    } else {
        None
    };

    for sql in &MIGRATIONS[current..] {
        tx.execute_batch(sql).map_err(backend)?;
    }
    tx.pragma_update(None, "user_version", MIGRATIONS.len() as i64)
        .map_err(backend)?;
    check_integrity(&tx)?;
    if let Some(before) = backup {
        verify_records(&before, &tx, current < NEWEST_FIRST_SESSIONS)?;
    }
    tx.commit().map_err(backend)
}

fn version(conn: &Connection) -> RepoResult<usize> {
    let value: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(backend)?;
    usize::try_from(value)
        .map_err(|_| PersistenceError::Backend("Invalid workspace schema version.".into()))
}

fn backup_workspace(conn: &Connection, path: &Path, current: usize) -> RepoResult<Connection> {
    let name = format!(
        "workspace-before-v{}-from-v{current}-{}.sqlite3",
        MIGRATIONS.len(),
        Uuid::new_v4()
    );
    let published = path.with_file_name(name);
    let staging = published.with_extension("partial");
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let io_error = |error: std::io::Error| PersistenceError::Backend(error.to_string());
    let file = options.open(&staging).map_err(io_error)?;
    let result = (|| {
        // SQLite includes committed WAL pages. Copying the main file alone
        // could lose the latest agent identity or activity.
        conn.backup(MAIN_DB, &staging, NO_PROGRESS)
            .map_err(backend)?;
        let snapshot = Connection::open_with_flags(&staging, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(backend)?;
        // A copied WAL header would make even a read-only verification
        // create sidecars. Make the retained snapshot a standalone file.
        let journal: String = snapshot
            .query_row("PRAGMA journal_mode = DELETE", [], |row| row.get(0))
            .map_err(backend)?;
        if journal != "delete" {
            return Err(PersistenceError::Backend(
                "Cannot finalize standalone backup.".into(),
            ));
        }
        check_integrity(&snapshot)?;
        if version(&snapshot)? != current {
            return Err(PersistenceError::Backend(
                "Backup schema version mismatch.".into(),
            ));
        }
        // The backup must match its source exactly.
        verify_records(conn, &snapshot, false)?;
        drop(snapshot);
        file.sync_all().map_err(io_error)?;
        drop(file);
        fs::rename(&staging, &published).map_err(io_error)?;
        #[cfg(unix)]
        if let Some(parent) = published.parent() {
            fs::File::open(parent)
                .and_then(|dir| dir.sync_all())
                .map_err(io_error)?;
        }
        Connection::open_with_flags(&published, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(backend)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&staging);
    }
    result
}

fn check_integrity(conn: &Connection) -> RepoResult<()> {
    let status: String = conn
        .query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))
        .map_err(backend)?;
    let invalid_edges = conn
        .prepare("PRAGMA foreign_key_check")
        .map_err(backend)?
        .exists([])
        .map_err(backend)?;
    if status != "ok" || invalid_edges {
        return Err(PersistenceError::Backend(
            "Workspace failed an integrity or relationship check.".into(),
        ));
    }
    Ok(())
}

// Compare values locally, one row at a time. The shipped migrations only
// backfill new fields and retire the legacy visibility and permission columns.
// Include IDs, parent edges, native references, ordering and history without
// writing a second sensitive manifest or printing values in error messages.
/// The schema version whose migration (v33 -> v34) negates every session's
/// `sort_order` so topics list newest first. An upgrade that crosses it changes
/// that column on purpose, so the record check skips it for that upgrade only.
const NEWEST_FIRST_SESSIONS: usize = 34;

fn verify_records(
    before: &Connection,
    after: &Connection,
    reorders_sessions: bool,
) -> RepoResult<()> {
    for table in [
        "workspace",
        "projects",
        "focuses",
        "sessions",
        "connections",
        "connection_messages",
        "message_submissions",
        "message_wakes",
        "wake_pauses",
    ] {
        let existed: bool = before
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)",
                [table],
                |row| row.get(0),
            )
            .map_err(backend)?;
        if !existed {
            continue;
        }
        let query = format!("SELECT * FROM {table} ORDER BY id");
        // v35 resolves duplicate sequence numbers. Verify the exact expected
        // positions as well as every other historical field, including IDs.
        let normalized = "SELECT id, connection_id, from_session, to_session, body, sent_at, delivered_at,
            CASE WHEN connection_id IN (SELECT connection_id FROM connection_messages GROUP BY connection_id, sequence HAVING COUNT(*)>1)
                 THEN row_number() OVER (PARTITION BY connection_id ORDER BY sequence,rowid)
                 ELSE sequence END AS sequence FROM connection_messages ORDER BY id";
        let normalize =
            table == "connection_messages" && version(before)? < 35 && version(after)? >= 35;
        let mut old = before
            .prepare(if normalize { normalized } else { &query })
            .map_err(backend)?;
        let mut new = after.prepare(&query).map_err(backend)?;
        let mut fields = Vec::new();
        for (index, name) in old.column_names().into_iter().enumerate() {
            if matches!(
                (table, name),
                (
                    "workspace",
                    "claude_fullscreen_enabled" | "default_dangerous_mode"
                ) | ("focuses", "default_dangerous_mode")
                    | ("sessions", "dangerous_mode_override" | "tab_visible")
            ) || (reorders_sessions && (table, name) == ("sessions", "sort_order"))
            {
                continue;
            }
            fields.push((index, new.column_index(name).map_err(backend)?));
        }
        let mut left = old.query([]).map_err(backend)?;
        let mut right = new.query([]).map_err(backend)?;
        loop {
            let mismatch =
                || PersistenceError::Backend(format!("Workspace record mismatch in {table}."));
            match (
                left.next().map_err(backend)?,
                right.next().map_err(backend)?,
            ) {
                (None, None) => break,
                (Some(a), Some(b)) => {
                    for &(i, j) in &fields {
                        if a.get_ref(i).map_err(backend)? != b.get_ref(j).map_err(backend)? {
                            return Err(mismatch());
                        }
                    }
                }
                _ => return Err(mismatch()),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
