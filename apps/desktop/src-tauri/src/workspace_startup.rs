//! Acquire the owner before touching the workspace. A missing database beside
//! existing run evidence must never turn into an empty workspace and a sweep.
use crate::terminal::{
    host::{self, Owner, Ticket},
    orphans,
    runtime::TerminalSessionRuntime,
};
use anyhow::{Result, ensure};
use reverie_core::{
    WorkspaceService,
    session_supervision::{ExpectedRuns, RecoveryPlan},
};
use reverie_persistence::SqliteWorkspaceRepository;
use std::{fs, path::Path, sync::Arc};
use tauri::{AppHandle, Manager};

const DATABASE: &str = "workspace-shell.v1.sqlite3";
const OPENED: &str = "workspace.opened";

pub(crate) struct WorkspaceStartup {
    pub repository: Arc<SqliteWorkspaceRepository>,
    pub service: WorkspaceService,
    tickets: Vec<Ticket>,
    missing: ExpectedRuns,
    conflicts: ExpectedRuns,
}

fn check_database(data: &Path, has_hosts: bool) -> Result<()> {
    let path = data.join(DATABASE);
    if path.try_exists()? && path.metadata()?.len() > 0 {
        return Ok(());
    }
    let evidence = has_hosts
        || [
            OPENED,
            "runtime-active.marker",
            "terminal-spawns.json",
            "session-hosts/quit",
            "session-hosts/update.intent",
        ]
        .iter()
        .any(|name| data.join(name).exists())
        || fs::read_dir(data)?.any(|entry| {
            entry.is_ok_and(|e| {
                let name = e.file_name();
                let s = name.to_string_lossy();
                s.starts_with("workspace-before-") || s.starts_with("workspace-shell.v1.sqlite3-")
            })
        });
    ensure!(
        !evidence,
        "The previous workspace database is missing or empty. Restore the workspace before reopening Reverie. No new workspace was created."
    );
    Ok(())
}

impl WorkspaceStartup {
    pub fn open(app: &AppHandle) -> Result<Option<Self>> {
        let data = app.path().app_data_dir()?;
        let Some(owner) = Owner::open(&data)? else {
            return Ok(None);
        };
        let found = host::discover(&owner.root)?;
        let mut tickets = found.tickets;
        check_database(&data, !tickets.is_empty() || !found.damaged.is_empty())?;
        orphans::check_legacy_owner(app)?;
        let repository = Arc::new(SqliteWorkspaceRepository::open(data.join(DATABASE))?);
        let service = WorkspaceService::new(repository.clone());
        #[cfg(target_os = "macos")]
        let service =
            service.with_bookmark_provider(Arc::new(crate::bookmark::MacBookmarkProvider));
        let mut expected = crate::updates::expected_runs(&owner.root)?;
        for (id, session) in found.damaged {
            expected.entry(id).or_insert(session);
        }
        // Never bind or stop a host that disagrees with the update journal.
        // Preserve all potentially affected rows if the identities conflict.
        let mut conflicts = ExpectedRuns::new();
        tickets.retain(|ticket| {
            let matches = expected
                .get(&ticket.run.terminal_id)
                .copied()
                .flatten()
                .is_none_or(|session| Some(session) == ticket.run.session_id);
            if !matches {
                conflicts.insert(ticket.run.terminal_id, ticket.run.session_id);
            }
            matches
        });
        let RecoveryPlan {
            mut protected,
            missing,
        } = RecoveryPlan::prepare(tickets.iter().map(|t| &t.run), expected)?;
        // An old journal supplies no session mapping. Preserve potentially
        // live rows until we can identify the missing terminal.
        protected.extend(conflicts.values().flatten().copied());
        if missing.values().any(Option::is_none) {
            protected.extend(service.snapshot()?.sessions.iter().map(|s| s.id));
        }
        crate::shutdown_marker::detect_unclean_shutdown_and_arm(app);
        service.seed_with_surviving_sessions(&protected)?;
        orphans::reap_stale_spawns(app);
        app.manage(owner);
        app.manage(service.clone());
        app.manage(repository.clone());
        Ok(Some(Self {
            repository,
            service,
            tickets,
            missing,
            conflicts,
        }))
    }

    pub fn recover(self, app: &AppHandle) -> Result<()> {
        let runtime = app.state::<TerminalSessionRuntime>();
        runtime.recover(app, self.tickets, self.missing, self.conflicts)?;
        crate::updates::reconcile_install(app);
        let marker = app.path().app_data_dir()?.join(OPENED);
        let version = app.package_info().version.to_string();
        // Keep scratch work on first run, on the first boot of each upgrade,
        // and whenever a host is still waiting for reconciliation.
        if runtime.unresolved_count() == 0 && !app.state::<Owner>().quitting() {
            if fs::read_to_string(&marker).ok().as_ref() == Some(&version) {
                crate::commands::sweep_orphan_general_sessions(app, &self.service);
                crate::commands::sweep_pasted_images(app);
            } else {
                fs::write(marker, version)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_missing_workspace_is_only_fresh_without_prior_evidence() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_database(dir.path(), false).is_ok());
        assert!(check_database(dir.path(), true).is_err());
        fs::write(dir.path().join(OPENED), "0.8.0").unwrap();
        assert!(check_database(dir.path(), false).is_err());
    }
}
