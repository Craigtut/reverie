//! The desktop owns the transaction boundary between a persisted session
//! and its independent process. The wire can request a launch, never a spec.
use reverie_core::{
    WorkspaceRepository, WorkspaceSnapshot,
    peer::{Controller, LaunchGrant, Permit, Terminal},
    workspace_service::AgentLaunch,
};
use reverie_peer::{Action, Control, Receipt, Run, Status};
use reverie_persistence::{PeerKey, PeerRecord, PeerStatus, SqliteWorkspaceRepository};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub(super) trait RunHost: Send + Sync {
    fn lifecycle(&self) -> &Mutex<()>;
    fn available(&self) -> bool;
    fn live(&self, session: Uuid, terminal: Uuid) -> bool;
    fn runs(&self) -> Vec<Run>;
    fn attach(&self, run: Run, cols: u16, rows: u16) -> Option<Box<dyn Terminal>>;
    fn start(&self, session: Uuid, terminal: Uuid, launch: AgentLaunch) -> bool;
    fn stop(&self, terminal: Uuid) -> bool;
}

pub(super) struct OwnerControl<H> {
    grant: LaunchGrant,
    repo: Arc<SqliteWorkspaceRepository>,
    host: H,
}

impl<H: RunHost> OwnerControl<H> {
    pub(super) fn new(grant: LaunchGrant, repo: Arc<SqliteWorkspaceRepository>, host: H) -> Self {
        Self { grant, repo, host }
    }

    fn dispatch(
        &self,
        permit: Permit<'_>,
        key: PeerKey,
        action: Option<Action>,
    ) -> anyhow::Result<Receipt> {
        let digest = action.as_ref().map(|a| self.grant.digest(a)).transpose()?;
        if let Some(record) = self.repo.peer_record(&key)? {
            anyhow::ensure!(
                digest.as_ref().is_none_or(|d| *d == record.digest),
                "Conflicting operation"
            );
            return Ok(receipt(key.operation, &record));
        }
        let (Some(action), Some(digest)) = (action, digest) else {
            return Ok(unknown(key.operation));
        };

        // Same lock order as a local start or archive. Do not hold the
        // repository barrier while the supervisor registers a running session.
        let _lifecycle = self
            .host
            .lifecycle()
            .lock()
            .map_err(|_| anyhow::anyhow!("Unavailable"))?;
        anyhow::ensure!(self.host.available(), "Shutting down");
        let (mut record, launch) = {
            let _writer = self.repo.begin_write()?;
            let snapshot = self.repo.load_snapshot()?;
            let (record, session, launch) = match action {
                Action::Create { .. } => {
                    let (session, launch) = self.grant.prepare(&snapshot, &action)?;
                    (
                        PeerRecord {
                            digest,
                            session: session.id,
                            terminal: Uuid::new_v4(),
                            status: PeerStatus::Starting,
                        },
                        Some(session),
                        Some(launch),
                    )
                }
                Action::Stop {
                    session_id,
                    terminal_id,
                } => {
                    anyhow::ensure!(
                        self.host.live(session_id, terminal_id)
                            && self.grant.can_control(&snapshot, session_id),
                        "Run no longer offered"
                    );
                    (
                        PeerRecord {
                            digest,
                            session: session_id,
                            terminal: terminal_id,
                            status: PeerStatus::Stopping,
                        },
                        None,
                        None,
                    )
                }
            };
            permit
                .reserve(|| {
                    self.repo
                        .reserve_peer_operation(&key, &record, session.as_ref())
                })
                .ok_or_else(|| anyhow::anyhow!("Revoked"))??;
            (record, launch)
        };

        record.status = match launch {
            Some(launch) => {
                if self.host.start(record.session, record.terminal, launch) {
                    PeerStatus::Started
                } else {
                    PeerStatus::StartFailed
                }
            }
            None => {
                if self.host.stop(record.terminal) {
                    PeerStatus::Stopped
                } else {
                    PeerStatus::StopFailed
                }
            }
        };
        if self
            .repo
            .finish_peer_operation(&key, record.status)
            .is_err()
        {
            // The process may exist even if saving the outcome failed.
            return Ok(unknown(key.operation));
        }
        Ok(receipt(key.operation, &record))
    }
}

impl<H: RunHost> Controller for OwnerControl<H> {
    fn attach(&self, run: Run, cols: u16, rows: u16) -> Option<Box<dyn Terminal>> {
        if !self.host.available() || !self.host.live(run.session_id, run.terminal_id) {
            return None;
        }
        let snapshot = {
            let _writer = self.repo.begin_write().ok()?;
            self.repo.load_snapshot().ok()?
        };
        if !self.grant.can_control(&snapshot, run.session_id) {
            return None;
        }
        self.host.attach(run, cols, rows)
    }

    fn describe(&self, connection: Uuid, snapshot: &WorkspaceSnapshot) -> Control {
        let mut control = Control {
            connection,
            targets: vec![],
            runs: vec![],
        };
        if self.host.available() {
            control.targets = self.grant.targets(snapshot);
            control.runs = self
                .host
                .runs()
                .into_iter()
                .filter(|run| self.grant.can_control(snapshot, run.session_id))
                .collect();
        }
        control
    }

    fn handle(&self, permit: Permit<'_>, operation: Uuid, action: Option<Action>) -> Receipt {
        let key = PeerKey {
            grant: permit.grant,
            viewer: permit.viewer,
            operation,
        };
        let lookup = action.is_none();
        match self.dispatch(permit, key, action) {
            Ok(result) => result,
            Err(_) if lookup => unknown(operation),
            Err(_) => Receipt {
                operation_id: operation,
                status: Status::Rejected,
                session_id: None,
                terminal_id: None,
                message: Some(
                    "Check the project, agent and current permissions on the other device.".into(),
                ),
            },
        }
    }
}

fn unknown(operation_id: Uuid) -> Receipt {
    Receipt {
        operation_id,
        status: Status::Unknown,
        session_id: None,
        terminal_id: None,
        message: None,
    }
}

fn receipt(operation_id: Uuid, record: &PeerRecord) -> Receipt {
    let (status, message) = match record.status {
        PeerStatus::Started => (Status::Started, None),
        PeerStatus::Stopped => (Status::Stopped, None),
        PeerStatus::StartFailed => (
            Status::StartFailed,
            Some("The session was saved. Check the other device before restarting it."),
        ),
        PeerStatus::StopFailed => (
            Status::StopFailed,
            Some("The other device could not confirm the stop."),
        ),
        // One sequential owner dispatches this grant. A pending row seen by a
        // later lookup means finalization failed, not that it can be replayed.
        PeerStatus::Starting | PeerStatus::Stopping => return unknown(operation_id),
    };
    Receipt {
        operation_id,
        status,
        session_id: Some(record.session),
        terminal_id: Some(record.terminal),
        message: message.map(str::to_owned),
    }
}
