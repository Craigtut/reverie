//! One controller per live host link. Controller changes and command enqueue
//! share the view lock. No host reply or peer transport waits under this lock.
use super::*;
use reverie_peer::{Run, terminal::valid_grid};
use std::sync::MutexGuard;

type Sink = Channel<InvokeResponseBody>;
const BYTE_LIMIT: usize = 1024 * 1024;
const FRAME_LIMIT: usize = 64;

struct Watch {
    frames: Arc<tokio::sync::Notify>,
    retire: Box<dyn FnOnce() + Send>,
    reclaim: Option<tokio::sync::mpsc::OwnedPermit<link::Batch>>,
}

pub(super) struct View {
    sink: Option<Sink>,
    notify_local: bool,
    // Keep local demand separate from window visibility and guest demand.
    pub local_active: bool,
    pub local_grid: (u16, u16),
    barrier: Option<u64>,
    awaiting_full: bool,
    remote: Option<Lease>,
    restore_grid: bool,
    updates: Option<Watch>,
}

impl View {
    pub fn new(sink: Option<Sink>, local_grid: (u16, u16)) -> Self {
        Self {
            local_active: sink.is_some(),
            sink,
            notify_local: false,
            local_grid,
            barrier: None,
            awaiting_full: false,
            remote: None,
            restore_grid: false,
            updates: None,
        }
    }

    pub fn subscribe(&mut self, sink: Sink) {
        self.sink = Some(sink);
        self.notify_local = self.remote_active();
    }

    pub fn remote_active(&self) -> bool {
        self.remote.is_some()
    }

    pub fn disconnect(&mut self) {
        if let Some(watch) = self.updates.take() {
            (watch.retire)();
            watch.frames.notify_one();
        }
        self.restore_grid |= self.remote.take().is_some();
        self.barrier = None;
    }

    pub fn reclaim(&mut self, link: &Link, visible: bool) -> Result<()> {
        let reserved = self.updates.as_mut().and_then(|watch| watch.reclaim.take());
        self.disconnect();
        let mut commands = vec![
            EngineCommand::SetFrontendActive(self.local_active),
            EngineCommand::SetWindowVisible(visible),
        ];
        let marker = self.restore_grid.then(|| link.next_id());
        if let Some(id) = marker {
            let (cols, rows) = self.local_grid;
            commands.extend(Self::resize_batch(id, cols, rows));
        } else {
            commands.push(EngineCommand::Reseed);
        }
        if let Some(slot) = reserved {
            slot.send(link::Batch::local(commands));
        } else if let Some(queue) = link.queue() {
            queue
                .try_send(link::Batch::local(commands))
                .map_err(|_| anyhow::anyhow!("host writer unavailable"))?;
        } else {
            // A local-only host or a fresh subscription has no writer yet.
            for command in commands {
                link.send(command)?;
            }
        }
        if let Some(id) = marker {
            self.barrier = Some(id);
            self.awaiting_full = true;
        }
        self.restore_grid = false;
        Ok(())
    }

    // An empty row request is an ordered marker on existing hosts. Ignore
    // in-flight frames even if the previous controller used the same grid.
    fn resize_batch(request_id: u64, cols: u16, rows: u16) -> [EngineCommand; 3] {
        [
            EngineCommand::Resize {
                cols,
                rows,
                anchor: None,
            },
            EngineCommand::ReadRows {
                request_id,
                start_id: 0,
                count: 0,
                generation: 0,
            },
            EngineCommand::Reseed,
        ]
    }

    pub fn barrier(&mut self, id: u64) {
        if self.barrier == Some(id) {
            self.barrier = None;
        }
    }

    pub fn route(&mut self, bytes: Vec<u8>) -> Option<(Sink, Vec<u8>)> {
        if self.barrier.is_some() {
            return None;
        }
        if self.awaiting_full {
            if !is_full(&bytes) {
                return None;
            }
            self.awaiting_full = false;
        }
        if let Some(remote) = &mut self.remote {
            remote.push(bytes);
            if let Some(wake) = &self.updates {
                wake.frames.notify_one();
            }
            // The monitor is the sole sender. Order this local pause marker
            // after old frames and before the first restored local Full.
            if std::mem::take(&mut self.notify_local) {
                return Some((self.sink.clone()?, vec![0]));
            }
            return None;
        }
        Some((self.sink.clone()?, bytes))
    }
}

#[derive(Default)]
struct Lease {
    id: u64,
    cols: u16,
    frames: Vec<Vec<u8>>,
    bytes: usize,
    armed: bool,
    overflow: bool,
    oversized: bool,
    generation: Option<u32>,
}

// Wire kind 1, generation u32, dirty code 2 (Full).
fn is_full(bytes: &[u8]) -> bool {
    matches!(bytes, [1, _, _, _, _, 2, ..])
}

impl Lease {
    fn push(&mut self, bytes: Vec<u8>) {
        // A Full supersedes every queued diff, including after an overflow.
        if is_full(&bytes) {
            self.generation = Some(u32::from_le_bytes(bytes[1..5].try_into().unwrap()));
            self.frames.clear();
            self.bytes = 0;
            self.overflow = false;
        } else if self.overflow || (!self.armed && self.frames.is_empty()) {
            return;
        }
        if bytes.len() > BYTE_LIMIT {
            self.oversized = true;
        } else if self.bytes + bytes.len() > BYTE_LIMIT || self.frames.len() >= FRAME_LIMIT {
            self.frames.clear();
            self.bytes = 0;
            self.overflow = true;
            self.armed = false;
        } else {
            self.bytes += bytes.len();
            self.frames.push(bytes);
        }
    }
}

pub(crate) struct RemoteTerminal {
    runtime: TerminalSessionRuntime,
    link: Arc<Link>,
    run: Run,
    id: u64,
}

impl TerminalSessionRuntime {
    pub(crate) fn is_controlled(&self, id: TerminalId) -> bool {
        self.link(id).is_ok_and(|link| {
            let view = link.view.lock().unwrap();
            view.local_active || view.remote_active()
        })
    }

    pub(crate) fn attach_link(
        &self,
        request: reverie_core::peer::link::Attach<'_>,
    ) -> Result<RemoteTerminal, device_link::Error> {
        let reverie_core::peer::link::Attach {
            run,
            cols,
            rows,
            take_control,
            frames,
            lease,
            permit,
        } = request;
        self.enqueue_attach(
            run,
            (cols, rows),
            take_control,
            frames,
            move || lease.retire(),
            |queue, batch| permit.accept(queue, batch),
        )
    }

    fn enqueue_attach(
        &self,
        run: Run,
        (cols, rows): (u16, u16),
        take_control: bool,
        frames: Arc<tokio::sync::Notify>,
        retire: impl FnOnce() + Send + 'static,
        insert: impl FnOnce(
            &tokio::sync::mpsc::Sender<link::Batch>,
            link::Batch,
        ) -> Result<(), device_link::Error>,
    ) -> Result<RemoteTerminal, device_link::Error> {
        use device_link::Error;
        if !valid_grid(cols, rows) {
            return Err(Error::Policy);
        }
        let _guard = self.lifecycle.lock().unwrap();
        self.require_resolved(run.session_id)
            .map_err(|_| Error::Retired)?;
        let link = self.link(run.terminal_id).map_err(|_| Error::Retired)?;
        let mut view = link.view.lock().unwrap();
        if !take_control && (view.remote_active() || (view.local_active && self.window_visible())) {
            return Err(Error::Refused);
        }
        link.start_writer().map_err(|_| Error::Offline)?;
        let queue = link.queue().ok_or(Error::Offline)?;
        // Reserve the eventual restore before accepting this controller.
        // Broadcasts and local row requests may fill every other slot.
        let reclaim = queue
            .clone()
            .try_reserve_owned()
            .map_err(|_| Error::Deferred)?;
        let id = link.next_id();
        let marker = link.next_id();
        let mut commands = vec![
            EngineCommand::SetWindowVisible(true),
            EngineCommand::SetFrontendActive(true),
        ];
        commands.extend(View::resize_batch(marker, cols, rows));
        let batch = self.remote_batch(run, commands);
        let current = self.current_terminal_by_session.lock().unwrap();
        if current.get(&run.session_id) != Some(&run.terminal_id) {
            return Err(Error::Retired);
        }
        insert(&queue, batch)?;
        // Until admission succeeds, the previous lease keeps its queue slot
        // and its screen. Retire it under the view lock without an intervening
        // desktop resize. Its eventual drop cannot release the new lease.
        view.disconnect();
        view.notify_local = true;
        view.remote = Some(Lease {
            cols,
            id,
            ..Lease::default()
        });
        view.barrier = Some(marker);
        view.awaiting_full = true;
        view.updates = Some(Watch {
            frames,
            retire: Box::new(retire),
            reclaim: Some(reclaim),
        });
        drop(current);
        drop(view);
        Ok(RemoteTerminal {
            runtime: self.clone(),
            link,
            run,
            id,
        })
    }

    fn remote_batch(&self, run: Run, commands: Vec<EngineCommand>) -> link::Batch {
        let runs = self.current_terminal_by_session.clone();
        link::Batch {
            commands,
            current: Some(Box::new(move || {
                runs.lock().unwrap().get(&run.session_id) == Some(&run.terminal_id)
            })),
        }
    }

    pub(super) fn local_write(
        &self,
        id: TerminalId,
        cmd: impl FnOnce(u64) -> EngineCommand,
    ) -> Result<()> {
        let link = self.link(id)?;
        let view = link.view.lock().unwrap();
        ensure!(
            !view.remote_active() && !view.awaiting_full,
            "terminal control is unavailable"
        );
        let wait = link.begin(cmd)?;
        drop(view);
        write_result(wait()?)
    }
}

fn write_result(event: EngineEvent) -> Result<()> {
    match event {
        EngineEvent::Ack { result, .. } => result.map_err(anyhow::Error::msg),
        _ => bail!("unexpected write reply"),
    }
}

impl RemoteTerminal {
    fn view(&self) -> Result<MutexGuard<'_, View>> {
        let view = self.link.view.lock().unwrap();
        ensure!(
            view.remote
                .as_ref()
                .is_some_and(|lease| lease.id == self.id),
            "terminal control released"
        );
        ensure!(
            self.runtime
                .is_current_terminal_for_session(Some(self.run.session_id), self.run.terminal_id)
                && Arc::ptr_eq(&self.link, &self.runtime.link(self.run.terminal_id)?),
            "terminal run changed"
        );
        Ok(view)
    }

    pub(crate) fn accept_link_action(
        &self,
        generation: u32,
        action: reverie_peer::terminal::TerminalAction,
        permit: &reverie_core::peer::link::TerminalPermit<'_>,
    ) -> Result<reverie_core::peer::link::HostReply, device_link::Error> {
        self.enqueue_action(generation, action, |queue, batch| {
            permit.accept(queue, batch)
        })
    }

    fn enqueue_action(
        &self,
        generation: u32,
        action: reverie_peer::terminal::TerminalAction,
        insert: impl FnOnce(
            &tokio::sync::mpsc::Sender<link::Batch>,
            link::Batch,
        ) -> Result<(), device_link::Error>,
    ) -> Result<reverie_core::peer::link::HostReply, device_link::Error> {
        use device_link::Error;
        use reverie_peer::terminal::TerminalAction;
        let mut view = self.view().map_err(|_| device_link::Error::Retired)?;
        let lease = view.remote.as_ref().ok_or(device_link::Error::Retired)?;
        let current = self.runtime.current_terminal_by_session.lock().unwrap();
        if !lease.armed
            || lease.overflow
            || lease.oversized
            || view.barrier.is_some()
            || view.awaiting_full
            || lease.generation != Some(generation)
            || current.get(&self.run.session_id) != Some(&self.run.terminal_id)
        {
            return Err(device_link::Error::Retired);
        }
        let queue = self.link.queue().ok_or(Error::Offline)?;
        let request_id = self.link.next_id();
        let history = matches!(action, TerminalAction::History { .. });
        let mut pending = None;
        let mut resize = None;
        let commands = match action {
            TerminalAction::Resize { cols, rows } => {
                resize = Some(cols);
                View::resize_batch(request_id, cols, rows).into()
            }
            other => {
                let command = match other {
                    TerminalAction::Input { input } => EngineCommand::Input {
                        request_id,
                        bytes: input.into_bytes(),
                    },
                    TerminalAction::Paste { text } => EngineCommand::PasteText { request_id, text },
                    TerminalAction::History {
                        start_id,
                        count,
                        generation,
                    } => {
                        let budget = (BYTE_LIMIT - 17) / (2 + 16 * usize::from(lease.cols));
                        EngineCommand::ReadRows {
                            request_id,
                            start_id,
                            count: (count as usize).min(budget),
                            generation,
                        }
                    }
                    _ => return Err(Error::Protocol),
                };
                pending = Some(self.link.pending(request_id));
                vec![command]
            }
        };
        let run = self.run;
        let batch = self.runtime.remote_batch(run, commands);
        insert(&queue, batch)?;
        if let Some(cols) = resize {
            view.remote = Some(Lease {
                cols,
                id: self.id,
                ..Lease::default()
            });
            view.barrier = Some(request_id);
            view.awaiting_full = true;
        }
        let runtime = self.runtime.clone();
        Ok(Box::new(move || {
            let Some(pending) = pending else {
                return Ok(None);
            };
            let event = pending.wait()?;
            if history {
                if let EngineEvent::Rows { bytes, .. } = event {
                    return Ok(Some(bytes));
                }
                return Err(Error::Protocol);
            }
            write_result(event).map_err(|_| Error::Offline)?;
            runtime
                .update_record(run.terminal_id, |r| r.last_active_at = Instant::now())
                .map_err(|_| Error::Retired)?;
            Ok(None)
        }))
    }

    pub(crate) fn drain(&mut self) -> Result<Vec<Vec<u8>>> {
        let mut view = self.view()?;
        let lease = view.remote.as_mut().unwrap();
        ensure!(!lease.oversized, "terminal frame exceeds stream limit");
        if lease.overflow {
            self.link.send(EngineCommand::Reseed)?;
            lease.overflow = false;
        }
        lease.armed |= !lease.frames.is_empty();
        lease.bytes = 0;
        Ok(std::mem::take(&mut lease.frames))
    }
}

impl Drop for RemoteTerminal {
    fn drop(&mut self) {
        let mut view = self.link.view.lock().unwrap();
        if view
            .remote
            .as_ref()
            .is_some_and(|lease| lease.id == self.id)
        {
            let _ = view.reclaim(&self.link, self.runtime.window_visible());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Vec<u8> {
        vec![1, 1, 0, 0, 0, 2]
    }

    #[test]
    fn overflow_discards_dependent_frames_until_full() {
        let mut lease = Lease::default();
        let diff = vec![1, 1, 0, 0, 0, 1];
        lease.push(diff.clone());
        assert!(lease.frames.is_empty());
        lease.push(full());
        for _ in 0..FRAME_LIMIT {
            lease.push(diff.clone());
        }
        assert!(lease.overflow && lease.frames.is_empty());
        lease.push(diff.clone());
        assert!(lease.frames.is_empty());
        lease.push(full());
        lease.push(diff.clone());
        assert_eq!(lease.frames, [full(), diff]);
        lease.push(vec![0; BYTE_LIMIT]);
        assert!(lease.overflow && lease.frames.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn paused_host_writer_keeps_remote_key_and_resize_before_local_reclaim() {
        use reverie_peer::terminal::TerminalAction;
        use std::io::Read;
        let runtime = TerminalSessionRuntime::default();
        let run = Run {
            session_id: SessionId::new_v4(),
            terminal_id: TerminalId::new_v4(),
        };
        let (stream, mut host) = reverie_core::local_ipc::LocalStream::pair().unwrap();
        host.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut read = || {
            let mut header = [0; 5];
            host.read_exact(&mut header).unwrap();
            let mut bytes = vec![0; u32::from_le_bytes(header[1..].try_into().unwrap()) as usize];
            host.read_exact(&mut bytes).unwrap();
            serde_json::from_slice::<EngineCommand>(&bytes).unwrap()
        };
        let link = Arc::new(Link::from_stream(stream, None, (80, 24)));
        runtime
            .links
            .lock()
            .unwrap()
            .insert(run.terminal_id, link.clone());
        runtime
            .current_terminal_by_session
            .lock()
            .unwrap()
            .insert(run.session_id, run.terminal_id);
        assert!(
            runtime
                .enqueue_attach(
                    run,
                    (110, 34),
                    false,
                    Arc::default(),
                    || {},
                    |_, _| Err(device_link::Error::Retired)
                )
                .is_err()
        );
        assert!(!runtime.is_controlled(run.terminal_id));
        assert!(link.view.lock().unwrap().barrier.is_none());
        let retired = Arc::new(AtomicBool::new(false));
        let signal = retired.clone();
        let mut terminal = runtime
            .enqueue_attach(
                run,
                (90, 30),
                false,
                Arc::default(),
                move || signal.store(true, Ordering::Release),
                |queue, batch| {
                    queue
                        .try_send(batch)
                        .map_err(|_| device_link::Error::Deferred)
                },
            )
            .unwrap();
        assert!(matches!(read(), EngineCommand::SetWindowVisible(true)));
        assert!(matches!(read(), EngineCommand::SetFrontendActive(true)));
        assert!(matches!(
            read(),
            EngineCommand::Resize {
                cols: 90,
                rows: 30,
                ..
            }
        ));
        assert!(matches!(read(), EngineCommand::ReadRows { count: 0, .. }));
        assert!(matches!(read(), EngineCommand::Reseed));
        let barrier = link.view.lock().unwrap().barrier.unwrap();
        link.reply(
            barrier,
            EngineEvent::Rows {
                request_id: barrier,
                bytes: vec![],
            },
        );
        link.frame(full());
        terminal.drain().unwrap();
        let (here, paused) = std::sync::mpsc::channel();
        let (resume, wait) = std::sync::mpsc::channel();
        let _reply = terminal
            .enqueue_action(
                1,
                TerminalAction::Input {
                    input: "remote".into(),
                },
                |queue, mut batch| {
                    let current = batch.current.take().unwrap();
                    batch.current = Some(Box::new(move || {
                        let ok = current();
                        here.send(()).unwrap();
                        wait.recv_timeout(Duration::from_secs(3)).unwrap();
                        ok
                    }));
                    queue
                        .try_send(batch)
                        .map_err(|_| device_link::Error::Offline)
                },
            )
            .unwrap();
        paused.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(
            terminal
                .enqueue_action(
                    1,
                    TerminalAction::Resize {
                        cols: 101,
                        rows: 40
                    },
                    |_, _| Err(device_link::Error::Deferred)
                )
                .is_err()
        );
        assert!(link.view.lock().unwrap().barrier.is_none());
        let _resize = terminal
            .enqueue_action(
                1,
                TerminalAction::Resize {
                    cols: 100,
                    rows: 40,
                },
                |queue, batch| {
                    queue
                        .try_send(batch)
                        .map_err(|_| device_link::Error::Offline)
                },
            )
            .unwrap();
        let mut broadcasts = 0;
        while link.send(EngineCommand::Reseed).is_ok() {
            broadcasts += 1;
        }
        assert!(broadcasts > 0);
        runtime
            .set_frontend_active(run.terminal_id, true, true)
            .unwrap();
        assert!(retired.load(Ordering::Acquire));
        resume.send(()).unwrap();
        assert!(matches!(read(),EngineCommand::Input{bytes,..} if bytes==b"remote"));
        assert!(matches!(
            read(),
            EngineCommand::Resize {
                cols: 100,
                rows: 40,
                ..
            }
        ));
        assert!(matches!(read(), EngineCommand::ReadRows { count: 0, .. }));
        assert!(matches!(read(), EngineCommand::Reseed));
        for _ in 0..broadcasts {
            assert!(matches!(read(), EngineCommand::Reseed));
        }
        link.send(EngineCommand::Input {
            request_id: link.next_id(),
            bytes: b"local".to_vec(),
        })
        .unwrap();
        assert!(matches!(read(), EngineCommand::SetFrontendActive(true)));
        assert!(matches!(read(), EngineCommand::SetWindowVisible(true)));
        assert!(matches!(
            read(),
            EngineCommand::Resize {
                cols: 80,
                rows: 24,
                ..
            }
        ));
        assert!(matches!(read(), EngineCommand::ReadRows { count: 0, .. }));
        assert!(matches!(read(), EngineCommand::Reseed));
        assert!(matches!(read(),EngineCommand::Input{bytes,..} if bytes==b"local"));
    }

    #[cfg(unix)]
    #[test]
    fn local_reclaim_fences_old_lease_and_late_frames() {
        let runtime = TerminalSessionRuntime::default();
        let run = Run {
            session_id: SessionId::new_v4(),
            terminal_id: TerminalId::new_v4(),
        };
        let (stream, _host) = reverie_core::local_ipc::LocalStream::pair().unwrap();
        let link = Arc::new(Link::from_stream(stream, None, (80, 24)));
        runtime
            .links
            .lock()
            .unwrap()
            .insert(run.terminal_id, link.clone());
        runtime
            .current_terminal_by_session
            .lock()
            .unwrap()
            .insert(run.session_id, run.terminal_id);
        let attach = |cols, rows, take_control| {
            runtime.enqueue_attach(
                run,
                (cols, rows),
                take_control,
                Arc::default(),
                || {},
                |queue, batch| {
                    queue
                        .try_send(batch)
                        .map_err(|_| device_link::Error::Deferred)
                },
            )
        };
        let rejected = |terminal: &RemoteTerminal| {
            assert!(matches!(
                terminal.enqueue_action(
                    1,
                    reverie_peer::terminal::TerminalAction::Input {
                        input: "rejected".into()
                    },
                    |_, _| panic!("retired input reached the host queue")
                ),
                Err(device_link::Error::Retired)
            ));
        };
        let mut first = attach(90, 30, false).unwrap();
        assert!(runtime.is_controlled(run.terminal_id));
        assert!(attach(80, 24, false).is_err());
        let barrier = link.view.lock().unwrap().barrier.unwrap();
        link.frame(full());
        assert!(first.drain().unwrap().is_empty());
        rejected(&first);
        link.reply(
            barrier,
            EngineEvent::Rows {
                request_id: barrier,
                bytes: vec![],
            },
        );
        link.frame(full());
        assert_eq!(first.drain().unwrap(), [full()]);
        runtime
            .set_frontend_active(run.terminal_id, true, true)
            .unwrap();
        rejected(&first);
        assert!(matches!(
            attach(90, 30, false),
            Err(device_link::Error::Refused)
        ));
        let (tx, rx) = std::sync::mpsc::channel();
        runtime
            .attach(
                run.terminal_id,
                Channel::new(move |response| {
                    if let InvokeResponseBody::Raw(bytes) = response {
                        tx.send(bytes).unwrap();
                    }
                    Ok(())
                }),
            )
            .unwrap();
        let seed = || {
            let marker = link.view.lock().unwrap().barrier.unwrap();
            link.frame(full());
            assert!(rx.try_recv().is_err());
            link.reply(
                marker,
                EngineEvent::Rows {
                    request_id: marker,
                    bytes: vec![],
                },
            );
            link.frame(full());
        };
        let mut phone = attach(42, 50, true).unwrap();
        seed();
        assert_eq!(rx.try_recv().unwrap(), [0]);
        assert_eq!(phone.drain().unwrap(), [full()]);
        assert!(runtime.write_input(run.terminal_id, b"old").is_err());
        assert!(runtime.paste_text(run.terminal_id, "old".into()).is_err());
        assert!(
            runtime
                .enqueue_attach(
                    run,
                    (60, 40),
                    true,
                    Arc::default(),
                    || {},
                    |_, _| Err(device_link::Error::Retired)
                )
                .is_err()
        );
        assert!(phone.drain().is_ok());
        let mut tablet = attach(60, 40, true).unwrap();
        rejected(&phone);
        drop(phone);
        seed();
        assert_eq!(rx.try_recv().unwrap(), [0]);
        assert_eq!(tablet.drain().unwrap(), [full()]);
        drop(tablet);
        seed();
        assert_eq!(rx.try_recv().unwrap(), full());
        runtime.set_window_visible(false);
        let mut hidden = attach(80, 24, false).unwrap();
        runtime.set_window_visible(true);
        runtime
            .set_frontend_active(run.terminal_id, true, false)
            .unwrap();
        assert!(hidden.drain().is_ok());
        runtime
            .set_frontend_active(run.terminal_id, true, true)
            .unwrap();
        assert!(hidden.drain().is_err());
        runtime
            .set_frontend_active(run.terminal_id, false, false)
            .unwrap();
        let mut second = attach(90, 30, false).unwrap();
        drop(first);
        assert!(second.drain().is_ok());
        runtime
            .current_terminal_by_session
            .lock()
            .unwrap()
            .insert(run.session_id, TerminalId::new_v4());
        assert!(second.drain().is_err());
        drop(second);
        assert!(!runtime.is_controlled(run.terminal_id));
    }
}
