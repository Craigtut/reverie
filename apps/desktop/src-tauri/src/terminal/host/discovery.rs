//! Discovery can isolate one damaged record. A directory read failure is
//! different: there is no way to know how many sessions require protection.
use super::registry::{Ticket, private_dir};
use crate::session_files;
use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use uuid::Uuid;

#[derive(Default)]
pub struct Discovery {
    pub tickets: Vec<Ticket>,
    pub damaged: reverie_core::session_supervision::ExpectedRuns,
}

pub fn discover(root: &Path) -> Result<Discovery> {
    private_dir(root)?;
    let mut ids = BTreeSet::new();
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if !matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("json" | "launch")
        ) {
            continue;
        }
        // The host only writes canonical UUID paths. Never open incidental
        // copies, editor files or a locator supplied inside an invalid record.
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            && let Ok(id) = Uuid::parse_str(stem)
            && id.to_string() == stem
        {
            ids.insert(id);
        }
    }
    let mut found = Discovery::default();
    for id in ids {
        match read_record(root, id) {
            Ok(ticket) => found.tickets.push(ticket),
            Err(_) => {
                // Only use this as a fence. A damaged or absent primary
                // record cannot be turned into an unrestricted launch.
                let session = if matches!(read_file(&root.join(format!("{id}.json")), id), Ok(None))
                {
                    read_file(&root.join(format!("{id}.launch")), id)
                        .ok()
                        .flatten()
                        .and_then(|ticket| ticket.run.session_id)
                } else {
                    None
                };
                found.damaged.insert(id, session);
            }
        }
    }
    found.tickets.sort_by_key(|t| t.run.started_ms);
    Ok(found)
}

pub fn inventory(root: &Path) -> Result<Vec<Ticket>> {
    let found = discover(root)?;
    ensure!(
        found.damaged.is_empty(),
        "A session recovery record is unreadable. Check session recovery in the tray."
    );
    Ok(found.tickets)
}

fn read_file(path: &Path, id: Uuid) -> Result<Option<Ticket>> {
    let file = match session_files::read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    ensure!(
        file.metadata()?.len() <= 1024 * 1024,
        "oversized session record"
    );
    let ticket: Ticket = serde_json::from_reader(file)?;
    ensure!(
        ticket.run.terminal_id == id,
        "invalid session record identity"
    );
    Ok(Some(ticket))
}

pub fn read_record(root: &Path, id: Uuid) -> Result<Ticket> {
    let primary = read_file(&root.join(format!("{id}.json")), id);
    let launch = read_file(&root.join(format!("{id}.launch")), id);
    match (primary, launch) {
        (Ok(Some(current)), Ok(Some(launch))) => {
            ensure!(
                current.same_owner(&launch)
                    && current.run.pid == launch.run.pid
                    && current.run.child_started == launch.run.child_started,
                "conflicting session records"
            );
            Ok(current)
        }
        (Ok(Some(current)), _) => Ok(current),
        (Err(error), Ok(Some(launch))) if error.is::<serde_json::Error>() => {
            // An immutable copy written before releasing the gated child is
            // enough to authenticate or verify cleanup, never to infer success.
            ensure!(
                launch.gated
                    && launch.run.pid.is_some()
                    && launch.run.child_started.is_some()
                    && launch.run.exit.is_none(),
                "invalid launch record"
            );
            Ok(launch)
        }
        (result, _) => result?.context("missing session record"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::host::{Owner, Run};

    fn launched() -> Ticket {
        Ticket {
            run: Run {
                session_id: Some(Uuid::new_v4()),
                terminal_id: Uuid::new_v4(),
                cols: 80,
                rows: 24,
                started_ms: 123,
                pid: Some(1234),
                child_started: Some("123.000000".into()),
                injected_native_id: None,
                exit: None,
            },
            gated: true,
            host_pid: 3456,
            secret: Uuid::new_v4(),
            socket_id: Uuid::new_v4(),
        }
    }

    #[test]
    fn discovery_isolates_damage_but_quit_and_updates_stay_fenced() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let owner = Owner::open(temp.path())?.unwrap();
        let root = &owner.root;
        let healthy = launched();
        healthy.persist(root)?;
        let broken = launched();
        fs::write(broken.record(root), b"{")?;
        let found = discover(root)?;
        assert_eq!(found.tickets.len(), 1);
        assert!(found.tickets[0].same_owner(&healthy));
        assert_eq!(found.damaged.get(&broken.run.terminal_id), Some(&None));
        assert!(inventory(root).is_err());
        assert!(owner.verify_stopped().is_err());
        broken.persist(root)?;
        assert_eq!(inventory(root)?.len(), 2);
        Ok(())
    }

    #[test]
    fn a_gated_launch_survives_corrupt_json_without_inventing_an_exit() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let owner = Owner::open(temp.path())?.unwrap();
        let root = &owner.root;
        let ticket = launched();
        let _held = ticket.lock(root)?;
        ticket.persist_launch(root)?;
        fs::write(ticket.record(root), b"bad")?;
        let recovered = read_record(root, ticket.run.terminal_id)?;
        assert!(recovered.same_owner(&ticket));
        assert_eq!(recovered.run.pid, ticket.run.pid);
        assert!(recovered.run.exit.is_none());
        assert!(!recovered.settled(root));
        fs::remove_file(ticket.record(root))?;
        assert_eq!(
            discover(root)?.damaged[&ticket.run.terminal_id],
            ticket.run.session_id
        );
        Ok(())
    }

    #[test]
    fn mismatched_launch_and_primary_cannot_authorize_control() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let owner = Owner::open(temp.path())?.unwrap();
        let root = &owner.root;
        let mut ticket = launched();
        ticket.persist_launch(root)?;
        ticket.secret = Uuid::new_v4();
        ticket.persist(root)?;
        assert!(read_record(root, ticket.run.terminal_id).is_err());
        assert!(inventory(root).is_err());
        Ok(())
    }

    #[test]
    fn a_missing_lock_is_not_proof_that_the_host_died() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let owner = Owner::open(temp.path())?.unwrap();
        let root = &owner.root;
        let mut ticket = launched();
        ticket.run.pid = None;
        ticket.run.child_started = None;
        assert!(!ticket.settled(root));
        assert!(
            !root
                .join(format!("{}.lock", ticket.run.session_id.unwrap()))
                .exists()
        );
        let held = ticket.lock(root)?;
        assert!(!ticket.settled(root));
        drop(held);
        assert!(ticket.settled(root));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn no_fallback_through_a_redirected_record() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let owner = Owner::open(temp.path())?.unwrap();
        let root = &owner.root;
        let ticket = launched();
        ticket.persist_launch(root)?;
        fs::remove_file(ticket.record(root))?;
        std::os::unix::fs::symlink(ticket.launch_record(root), ticket.record(root))?;
        assert!(read_record(root, ticket.run.terminal_id).is_err());
        Ok(())
    }
}
