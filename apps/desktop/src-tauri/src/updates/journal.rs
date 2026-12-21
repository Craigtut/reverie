//! Durable handoff between two application versions. The desktop owner lock
//! excludes other processes. Serialize capture, exit commits and reconciliation
//! within that owner so an exit cannot fall between inventory and publication.
use anyhow::{Context, Result, ensure};
use reverie_core::session_supervision::ExpectedRuns;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::ErrorKind,
    path::Path,
    sync::Mutex,
};
use uuid::Uuid;

static WRITER: Mutex<()> = Mutex::new(());
const NAME: &str = "update.intent";

#[derive(Serialize, Deserialize)]
struct Handoff {
    from: String,
    to: String,
    // Older installers recorded only terminal IDs. Preserve that contract.
    runs: Vec<Uuid>,
    #[serde(default)]
    sessions: HashMap<Uuid, Uuid>,
    #[serde(default)]
    committed_exits: HashSet<Uuid>,
    #[serde(default)]
    warned_version: bool,
    #[serde(default)]
    warned_missing: bool,
}

impl Handoff {
    fn read(root: &Path) -> Result<Option<Self>> {
        let file = match crate::session_files::read(&root.join(NAME)) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        Ok(Some(
            serde_json::from_reader(file).context("Cannot read the update journal.")?,
        ))
    }

    fn write(&self, root: &Path) -> Result<()> {
        Ok(crate::session_files::replace(
            &root.join(NAME),
            &serde_json::to_vec(self)?,
        )?)
    }

    fn outstanding(&self) -> ExpectedRuns {
        self.runs
            .iter()
            .copied()
            .filter(|id| !self.committed_exits.contains(id))
            .map(|id| (id, self.sessions.get(&id).copied()))
            .collect()
    }
}

pub(crate) fn expected_runs(root: &Path) -> Result<ExpectedRuns> {
    Ok(Handoff::read(root)?
        .map(|h| h.outstanding())
        .unwrap_or_default())
}

// The caller has verified the exit and committed the workspace result. It
// must keep the receipt if this write fails. Replaying the commit is safe.
pub(crate) fn commit_exit(root: &Path, terminal_id: Uuid) -> Result<()> {
    let _guard = WRITER.lock().unwrap();
    if let Some(mut intent) = Handoff::read(root)?
        && intent.runs.contains(&terminal_id)
        && intent.committed_exits.insert(terminal_id)
    {
        intent.write(root)?;
    }
    Ok(())
}

pub(super) fn ensure_available(root: &Path) -> Result<()> {
    ensure!(
        Handoff::read(root)?.is_none(),
        "Reverie is still recovering sessions from the previous update. Try again after they reconnect."
    );
    Ok(())
}

pub(super) fn prepare(
    root: &Path,
    from: String,
    to: String,
    inventory: impl FnOnce() -> Result<ExpectedRuns>,
) -> Result<()> {
    let _guard = WRITER.lock().unwrap();
    ensure_available(root)?;
    let runs = inventory()?;
    Handoff {
        from,
        to,
        runs: runs.keys().copied().collect(),
        sessions: runs
            .into_iter()
            .filter_map(|(id, session)| Some((id, session?)))
            .collect(),
        committed_exits: HashSet::new(),
        warned_version: false,
        warned_missing: false,
    }
    .write(root)
}

fn matches(runs: &ExpectedRuns, id: &Uuid, session: &Option<Uuid>) -> bool {
    runs.get(id)
        .is_some_and(|actual| session.is_none() || actual == session)
}

// A ticket still awaiting authentication prevents completion but isn't
// missing. Only an authenticated running session or a committed exit counts.
// Return a warning once per journal, even across repeated startup attempts.
pub(super) fn reconcile(
    root: &Path,
    version: Option<&str>,
    tickets: &ExpectedRuns,
    recovered: Option<&ExpectedRuns>,
) -> Result<Option<String>> {
    let _guard = WRITER.lock().unwrap();
    let Some(mut intent) = Handoff::read(root)? else {
        return Ok(None);
    };
    let outstanding = intent.outstanding();
    let missing = outstanding
        .iter()
        .filter(|(id, session)| !matches(tickets, id, session))
        .count();
    let complete = missing == 0
        && recovered.is_some_and(|live| {
            outstanding
                .iter()
                .all(|(id, session)| matches(live, id, session))
        });
    let mut warnings = Vec::new();
    if let Some(version) = version
        && !intent.warned_version
        && version != intent.to
    {
        intent.warned_version = true;
        warnings.push(format!(
            "Reverie expected version {} after updating from {}, but opened version {version}.",
            intent.to, intent.from
        ));
    }
    if version.is_some() && !intent.warned_missing && missing > 0 {
        intent.warned_missing = true;
        let records = if missing == 1 {
            "one session record".into()
        } else {
            format!("{missing} session records")
        };
        warnings.push(format!("Reverie couldn't find {records} after the update. It will keep checking and prevent duplicate launches in the meantime."));
    }
    if complete {
        fs::remove_file(root.join(NAME))?;
    } else if !warnings.is_empty() {
        intent.write(root)?;
    }
    Ok((!warnings.is_empty()).then(|| warnings.join("\n\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handoff_retains_missing_runs_across_boots_and_accepts_committed_exits() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let live = Uuid::new_v4();
        let finished = Uuid::new_v4();
        let missing = Uuid::new_v4();
        let session = Some(Uuid::new_v4());
        let runs = ExpectedRuns::from([(live, None), (finished, None), (missing, session)]);
        prepare(root, "1".into(), "2".into(), || Ok(runs.clone()))?;
        let recovered = ExpectedRuns::from([(live, None)]);
        assert!(reconcile(root, Some("2"), &runs, Some(&recovered))?.is_none());
        assert_eq!(expected_runs(root)?, runs);
        commit_exit(root, finished)?;
        let present = ExpectedRuns::from([(live, None), (missing, session)]);
        assert!(reconcile(root, Some("2"), &present, None)?.is_none());
        let wrong = ExpectedRuns::from([(live, None), (Uuid::new_v4(), session)]);
        assert!(reconcile(root, Some("2"), &wrong, Some(&wrong))?.is_some());
        assert!(reconcile(root, Some("2"), &wrong, Some(&wrong))?.is_none());
        assert_eq!(
            expected_runs(root)?,
            ExpectedRuns::from([(live, None), (missing, session)])
        );
        assert!(prepare(root, "2".into(), "3".into(), || Ok(ExpectedRuns::new())).is_err());
        commit_exit(root, missing)?;
        assert!(reconcile(root, Some("2"), &recovered, Some(&recovered))?.is_none());
        assert!(!root.join(NAME).exists());

        // A legacy install has only IDs. A version mismatch is reported once
        // and never authorizes a second installation or a replacement run.
        fs::write(
            root.join(NAME),
            serde_json::to_vec(&serde_json::json!({
                "from": "1", "to": "2", "runs": [live],
            }))?,
        )?;
        assert!(reconcile(root, Some("1"), &recovered, None)?.is_some());
        assert!(reconcile(root, Some("1"), &recovered, None)?.is_none());
        assert_eq!(expected_runs(root)?, recovered);
        commit_exit(root, live)?;
        assert!(
            reconcile(
                root,
                Some("1"),
                &ExpectedRuns::new(),
                Some(&ExpectedRuns::new())
            )?
            .is_none()
        );
        assert!(!root.join(NAME).exists());
        Ok(())
    }
}
