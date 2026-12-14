//! The desktop owns the transaction boundary between a persisted session
//! and its independent process. The wire can request a launch, never a spec.
mod edits;
use reverie_core::{
    Session, WorkspaceRepository, WorkspaceSnapshot,
    peer::{Controller, LaunchGrant, Permit, Terminal},
    workspace_service::AgentLaunch,
};
use reverie_peer::{Action, Approval, Control, Receipt, Run, Status};
use reverie_persistence::{PeerKey, PeerRecord, PeerStatus, SqliteWorkspaceRepository};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub(super) trait RunHost: Send + Sync {
    fn provision_general(&self) -> anyhow::Result<std::path::PathBuf>;
    fn changed(&self);
    fn lifecycle(&self) -> &Mutex<()>;
    fn available(&self) -> bool;
    fn live(&self, session: Uuid, terminal: Uuid) -> bool;
    fn ready_to_resume(&self, id: Uuid) -> bool;
    fn question(&self, grant: &LaunchGrant, session: &Session, run: Run) -> Option<Approval>;
    fn answer(&self, session: &Session, allow: bool) -> bool;
    fn runs(&self) -> Vec<Run>;
    fn link_attach(
        &self,
        request: reverie_core::peer::link::Attach<'_>,
    ) -> Result<Box<dyn Terminal>, device_link::Error>;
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

    fn card(&self, session: &Session, run: Run) -> Option<Approval> {
        self.host.question(&self.grant, session, run)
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
            if let Action::Edit {
                session_id,
                topic_id,
                change,
            } = action
            {
                return self.edit(permit, key, digest, topic_id, session_id, change);
            }
            let _writer = self.repo.begin_write()?;
            let snapshot = self.repo.load_snapshot()?;
            let (record, session, launch) = match action {
                Action::Edit { .. } => unreachable!("edits handled before run operations"),
                Action::CreateTopic { project_id, title } => {
                    anyhow::ensure!(reverie_peer::valid_topic_title(&title), "Invalid title");
                    let topic = reverie_core::WorkspaceService::new_focus(
                        &snapshot,
                        Some(project_id),
                        title,
                        None,
                        None,
                    )?;
                    let created = permit
                        .reserve(|| self.repo.commit_peer_topic(&key, digest, &topic))
                        .ok_or_else(|| anyhow::anyhow!("Revoked"))??;
                    drop(_writer);
                    self.host.changed();
                    return Ok(receipt(key.operation, &created));
                }
                Action::Create { .. } => {
                    let (session, launch) = self.grant.prepare(&snapshot, &action, || {
                        permit
                            .reserve(|| self.host.provision_general())
                            .ok_or_else(|| anyhow::anyhow!("Revoked"))?
                    })?;
                    (
                        PeerRecord {
                            digest,
                            subject: session.id,
                            terminal: Uuid::new_v4(),
                            status: PeerStatus::Starting,
                        },
                        Some(session),
                        Some(launch),
                    )
                }
                Action::Resume {
                    session_id,
                    ref revision,
                } => {
                    anyhow::ensure!(self.host.ready_to_resume(session_id), "Session unavailable");
                    let launch = self.grant.prepare_resume(&snapshot, session_id, revision)?;
                    (
                        PeerRecord {
                            digest,
                            subject: session_id,
                            terminal: Uuid::new_v4(),
                            status: PeerStatus::Starting,
                        },
                        None,
                        Some(launch),
                    )
                }
                Action::Decide {
                    session_id,
                    terminal_id,
                    request_id,
                    allow,
                } => {
                    let run = Run {
                        session_id,
                        terminal_id,
                    };
                    let session = snapshot
                        .sessions
                        .iter()
                        .find(|s| s.id == session_id)
                        .ok_or_else(|| anyhow::anyhow!("Missing session"))?;
                    anyhow::ensure!(
                        self.host.live(session_id, terminal_id)
                            && self.grant.can_control(&snapshot, session_id)
                            && self
                                .card(session, run)
                                .is_some_and(|c| c.request_id == request_id),
                        "Question changed"
                    );
                    // An approval is one-shot. Never persist the answer or retry
                    // an interrupted decision. Receipt lookup will return unknown.
                    anyhow::ensure!(
                        permit.reserve(|| self.host.answer(session, allow)) == Some(true),
                        "Question expired"
                    );
                    return Ok(Receipt {
                        operation_id: key.operation,
                        status: Status::Answered,
                        topic_id: None,
                        session_id: Some(session_id),
                        terminal_id: Some(terminal_id),
                        message: None,
                    });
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
                            subject: session_id,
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
                if self.host.start(record.subject, record.terminal, launch) {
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

impl<H: RunHost> OwnerControl<H> {
    fn can_attach(&self, run: Run) -> Option<()> {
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
        Some(())
    }
}

impl<H: RunHost> Controller for OwnerControl<H> {
    fn link_attach(
        &self,
        request: reverie_core::peer::link::Attach<'_>,
    ) -> Result<Box<dyn Terminal>, device_link::Error> {
        self.can_attach(request.run)
            .ok_or(device_link::Error::Policy)?;
        self.host.link_attach(request)
    }

    fn describe(&self, connection: Uuid, snapshot: &WorkspaceSnapshot) -> Control {
        let mut control = Control {
            connection,
            targets: vec![],
            runs: vec![],
            resumes: vec![],
            unavailable: vec![],
            approvals: vec![],
        };
        if self.host.available() {
            control.targets = self.grant.targets(snapshot);
            control.resumes = self
                .grant
                .resumes(snapshot)
                .into_iter()
                .filter(|r| self.host.ready_to_resume(r.session_id))
                .collect();
            control.runs = self
                .host
                .runs()
                .into_iter()
                .filter(|run| self.grant.can_control(snapshot, run.session_id))
                .collect();
            self.grant.explain_unavailable(snapshot, &mut control);
            control.approvals = control
                .runs
                .iter()
                .filter_map(|run| {
                    let session = snapshot.sessions.iter().find(|s| s.id == run.session_id)?;
                    self.card(session, *run)
                })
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
        let rejection = match &action {
            Some(Action::Decide { .. }) => {
                "This request is no longer available. Check the terminal."
            }
            Some(Action::CreateTopic { .. }) => {
                "Could not create the topic. Check the project on the other device."
            }
            _ => "Check the project, agent and current permissions on the other device.",
        };
        match self.dispatch(permit, key, action) {
            Ok(result) => result,
            Err(_) if lookup => unknown(operation),
            Err(_) => Receipt {
                operation_id: operation,
                status: Status::Rejected,
                topic_id: None,
                session_id: None,
                terminal_id: None,
                message: Some(rejection.into()),
            },
        }
    }
}

fn unknown(operation_id: Uuid) -> Receipt {
    Receipt {
        operation_id,
        status: Status::Unknown,
        topic_id: None,
        session_id: None,
        terminal_id: None,
        message: None,
    }
}

fn receipt(operation_id: Uuid, record: &PeerRecord) -> Receipt {
    let (status, message) = match record.status {
        PeerStatus::TopicCreated => (Status::TopicCreated, None),
        PeerStatus::Edited => (Status::Edited, None),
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
        topic_id: (status == Status::TopicCreated).then_some(record.subject),
        session_id: (status != Status::TopicCreated).then_some(record.subject),
        terminal_id: (!record.terminal.is_nil()).then_some(record.terminal),
        message: message.map(str::to_owned),
    }
}
