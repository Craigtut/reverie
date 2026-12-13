//! The workspace may open while a host is unreachable. Reserve its session
//! before releasing the boot barrier, then retry without holding the desktop's
//! lifecycle lock over a socket handshake.
use super::*;
use crate::state::{Shutdown, ShutdownState};
use host::{Connection, Owner, Ticket};
use reverie_core::session_supervision::{ExpectedRuns, RecoveryAction};
use std::fs;
use std::sync::mpsc;

pub(super) enum Pending {
    // Monitors retain their Link and its viewer. Never race one for its socket.
    Monitored(Ticket),
    Missing(Option<SessionId>),
    Record { ticket: Ticket, latest: bool },
}

impl Pending {
    fn blocks(&self, session: SessionId) -> bool {
        match self {
            Self::Missing(expected) => expected.is_none_or(|id| id == session),
            Self::Monitored(ticket) | Self::Record { ticket, .. } => {
                ticket.run.session_id == Some(session)
            }
        }
    }
}

pub(super) fn read_ticket(owner: &Owner, expected: &Ticket) -> Result<Ticket> {
    let file = crate::session_files::read(&expected.record(&owner.root))?;
    let t: Ticket = serde_json::from_reader(file)?;
    ensure!(
        t.run.terminal_id == expected.run.terminal_id
            && t.run.session_id == expected.run.session_id
            && t.run.started_ms == expected.run.started_ms
            && t.secret == expected.secret
            && t.gated == expected.gated
            && t.host_pid == expected.host_pid
            && t.socket_id == expected.socket_id,
        "session ownership changed"
    );
    Ok(t)
}

impl TerminalSessionRuntime {
    pub fn unresolved_count(&self) -> usize {
        self.uncertain.lock().unwrap().len()
    }

    pub fn track_pending(&self, ticket: &Ticket) {
        self.uncertain.lock().unwrap().insert(
            ticket.run.terminal_id,
            Pending::Record {
                ticket: ticket.clone(),
                latest: true,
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
    ) -> Result<()> {
        // Inventory arrives oldest first. A delayed receipt for a previous
        // run must never overwrite its successor's workspace row.
        let mut seen = missing
            .values()
            .flatten()
            .copied()
            .collect::<std::collections::HashSet<_>>();
        {
            let mut pending = self.uncertain.lock().unwrap();
            pending.extend(
                missing
                    .into_iter()
                    .map(|(id, session)| (id, Pending::Missing(session))),
            );
            for ticket in tickets.into_iter().rev() {
                let latest = ticket.run.session_id.is_none_or(|id| seen.insert(id));
                pending.insert(ticket.run.terminal_id, Pending::Record { ticket, latest });
            }
        }
        let runtime = self.clone();
        let app = app.clone();
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("reverie-host-audit".into())
            .spawn(move || {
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
                    thread::sleep(Duration::from_secs(3));
                }
            })?;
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
            if pending.values().any(|p| matches!(p, Pending::Missing(_))) {
                for ticket in host::inventory(&owner.root).unwrap_or_default() {
                    if let Some(slot) = pending.get_mut(&ticket.run.terminal_id)
                        && let Pending::Missing(expected) = slot
                        && expected.is_none_or(|s| ticket.run.session_id == Some(s))
                    {
                        *slot = Pending::Record {
                            ticket,
                            latest: true,
                        };
                    }
                }
            }
            pending
                .values()
                .filter_map(|pending| match pending {
                    Pending::Record { ticket, .. } => Some(ticket.clone()),
                    Pending::Monitored(_) | Pending::Missing(_) => None,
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
                        if let Err(error) = self.reconcile(app, ticket) {
                            eprintln!(
                                "[reverie] recovery pending for {}: {error}",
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

    fn reconcile(&self, app: &AppHandle, ticket: &Ticket) -> Result<()> {
        let owner = app.state::<Owner>();
        let current = read_ticket(&owner, ticket)?;
        let id = ticket.run.terminal_id;
        let mut live = None;
        if self.links.lock().unwrap().contains_key(&id) {
            return Ok(());
        }
        if !current.settled(&owner.root) {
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
            }) = pending.get(&id)
            else {
                return Ok(());
            };
            if expected.secret != ticket.secret {
                return Ok(());
            }
            *latest
        };
        let current = read_ticket(&owner, ticket)?;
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
                drop(_guard);
                connection.recover(Targets::default())?;
                host::send_command(
                    &mut connection.stream,
                    &EngineCommand::Stop { force: false },
                )?;
                return Ok(());
            }
            if action == RecoveryAction::Wait {
                return Ok(());
            }
            let Some(session) = session else {
                return Ok(());
            };
            ensure!(
                latest && !self.has_live_session(session.id),
                "conflicting session owners"
            );

            connection
                .hello
                .registration
                .as_ref()
                .unwrap()
                .restore(app, &service, session.id);
            connection.recover(Targets::current(app))?;
            self.install(app.clone(), connection, None)?;
            let _ = app.emit("terminal_inventory_changed", ());
        } else if current.settled(&owner.root) {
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
    fs::remove_file(ticket.record(&owner.root))?;
    Ok(())
}
