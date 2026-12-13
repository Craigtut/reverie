//! Restore live runs before exposing the workspace. A missing UI binding
//! never gives a caller permission to replace a terminal.
use super::audit::{Pending, read_ticket};
use super::*;
use crate::state::{Shutdown, ShutdownState};
use host::{Connection, Owner, Run, Ticket};

impl TerminalSessionRuntime {
    pub fn verify_managed(&self, owner: &Owner) -> Result<()> {
        ensure!(
            self.unresolved_count() == 0,
            "Wait for sessions to reconnect before updating."
        );
        let tickets = host::inventory(&owner.root)?;
        let links = self.links.lock().unwrap().clone();
        for link in links.values() {
            let expected = link.ticket.as_ref().context("Missing host identity.")?;
            ensure!(
                tickets
                    .iter()
                    .any(|t| t.same_owner(expected) && t.run.pid == expected.run.pid),
                "A running session lost its recovery record. Finish it before updating."
            );
        }
        for t in tickets {
            ensure!(
                links.contains_key(&t.run.terminal_id) || t.settled(&owner.root),
                "A session needs to reconnect before updating. Retry shortly."
            );
        }
        Ok(())
    }

    pub fn install(
        &self,
        app: AppHandle,
        connection: Connection,
        sink: Option<Channel<InvokeResponseBody>>,
    ) -> Result<()> {
        let run = connection.hello.run.clone();
        let id = run.terminal_id;
        let service = app.state::<WorkspaceService>();
        let session = run.commit_running(&service)?;
        let sink_is_recovery = sink.is_none();
        let link = Arc::new(Link::new(&connection, sink)?);
        if sink_is_recovery {
            link.send(EngineCommand::SetWindowVisible(self.window_visible()))?;
            link.send(EngineCommand::SetFrontendActive(false))?;
        }
        self.links.lock().unwrap().insert(id, link.clone());
        self.uncertain.lock().unwrap().remove(&id);
        if let Some(session_id) = run.session_id {
            self.current_terminal_by_session
                .lock()
                .unwrap()
                .insert(session_id, id);
        }
        self.sessions.lock().unwrap().insert(
            id,
            TerminalSessionRecord {
                terminal_id: id,
                session_id: run.session_id,
                title: session.as_ref().map(|s| s.title.clone()),
                cols: run.cols,
                rows: run.rows,
                status: TerminalRuntimeStatus::Running,
                frames_emitted: 0,
                bytes_read: 0,
                last_exit_success: None,
                last_output_at: Instant::now(),
                last_active_at: Instant::now(),
            },
        );
        let kind = session.as_ref().map(|s| s.agent_kind);
        if let Some(s) = &session {
            activity::register_active_file_watch(&app, &service, s.id, s.agent_kind);
            activity::spawn_launch_capture_poll(
                app.clone(),
                self.clone(),
                Some(s.id),
                id,
                kind,
                run.started_ms,
            );
        }
        drop(service);
        let folder = session
            .and_then(|s| s.cwd.file_name().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let started = TerminalStreamStarted {
            label: "Session host",
            session_id: run.session_id,
            terminal_id: id,
            cols: run.cols,
            rows: run.rows,
            target_frames: None,
        };
        if run.injected_native_id.is_some() {
            let _ = app.emit("session_record_changed", ());
        }
        let _ = app.emit("terminal_stream_started", started.clone());
        let _ = app.emit("session_status_changed", started);
        let runtime = self.clone();
        thread::spawn(move || {
            let mut monitor = Monitor {
                ticket: connection.ticket.clone(),
                app,
                runtime,
                link,
                run,
                kind,
                folder,
                title: None,
            };
            monitor.observe(connection);
        });
        Ok(())
    }
}

struct Monitor {
    ticket: Ticket,
    app: AppHandle,
    runtime: TerminalSessionRuntime,
    link: Arc<Link>,
    run: Run,
    kind: Option<AgentKind>,
    folder: String,
    title: Option<String>,
}
impl Monitor {
    fn observe(&mut self, mut connection: Connection) {
        let app = self.app.clone();
        let owner = app.state::<Owner>();
        loop {
            if let Some(raw) = connection.hello.title.take() {
                self.title(raw);
            }
            if connection.events(|event| self.event(event)).is_ok() {
                return;
            }
            self.link.disconnect();
            // This monitor keeps the viewer and exclusively owns the reconnect.
            // Fence launches and updates until we have a new stream or proof of exit.
            let id = self.run.terminal_id;
            self.runtime.uncertain.lock().unwrap().insert(
                id,
                Pending::Monitored(self.ticket.clone(), thread::current()),
            );
            let mut delay = Duration::from_millis(250);
            loop {
                thread::park_timeout(delay);
                delay = delay.saturating_mul(2).min(Duration::from_secs(5));
                let Ok(mut current) = read_ticket(&owner, &self.ticket) else {
                    continue;
                };
                // A failed record write must not erase stronger spawn
                // evidence already received from the authenticated host.
                current.run.pid = current.run.pid.or(self.run.pid);
                if current.settled(&owner.root) {
                    // The receipt may have landed between our first read and
                    // the host releasing its lock.
                    let Ok(final_record) = read_ticket(&owner, &self.ticket) else {
                        continue;
                    };
                    if let Some(success) = final_record.run.exit {
                        self.receipt(success);
                    } else if final_record.settled(&owner.root) {
                        self.failed(
                            "The terminal host exited without reporting the agent outcome.".into(),
                        );
                    } else {
                        continue;
                    }
                    return;
                }
                current.stop_orphan(&owner.root);
                if self.app.state::<ShutdownState>().get() != Shutdown::Open {
                    continue;
                }
                let Ok(mut next) = Connection::connect(current) else {
                    continue;
                };
                let Ok(_guard) = self.runtime.lifecycle.try_lock() else {
                    continue;
                };
                if self.app.state::<ShutdownState>().get() != Shutdown::Open
                    || next.hello.run.exit.is_some()
                    || next.recover(Targets::current(&self.app)).is_err()
                    || self.link.replace(&next).is_err()
                {
                    continue;
                }
                connection = next;
                let _ = self
                    .runtime
                    .update_record(id, |r| r.last_output_at = Instant::now());
                self.runtime.uncertain.lock().unwrap().remove(&id);
                let _ = self.app.emit("terminal_inventory_changed", ());
                if owner.quitting() {
                    let _ = self.link.send(EngineCommand::Stop { force: false });
                } else {
                    let _ = self
                        .link
                        .view
                        .lock()
                        .unwrap()
                        .reclaim(&self.link, self.runtime.window_visible());
                }
                break;
            }
        }
    }

    fn event(&mut self, event: EngineEvent) {
        let id = self.run.terminal_id;
        match event {
            EngineEvent::Started { .. } => {}
            EngineEvent::Frame(bytes) => self.link.frame(bytes),
            EngineEvent::Title(raw) => self.title(raw),
            EngineEvent::Progress {
                frames_emitted,
                bytes_read,
            } => {
                let _ = self.runtime.update_record(id, |r| {
                    if bytes_read != r.bytes_read {
                        r.last_output_at = Instant::now();
                    }
                    r.frames_emitted = frames_emitted;
                    r.bytes_read = bytes_read;
                });
            }
            EngineEvent::Exited(exit) => self.exit(exit),
            EngineEvent::Failed(message) => self.failed(message),
            EngineEvent::Rows { request_id, .. } | EngineEvent::Ack { request_id, .. } => {
                self.link.reply(request_id, event)
            }
        }
    }

    fn title(&mut self, raw: String) {
        let (Some(session_id), Some(kind)) = (self.run.session_id, self.kind) else {
            return;
        };
        let Some(title) = derive_session_title(kind, &raw, &self.folder) else {
            return;
        };
        if self.title.as_ref() == Some(&title) {
            return;
        }
        self.title = Some(title.clone());
        activity::persist_session_title(&self.app, session_id, title.clone());
        let _ = self.app.emit(
            "terminal_title_changed",
            TerminalTitleChangedEvent {
                session_id,
                terminal_id: self.run.terminal_id,
                title,
            },
        );
    }

    fn receipt(&mut self, child_success: bool) {
        self.exit(EngineExit {
            child_success,
            frames_emitted: 0,
            chunks_read: 0,
            bytes_read: 0,
            rust_elapsed_ms: 0.,
            total_emit_ms: 0.,
            avg_emit_ms: 0.,
            max_emit_ms: 0.,
        })
    }

    fn exit(&mut self, exit: EngineExit) {
        let id = self.run.terminal_id;
        let session_id = self.run.session_id;
        if self.runtime.is_current_terminal_for_session(session_id, id) {
            activity::persist_native_session_after_launch(
                &self.app,
                session_id,
                self.kind,
                self.run.started_ms,
            );
        }
        self.commit_or_defer();
        let _ = self.runtime.register_exited(
            id,
            exit.frames_emitted,
            exit.bytes_read,
            exit.child_success,
        );
        self.retire();
        let event = TerminalExitEvent {
            label: "Session host",
            session_id,
            terminal_id: id,
            frames_emitted: exit.frames_emitted,
            chunks_read: exit.chunks_read,
            bytes_read: exit.bytes_read,
            rust_elapsed_ms: exit.rust_elapsed_ms,
            total_emit_ms: exit.total_emit_ms,
            avg_emit_ms: exit.avg_emit_ms,
            max_emit_ms: exit.max_emit_ms,
            child_success: exit.child_success,
        };
        let _ = self.app.emit("terminal_exit", event.clone());
        let _ = self.app.emit("session_status_changed", event);
    }

    fn failed(&self, message: String) {
        let id = self.run.terminal_id;
        self.commit_or_defer();
        self.runtime.register_failed(id);
        self.retire();
        let _ = self.app.emit(
            "terminal_failed",
            TerminalFailedEvent {
                session_id: self.run.session_id,
                terminal_id: Some(id),
                message,
            },
        );
    }

    // Record cleanup follows both the workspace commit and the update
    // acknowledgment. A retry owns the session before the live link is retired.
    fn commit_or_defer(&self) {
        let current_run = self
            .runtime
            .is_current_terminal_for_session(self.run.session_id, self.run.terminal_id);
        if let Some(id) = self.run.session_id.filter(|_| current_run) {
            crate::terminal::ingress::Registration::release(&self.app, id);
        }
        let owner = self.app.state::<Owner>();
        let result = (|| -> Result<()> {
            let current = read_ticket(&owner, &self.ticket)?;
            ensure!(current.settled(&owner.root), "waiting for group exit");
            if current_run {
                current
                    .run
                    .commit_exit(&self.app.state::<WorkspaceService>())?;
            }
            audit::retire_receipt(&owner, &current)
        })();
        if let Err(error) = result {
            eprintln!("[reverie] pending session exit: {error:#}");
            self.runtime.track_pending(&self.ticket);
        }
    }

    fn retire(&self) {
        let id = self.run.terminal_id;
        let mut links = self.runtime.links.lock().unwrap();
        if links
            .get(&id)
            .is_some_and(|link| Arc::ptr_eq(link, &self.link))
        {
            links.remove(&id);
        }
        drop(links);
        let mut pending = self.runtime.uncertain.lock().unwrap();
        if matches!(pending.get(&id),Some(Pending::Monitored(ticket, _)) if ticket.secret == self.ticket.secret)
        {
            pending.remove(&id);
        }
    }
}
