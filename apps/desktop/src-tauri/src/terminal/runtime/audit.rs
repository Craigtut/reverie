//! The workspace may open while a host is unreachable. Reserve its session
//! before releasing the boot barrier, then retry without holding the desktop's
//! lifecycle lock over a socket handshake.
use super::*;
use crate::state::{Shutdown, ShutdownState};
use host::{Connection, Owner, Ticket};
use reverie_core::session_supervision::{ExpectedRuns, RecoveryAction};
use std::fs;
use std::sync::mpsc;

struct RecoveryWorker(thread::Thread);

pub(super) enum Pending {
    // Monitors retain their Link and its viewer. Never race one for its socket.
    Monitored(Ticket, thread::Thread),
    Missing {
        expected: Option<SessionId>,
        conflict: Option<SessionId>,
        at_boot: Arc<std::collections::BTreeSet<SessionId>>,
    },
    Record {
        ticket: Ticket,
        latest: bool,
        reason: &'static str,
    },
}

impl Pending {
    fn known_session(&self) -> Option<SessionId> {
        match self {
            Self::Missing { expected, .. } => *expected,
            Self::Monitored(ticket, _) | Self::Record { ticket, .. } => ticket.run.session_id,
        }
    }

    fn blocks(&self, session: SessionId) -> bool {
        match self {
            Self::Missing {
                expected,
                conflict,
                at_boot,
            } => {
                expected.map_or_else(|| at_boot.contains(&session), |id| id == session)
                    || *conflict == Some(session)
            }
            Self::Monitored(ticket, _) | Self::Record { ticket, .. } => {
                ticket.run.session_id == Some(session)
            }
        }
    }
}

pub(super) fn read_ticket(owner: &Owner, expected: &Ticket) -> Result<Ticket> {
    let t = host::read_record(&owner.root, expected.run.terminal_id)?;
    ensure!(
        t.same_owner(expected)
            && expected.run.pid.is_none_or(|pid| t.run.pid == Some(pid))
            && expected
                .run
                .child_started
                .as_ref()
                .is_none_or(|birth| t.run.child_started.as_ref() == Some(birth)),
        "session ownership changed"
    );
    Ok(t)
}

impl TerminalSessionRuntime {
    pub fn unresolved_count(&self) -> usize {
        self.uncertain.lock().unwrap().len()
    }

    pub fn require_unused(&self, id: TerminalId) -> Result<()> {
        ensure!(
            !self.uncertain.lock().unwrap().contains_key(&id)
                && !self.sessions.lock().unwrap().contains_key(&id),
            "This terminal ID is already reserved."
        );
        Ok(())
    }

    pub fn retry_recovery(&self, app: &AppHandle) {
        if let Some(worker) = app.try_state::<RecoveryWorker>() {
            worker.0.unpark();
        }
        for pending in self.uncertain.lock().unwrap().values() {
            if let Pending::Monitored(_, worker) = pending {
                worker.unpark();
            }
        }
    }

    pub fn recovery_details(&self, service: &WorkspaceService) -> Vec<String> {
        let snapshot = service.snapshot().ok();
        let mut details = self
            .uncertain
            .lock()
            .unwrap()
            .iter()
            .map(|(id, pending)| {
                let (session, reason) = match pending {
                    Pending::Missing {
                        expected,
                        conflict: Some(_),
                        ..
                    } => (
                        *expected,
                        "Conflicting session identities. Restore the matching recovery record.",
                    ),
                    Pending::Missing { expected, .. } => (
                        *expected,
                        "Missing or damaged record. Restore the original recovery record.",
                    ),
                    Pending::Monitored(ticket, _) => (
                        ticket.run.session_id,
                        "Lost contact with the host. Checking for a verified exit.",
                    ),
                    Pending::Record { ticket, reason, .. } => (ticket.run.session_id, *reason),
                };
                let name = snapshot
                    .as_ref()
                    .and_then(|s| s.sessions.iter().find(|s| Some(s.id) == session))
                    .map(|s| {
                        s.title
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(64)
                            .collect::<String>()
                    })
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Unidentified session".into());
                format!("{name} ({id})\n{reason}")
            })
            .collect::<Vec<_>>();
        details.sort();
        details
    }

    pub fn track_pending(&self, ticket: &Ticket) {
        self.uncertain.lock().unwrap().insert(
            ticket.run.terminal_id,
            Pending::Record {
                ticket: ticket.clone(),
                latest: true,
                reason: "Checking the host and process group.",
            },
        );
    }

    pub fn require_resolved(&self, session: SessionId) -> Result<()> {
        ensure!(
            !self
                .uncertain
                .lock()
                .unwrap()
                .values()
                .any(|p| p.blocks(session)),
            "Reverie is reconnecting to this session. Try again shortly."
        );
        Ok(())
    }

    pub fn recover(
        &self,
        app: &AppHandle,
        tickets: Vec<Ticket>,
        missing: ExpectedRuns,
        conflicts: ExpectedRuns,
    ) -> Result<()> {
        // Even an unidentified legacy host cannot belong to a session
        // created after this startup. Keep fresh work available.
        let at_boot: Arc<std::collections::BTreeSet<SessionId>> =
            Arc::new(if missing.values().any(Option::is_none) {
                app.state::<WorkspaceService>()
                    .snapshot()?
                    .sessions
                    .into_iter()
                    .map(|s| s.id)
                    .collect()
            } else {
                Default::default()
            });
        // Inventory arrives oldest first. A delayed receipt for a previous
        // run must never overwrite its successor's workspace row.
        let mut seen = missing
            .values()
            .flatten()
            .copied()
            .collect::<std::collections::HashSet<_>>();
        {
            let mut pending = self.uncertain.lock().unwrap();
            pending.extend(missing.into_iter().map(|(id, session)| {
                (
                    id,
                    Pending::Missing {
                        expected: session,
                        conflict: conflicts.get(&id).copied().flatten(),
                        at_boot: at_boot.clone(),
                    },
                )
            }));
            for ticket in tickets.into_iter().rev() {
                let latest = ticket.run.session_id.is_none_or(|id| seen.insert(id));
                pending.insert(
                    ticket.run.terminal_id,
                    Pending::Record {
                        ticket,
                        latest,
                        reason: "Checking the host and process group.",
                    },
                );
            }
        }
        let runtime = self.clone();
        let handle = app.clone();
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("reverie-host-audit".into())
            .spawn(move || {
                let app = handle;
                let mut initial = Some(tx);
                let mut cursor = 0;
                let mut last_count = runtime.unresolved_count();
                loop {
                    if app.state::<ShutdownState>().get() == Shutdown::Quit {
                        return;
                    }
                    if fs::remove_file(app.state::<Owner>().root.join("show")).is_ok() {
                        crate::tray::restore(&app);
                    }
                    runtime.audit(&app, initial.is_some(), &mut cursor);
                    if initial.is_none()
                        && runtime.unresolved_count() == 0
                        && app.state::<Owner>().root.join("update.intent").exists()
                    {
                        crate::updates::reconcile_install(&app);
                    }
                    if let Some(ready) = initial.take() {
                        let _ = ready.send(());
                    }
                    let count = runtime.unresolved_count();
                    if last_count != count {
                        last_count = count;
                        crate::tray::refresh(&app);
                    }
                    thread::park_timeout(Duration::from_secs(3));
                }
            })?;
        app.manage(RecoveryWorker(worker.thread().clone()));
        // Slow or unavailable hosts cannot stall the shell indefinitely.
        let _ = rx.recv_timeout(Duration::from_millis(800));
        Ok(())
    }

    fn audit(&self, app: &AppHandle, initial: bool, cursor: &mut usize) {
        let owner = app.state::<Owner>();
        // A new launch reserves the ticket while holding lifecycle. Wait
        // until its original Start has either installed or failed.
        let mut candidates = {
            let Ok(_guard) = self.lifecycle.try_lock() else {
                return;
            };
            if app.state::<ShutdownState>().get() != Shutdown::Open {
                return;
            }
            let mut pending = self.uncertain.lock().unwrap();
            if pending
                .values()
                .any(|p| matches!(p, Pending::Missing { .. }))
            {
                for ticket in host::discover(&owner.root).unwrap_or_default().tickets {
                    if let Some(slot) = pending.get_mut(&ticket.run.terminal_id)
                        && let Pending::Missing { expected, .. } = slot
                        && expected.is_none_or(|s| ticket.run.session_id == Some(s))
                    {
                        *slot = Pending::Record {
                            ticket,
                            latest: true,
                            reason: "Checking the host and process group.",
                        };
                    }
                }
            }
            pending
                .values()
                .filter_map(|pending| match pending {
                    Pending::Record { ticket, .. } => Some(ticket.clone()),
                    Pending::Monitored(..) | Pending::Missing { .. } => None,
                })
                .collect::<Vec<_>>()
        };
        // Initial inventory gets one full pass. Later ticks probe at most
        // four pending tickets, rotating so a stuck host cannot starve others.
        const BATCH: usize = 4;
        if !initial && candidates.len() > BATCH {
            candidates.sort_by_key(|t| t.run.terminal_id);
            *cursor %= candidates.len();
            candidates.rotate_left(*cursor);
            candidates.truncate(BATCH);
            *cursor += BATCH;
        }
        for batch in candidates.chunks(BATCH) {
            thread::scope(|scope| {
                for ticket in batch {
                    scope.spawn(move || {
                        let mut phase = "Checking the recovery record.";
                        let _ = self.reconcile(app, ticket, &mut phase);
                        if let Some(Pending::Record {
                            reason,
                            ticket: expected,
                            ..
                        }) = self
                            .uncertain
                            .lock()
                            .unwrap()
                            .get_mut(&ticket.run.terminal_id)
                            && expected.same_owner(ticket)
                            && *reason != phase
                        {
                            *reason = phase;
                            eprintln!(
                                "[reverie] recovery pending for {}: {phase}",
                                ticket.run.terminal_id
                            );
                        }
                    });
                }
            });
        }
        // A timed-out explicit quit leaves its durable stop intent in place.
        // Stop is idempotent for an already stopping host.
        if owner.quitting() && app.state::<ShutdownState>().get() == Shutdown::Open {
            self.broadcast(EngineCommand::Stop { force: false });
        }
        if owner.quitting() && self.unresolved_count() == 0 {
            let Ok(_guard) = self.lifecycle.try_lock() else {
                return;
            };
            if app.state::<ShutdownState>().get() == Shutdown::Open
                && owner.verify_stopped().is_ok()
            {
                let _ = owner.finish_quit();
            }
        }
    }

    fn reconcile(&self, app: &AppHandle, ticket: &Ticket, phase: &mut &'static str) -> Result<()> {
        let owner = app.state::<Owner>();
        *phase = "The recovery record is missing, unreadable or changed.";
        let current = read_ticket(&owner, ticket)?;
        let id = ticket.run.terminal_id;
        let mut live = None;
        if self.links.lock().unwrap().contains_key(&id) {
            return Ok(());
        }
        if !current.settled(&owner.root) {
            *phase = if current.check_lock(&owner.root).is_ok() {
                "Waiting for the original process group to exit."
            } else {
                "Waiting for the host to respond and confirm its identity."
            };
            current.stop_orphan(&owner.root);
            let Ok(connection) = Connection::connect(current) else {
                return Ok(());
            };
            if connection.hello.run.exit.is_some()
                || connection.hello.run.pid.is_none()
                || connection.hello.registration.is_none()
            {
                return Ok(());
            }
            live = Some(connection);
        }
        let _guard = self.lifecycle.lock().unwrap();
        if app.state::<ShutdownState>().get() != Shutdown::Open {
            return Ok(());
        }
        let latest = {
            let pending = self.uncertain.lock().unwrap();
            let Some(Pending::Record {
                ticket: expected,
                latest,
                ..
            }) = pending.get(&id)
            else {
                return Ok(());
            };
            if expected.secret != ticket.secret {
                return Ok(());
            }
            *latest
        };
        *phase = "The recovery record is missing, unreadable or changed.";
        let current = read_ticket(&owner, ticket)?;
        *phase = "Waiting to read the workspace.";
        let service = app.state::<WorkspaceService>();
        let snapshot = service.snapshot()?;
        let session = current
            .run
            .session_id
            .and_then(|id| snapshot.sessions.iter().find(|s| s.id == id));
        if let Some(mut connection) = live {
            if current.run.exit.is_some() {
                return Ok(());
            }
            let action = current.run.recovery_action(&snapshot, owner.quitting());
            if action == RecoveryAction::Stop {
                // Only the authenticated owner of this exact run can stop it.
                // Keep the fence until a later pass verifies the receipt.
                *phase = "Waiting for the host to confirm shutdown.";
                drop(_guard);
                connection.recover(Targets::default())?;
                host::send_command(
                    &mut connection.stream,
                    &EngineCommand::Stop { force: false },
                )?;
                return Ok(());
            }
            *phase = "The session or its parent is missing from the workspace.";
            if action == RecoveryAction::Wait {
                return Ok(());
            }
            let Some(session) = session else {
                return Ok(());
            };
            *phase = "Multiple runs claim this session. Waiting for a verified exit.";
            ensure!(
                latest
                    && !self.has_live_session(session.id)
                    && !self
                        .uncertain
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|(other, pending)| {
                            *other != id && pending.known_session() == Some(session.id)
                        }),
                "conflicting session owners"
            );

            *phase = "Waiting to restore the connection and save session state.";
            connection
                .hello
                .registration
                .as_ref()
                .unwrap()
                .restore(app, &service, session.id);
            #[cfg(target_os = "macos")]
            if connection
                .hello
                .registration
                .as_ref()
                .is_some_and(|r| r.codex_wake)
                && let Some(connections) =
                    app.try_state::<std::sync::Arc<reverie_core::ConnectionService>>()
            {
                crate::codex_session::attach(
                    &connections,
                    &service,
                    session.id,
                    &connection.hello.endpoints.bridge_socket,
                );
            }
            connection
                .recover(Targets::current(app))
                .and_then(|_| self.install(app.clone(), connection, None))
                .inspect_err(|_| {
                    crate::terminal::ingress::Registration::release(app, session.id)
                })?;
            let _ = app.emit("terminal_inventory_changed", ());
        } else if current.settled(&owner.root) {
            *phase = "Waiting to save the exit and retire its recovery record.";
            if session.is_some_and(|s| latest && !self.has_live_session(s.id)) {
                current.run.commit_exit(&service)?;
                let _ = app.emit("session_record_changed", ());
            }
            retire_receipt(&owner, &current)?;
            self.uncertain.lock().unwrap().remove(&id);
            let _ = app.emit("terminal_inventory_changed", ());
        }
        Ok(())
    }
}

pub(super) fn retire_receipt(owner: &Owner, ticket: &Ticket) -> Result<()> {
    crate::updates::commit_exit(&owner.root, ticket.run.terminal_id)?;
    match fs::remove_file(ticket.launch_record(&owner.root)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    fs::remove_file(ticket.record(&owner.root))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_run_blocks_reuse_without_fencing_new_work() {
        let runtime = TerminalSessionRuntime::default();
        let id = TerminalId::new_v4();
        let session = SessionId::new_v4();
        let other = SessionId::new_v4();
        let at_boot: Arc<std::collections::BTreeSet<SessionId>> =
            Arc::new([session, other].into_iter().collect());
        runtime.uncertain.lock().unwrap().insert(
            id,
            Pending::Missing {
                expected: None,
                conflict: None,
                at_boot: at_boot.clone(),
            },
        );
        assert!(runtime.require_unused(id).is_err());
        assert!(runtime.require_resolved(session).is_err());
        assert!(runtime.require_resolved(other).is_err());
        assert!(runtime.require_resolved(SessionId::new_v4()).is_ok());
        runtime.uncertain.lock().unwrap().insert(
            id,
            Pending::Missing {
                expected: Some(session),
                conflict: None,
                at_boot,
            },
        );
        assert!(runtime.require_resolved(session).is_err());
        assert!(runtime.require_resolved(other).is_ok());
    }
}
