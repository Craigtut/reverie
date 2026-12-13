//! Workspace decisions shared by desktop and windowless supervisors.
//! The platform owns process evidence. This layer never touches a PID or a socket.
use crate::{WorkspaceService, WorkspaceSnapshot, domain::SessionId, terminal::TerminalId};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Serialize, Deserialize)]
pub struct Run {
    pub session_id: Option<SessionId>,
    pub terminal_id: TerminalId,
    pub cols: u16,
    pub rows: u16,
    pub started_ms: i64,
    pub pid: Option<u32>,
    pub child_started: Option<String>,
    /// Only valid once the host records a successful spawn. This closes the
    /// gap between the CLI starting and the desktop committing its native id.
    #[serde(default)]
    pub injected_native_id: Option<String>,
    pub exit: Option<bool>,
}

pub type ExpectedRuns = HashMap<TerminalId, Option<SessionId>>;

pub struct RecoveryPlan {
    pub protected: BTreeSet<SessionId>,
    pub missing: ExpectedRuns,
}

impl RecoveryPlan {
    pub fn prepare<'a>(
        runs: impl IntoIterator<Item = &'a Run>,
        mut expected: ExpectedRuns,
    ) -> Result<Self> {
        let mut protected = BTreeSet::new();
        for run in runs {
            if let Some(Some(session)) = expected.remove(&run.terminal_id) {
                ensure!(
                    Some(session) == run.session_id,
                    "Update record belongs to a different session."
                );
            }
            protected.extend(run.session_id);
        }
        protected.extend(expected.values().flatten().copied());
        Ok(Self {
            protected,
            missing: expected,
        })
    }
}

#[derive(PartialEq, Eq)]
pub enum RecoveryAction {
    Stop,
    Attach,
    Wait,
}

impl Run {
    pub fn recovery_action(&self, snapshot: &WorkspaceSnapshot, quitting: bool) -> RecoveryAction {
        if quitting || self.session_id.is_none() {
            return RecoveryAction::Stop;
        }
        let Some(session) = snapshot
            .sessions
            .iter()
            .find(|s| Some(s.id) == self.session_id)
        else {
            return RecoveryAction::Wait;
        };
        match snapshot.effectively_archived(session) {
            Some(false) => RecoveryAction::Attach,
            Some(true) => RecoveryAction::Stop,
            None => RecoveryAction::Wait,
        }
    }

    /// A failed write keeps the host in discovery. Both the initial launch
    /// and a reattach commit through this path before advertising control.
    pub fn commit_running(&self, service: &WorkspaceService) -> Result<Option<crate::Session>> {
        let Some(id) = self.session_id else {
            return Ok(None);
        };
        self.restore_native_id(service)?;
        let session = service
            .snapshot()?
            .sessions
            .into_iter()
            .find(|s| s.id == id)
            .context("missing session during launch")?;
        if session.status != crate::SessionStatus::Running {
            service.mark_session_running(id)?;
        }
        Ok(Some(session))
    }

    fn restore_native_id(&self, service: &WorkspaceService) -> Result<()> {
        if let (Some(_), Some(id), Some(native)) = (
            self.pid,
            self.session_id,
            self.injected_native_id.as_deref(),
        ) {
            service.attach_native_session_id(id, native)?;
        }
        Ok(())
    }

    /// Only call for the latest run after the platform has verified cleanup.
    /// A write failure leaves the exit receipt available for the next audit.
    pub fn commit_exit(&self, service: &WorkspaceService) -> Result<()> {
        let Some(id) = self.session_id else {
            return Ok(());
        };
        self.restore_native_id(service)?;
        if let Some(success) = self.exit {
            service.mark_session_finished(id, success)?;
        } else {
            service.mark_session_interrupted(id)?;
        }
        Ok(())
    }
}
