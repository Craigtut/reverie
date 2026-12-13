//! One controller per live host link. Controller changes and command enqueue
//! share the view lock. No host reply or peer transport waits under this lock.
use super::*;
use reverie_peer::{Run, terminal::valid_grid};
use std::sync::MutexGuard;

type Sink = Channel<InvokeResponseBody>;
const BYTE_LIMIT: usize = 1024 * 1024;
const FRAME_LIMIT: usize = 64;

pub(super) struct View {
    pub sink: Option<Sink>,
    // Keep local demand separate from window visibility and guest demand.
    pub local_active: bool,
    pub local_grid: (u16, u16),
    barrier: Option<u64>,
    awaiting_full: bool,
    remote: Option<Lease>,
    restore_grid: bool,
}

impl View {
    pub fn new(sink: Option<Sink>, local_grid: (u16, u16)) -> Self {
        Self {
            local_active: sink.is_some(),
            sink,
            local_grid,
            barrier: None,
            awaiting_full: false,
            remote: None,
            restore_grid: false,
        }
    }

    pub fn remote_active(&self) -> bool {
        self.remote.is_some()
    }

    pub fn disconnect(&mut self) {
        self.restore_grid |= self.remote.take().is_some();
        self.barrier = None;
    }

    pub fn reclaim(&mut self, link: &Link, visible: bool) -> Result<()> {
        self.disconnect();
        link.send(EngineCommand::SetFrontendActive(self.local_active))?;
        link.send(EngineCommand::SetWindowVisible(visible))?;
        if self.restore_grid {
            let (cols, rows) = self.local_grid;
            self.resize(link, cols, rows)?;
            self.restore_grid = false;
            Ok(())
        } else {
            link.send(EngineCommand::Reseed)
        }
    }

    fn resize(&mut self, link: &Link, cols: u16, rows: u16) -> Result<()> {
        link.send(EngineCommand::Resize {
            cols,
            rows,
            anchor: None,
        })?;
        // An empty row request is an ordered marker on existing hosts. Ignore
        // in-flight frames even if the previous controller used the same grid.
        let request_id = link.next_id();
        self.barrier = Some(request_id);
        self.awaiting_full = true;
        link.send(EngineCommand::ReadRows {
            request_id,
            start_id: 0,
            count: 0,
            generation: 0,
        })?;
        link.send(EngineCommand::Reseed)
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
}

// Wire kind 1, generation u32, dirty code 2 (Full).
fn is_full(bytes: &[u8]) -> bool {
    matches!(bytes, [1, _, _, _, _, 2, ..])
}

impl Lease {
    fn push(&mut self, bytes: Vec<u8>) {
        // A Full supersedes every queued diff, including after an overflow.
        if is_full(&bytes) {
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

    pub(crate) fn remote(&self, run: Run, cols: u16, rows: u16) -> Result<RemoteTerminal> {
        ensure!(valid_grid(cols, rows), "invalid terminal grid");
        let _guard = self.lifecycle.lock().unwrap();
        self.require_resolved(run.session_id)?;
        let link = self.link(run.terminal_id)?;
        let mut view = link.view.lock().unwrap();
        ensure!(
            self.is_current_terminal_for_session(Some(run.session_id), run.terminal_id),
            "terminal run changed"
        );
        ensure!(
            !(view.local_active && self.window_visible()),
            "terminal is active locally"
        );
        ensure!(!view.remote_active(), "terminal already controlled");
        let id = link.next_id();
        view.remote = Some(Lease {
            cols,
            id,
            ..Lease::default()
        });
        let result = link
            .send(EngineCommand::SetWindowVisible(true))
            .and_then(|_| link.send(EngineCommand::SetFrontendActive(true)))
            .and_then(|_| view.resize(&link, cols, rows));
        if let Err(error) = result {
            let _ = view.reclaim(&link, self.window_visible());
            return Err(error);
        }
        drop(view);
        Ok(RemoteTerminal {
            runtime: self.clone(),
            link,
            run,
            id,
        })
    }

    pub(super) fn local_write(
        &self,
        id: TerminalId,
        cmd: impl FnOnce(u64) -> EngineCommand,
    ) -> Result<()> {
        let link = self.link(id)?;
        let mut view = link.view.lock().unwrap();
        if view.remote_active() {
            view.reclaim(&link, self.window_visible())?;
        }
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

    pub(crate) fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        ensure!(valid_grid(cols, rows), "invalid terminal grid");
        let mut view = self.view()?;
        view.remote = Some(Lease {
            cols,
            id: self.id,
            ..Lease::default()
        });
        view.resize(&self.link, cols, rows)
    }

    fn request(&self, cmd: impl FnOnce(u64) -> EngineCommand) -> Result<EngineEvent> {
        let view = self.view()?;
        ensure!(
            view.remote.as_ref().unwrap().armed,
            "terminal awaiting full frame"
        );
        // A replacement run cannot become current between validation and enqueue.
        let current = self.runtime.current_terminal_by_session.lock().unwrap();
        ensure!(
            current.get(&self.run.session_id) == Some(&self.run.terminal_id),
            "terminal run changed"
        );
        let wait = self.link.begin(cmd)?;
        drop(current);
        drop(view);
        let reply = wait()?;
        drop(self.view()?);
        Ok(reply)
    }

    fn write(&self, cmd: impl FnOnce(u64) -> EngineCommand) -> Result<()> {
        write_result(self.request(cmd)?)?;
        self.runtime
            .update_record(self.run.terminal_id, |r| r.last_active_at = Instant::now())
    }

    pub(crate) fn input(&mut self, text: &str) -> Result<()> {
        self.write(|request_id| EngineCommand::Input {
            request_id,
            bytes: text.as_bytes().to_vec(),
        })
    }

    pub(crate) fn paste(&mut self, text: String) -> Result<()> {
        self.write(|request_id| EngineCommand::PasteText { request_id, text })
    }

    pub(crate) fn history(&mut self, start: u64, count: u32, generation: u32) -> Result<Vec<u8>> {
        // Cap work before asking the host to materialize a band. The wire
        // encoder estimates 16 bytes per cell. Check the actual size too.
        let cols = self.view()?.remote.as_ref().unwrap().cols;
        let budget = (BYTE_LIMIT - 17) / (2 + 16 * usize::from(cols));
        let count = (count as usize).min(4096).min(budget);
        match self.request(|request_id| EngineCommand::ReadRows {
            request_id,
            start_id: start,
            count,
            generation,
        })? {
            EngineEvent::Rows { bytes, .. } => {
                ensure!(
                    bytes.len() <= BYTE_LIMIT,
                    "terminal history exceeds stream limit"
                );
                Ok(bytes)
            }
            _ => bail!("unexpected history reply"),
        }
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
        let mut first = runtime.remote(run, 90, 30).unwrap();
        assert!(runtime.is_controlled(run.terminal_id));
        assert!(runtime.remote(run, 80, 24).is_err());
        let barrier = link.view.lock().unwrap().barrier.unwrap();
        link.frame(full());
        assert!(first.drain().unwrap().is_empty());
        assert!(first.input("early").is_err());
        link.reply(
            barrier,
            EngineEvent::Rows {
                request_id: barrier,
                bytes: vec![],
            },
        );
        link.frame(full());
        assert_eq!(first.drain().unwrap(), [full()]);
        runtime.set_frontend_active(run.terminal_id, true).unwrap();
        assert!(first.input("late").is_err());
        assert!(runtime.remote(run, 90, 30).is_err());
        runtime.set_window_visible(false);
        let mut hidden = runtime.remote(run, 80, 24).unwrap();
        runtime.set_window_visible(true);
        assert!(hidden.drain().is_err());
        runtime.set_frontend_active(run.terminal_id, false).unwrap();
        let mut second = runtime.remote(run, 90, 30).unwrap();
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
