//! Single-run PTY and VT owner. The host keeps the command sender alive across
//! viewer disconnects and forwards events without blocking this worker.
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use crossbeam_channel::{Receiver, Sender, TryRecvError, bounded, select};
use reverie_core::TerminalSpawnSpec;
use reverie_core::pty::{PtyController, PtyProcess};
use reverie_core::terminal::{TerminalColor, TerminalId};
use serde::{Deserialize, Serialize};

use super::ghostty::{GhosttyTerminalState, TerminalResizeAnchor};
use super::wire::{encode_frame, encode_row_band};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct EngineConfig {
    pub terminal_id: TerminalId,
    pub spawn_spec: TerminalSpawnSpec,
    pub target_frames: Option<usize>,
    pub foreground: TerminalColor,
    pub background: TerminalColor,
    pub frontend_active: bool,
    pub window_visible: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum EngineCommand {
    Resize {
        cols: u16,
        rows: u16,
        anchor: Option<TerminalResizeAnchor>,
    },
    Input {
        bytes: Vec<u8>,
        request_id: u64,
    },
    PasteText {
        text: String,
        request_id: u64,
    },
    ReadRows {
        start_id: u64,
        count: usize,
        generation: u32,
        request_id: u64,
    },
    SetDefaultColors {
        foreground: TerminalColor,
        background: TerminalColor,
    },
    SetFrontendActive(bool),
    SetWindowVisible(bool),
    Reseed,
    Stop {
        force: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum EngineEvent {
    Started {
        pid: Option<u32>,
    },
    Title(String),
    Progress {
        frames_emitted: usize,
        bytes_read: usize,
    },
    Frame(Vec<u8>),
    Rows {
        request_id: u64,
        bytes: Vec<u8>,
    },
    Ack {
        request_id: u64,
        result: Result<(), String>,
    },
    Exited(EngineExit),
    Failed(String),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct EngineExit {
    pub frames_emitted: usize,
    pub chunks_read: usize,
    pub bytes_read: usize,
    pub rust_elapsed_ms: f64,
    pub total_emit_ms: f64,
    pub avg_emit_ms: f64,
    pub max_emit_ms: f64,
    pub child_success: bool,
}

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const INITIAL_INPUT_DELAY: Duration = Duration::from_millis(1_800);
const READ_BUFFER_BYTES: usize = 4096;
const PTY_READ_QUEUE_CAPACITY: usize = 256;
const PTY_DRAIN_MAX_BYTES: usize = 64 * 1024;
const PTY_DRAIN_MAX_CHUNKS: usize = 64;
const TERMINAL_FRAME_INTERVAL: Duration = Duration::from_millis(16);
const SYNC_OUTPUT_FRAME_TIMEOUT: Duration = Duration::from_millis(1000);

#[derive(Debug)]
enum PtyReadEvent {
    Chunk(Vec<u8>),
    Exited { child_success: bool },
    Failed(String),
}

struct PtyReadBatch {
    bytes: Vec<u8>,
    chunks: usize,
    deferred_event: Option<DeferredPtyReadEvent>,
}

enum DeferredPtyReadEvent {
    Exited { child_success: bool },
    Failed(String),
}

// Worker-side view state. The backend no longer tracks follow-tail: scrolling is
// frontend-driven (decisions.md D6), so the worker always keeps the VT pinned to
// the active tail. It emits frames for the selected terminal while the main
// window is visible. PTY output is parsed even while frame delivery is paused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TerminalViewportState {
    frontend_active: bool,
    window_visible: bool,
}

/// The sender belongs to the host, not an individual subscription. Dropping
/// it means the host itself is going away and cannot supervise this PTY.
#[cfg(test)]
pub(crate) fn run_engine(
    config: EngineConfig,
    commands: Receiver<EngineCommand>,
    emit: impl FnMut(EngineEvent),
) -> Result<()> {
    run_engine_with_spawn(config, commands, PtyProcess::spawn, emit)
}

pub(crate) fn run_engine_with_spawn(
    config: EngineConfig,
    commands: Receiver<EngineCommand>,
    spawn: impl FnOnce(TerminalId, &TerminalSpawnSpec) -> Result<PtyProcess>,
    mut emit: impl FnMut(EngineEvent),
) -> Result<()> {
    match run_worker(config, commands, spawn, &mut emit) {
        Ok(exit) => {
            emit(EngineEvent::Exited(exit));
            Ok(())
        }
        Err(error) => {
            emit(EngineEvent::Failed(format!("{error:#}")));
            Err(error)
        }
    }
}

/// Guard against initialization failures, channel loss and worker panics.
struct ChildGuard(Option<PtyController>);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(controller) = self.0.take() {
            let _ = controller.terminate_now();
        }
    }
}

fn run_worker(
    config: EngineConfig,
    commands: Receiver<EngineCommand>,
    spawn: impl FnOnce(TerminalId, &TerminalSpawnSpec) -> Result<PtyProcess>,
    emit: &mut impl FnMut(EngineEvent),
) -> Result<EngineExit> {
    let mut spec = config.spawn_spec;
    let terminal_id = config.terminal_id;
    let mut terminal = GhosttyTerminalState::new(spec.cols, spec.rows)?;
    terminal.set_default_colors(config.foreground, config.background)?;
    let process =
        spawn(terminal_id, &spec).context("failed to spawn terminal session PTY process")?;
    let pid = process.pid();
    let (reader, controller) = process.split();
    let mut guard = ChildGuard(Some(controller.clone()));
    let (read_tx, read_rx) = bounded(PTY_READ_QUEUE_CAPACITY);
    spawn_pty_reader_thread(terminal_id, reader, read_tx)?;
    let (write_tx, ack_rx) = spawn_pty_writer_thread(controller.clone())?;
    let responses = write_tx.clone();
    terminal.on_pty_write(move |data| {
        let _ = responses.try_send(PtyWrite {
            bytes: data.to_vec(),
            request_id: None,
        });
    })?;
    emit(EngineEvent::Started { pid });

    let started = Instant::now();
    let mut initial_input = spec.initial_input.take().map(|text| {
        let mut bytes = text.into_bytes();
        bytes.push(b'\r');
        (started + INITIAL_INPUT_DELAY, bytes)
    });
    let mut pty = PtyControl {
        controller,
        write_tx,
        stop_at: None,
    };
    let mut viewport = TerminalViewportState {
        frontend_active: config.frontend_active,
        window_visible: config.window_visible,
    };
    let mut generation = 1;
    let mut last_title = None;
    let mut pending_frame = true;
    let mut pending_seed = false;
    let mut last_frame_emit = started
        .checked_sub(TERMINAL_FRAME_INTERVAL)
        .unwrap_or(started);
    let mut sync_output_started_at = None;
    let mut metrics = EngineExit::default();
    // Avoid flooding a slow subscriber with counters. Always deliver the
    // trailing count, even when the PTY goes quiet without a visible frame.
    let mut progress_due = started;
    let mut pending_progress = false;

    loop {
        // Bound the number processed per turn so an input flood cannot starve
        // the PTY reader or indefinitely defer a paint or an accepted stop.
        let applied = apply_terminal_commands(
            terminal_id,
            &commands,
            &mut terminal,
            Some(&mut pty),
            &mut viewport,
            &mut generation,
            emit,
        )?;
        pending_frame |= applied.needs_frame;
        pending_seed |= applied.seed;
        let now = Instant::now();
        if let Some(stop_at) = pty.stop_at {
            initial_input = None;
            if stop_at <= now {
                pty.controller.terminate_now()?;
                pty.stop_at = None;
            }
        }
        if initial_input.as_ref().is_some_and(|(at, _)| *at <= now)
            && let Some((_, bytes)) = initial_input.take()
            && let Err(crossbeam_channel::TrySendError::Full(write)) =
                pty.write_tx.try_send(PtyWrite {
                    bytes,
                    request_id: None,
                })
        {
            initial_input = Some((now + TERMINAL_FRAME_INTERVAL, write.bytes));
        }
        // An explicit bind needs one baseline even for an inactive viewer.
        // Ongoing frame delivery remains gated by visibility.
        if pending_seed
            || terminal_frame_ready(
                pending_frame,
                last_frame_emit,
                &viewport,
                &terminal,
                &mut sync_output_started_at,
                now,
            )?
        {
            metrics.emit_frame(&mut terminal, generation, emit)?;
            pending_frame = false;
            pending_seed = false;
            last_frame_emit = Instant::now();
            pending_progress = true;
        }
        let now = Instant::now();
        if pending_progress && now >= progress_due {
            metrics.progress(emit);
            progress_due = now + PROGRESS_INTERVAL;
            pending_progress = false;
        }
        let frame_timeout = terminal_frame_wait_timeout(
            pending_frame,
            last_frame_emit,
            &viewport,
            sync_output_started_at,
            now,
        );
        let timeout = frame_timeout
            .into_iter()
            .chain(
                initial_input
                    .as_ref()
                    .map(|(at, _)| at.saturating_duration_since(now)),
            )
            .chain(pty.stop_at.map(|at| at.saturating_duration_since(now)))
            .chain(pending_progress.then(|| progress_due.saturating_duration_since(now)))
            .min();
        match wait_for_terminal_worker_event(&commands, &read_rx, &ack_rx, timeout)? {
            TerminalWorkerEvent::Command(command) => {
                let applied = apply_terminal_command(
                    terminal_id,
                    command,
                    &mut terminal,
                    Some(&mut pty),
                    &mut viewport,
                    &mut generation,
                    emit,
                )?;
                pending_frame |= applied.needs_frame;
                pending_seed |= applied.seed;
            }
            TerminalWorkerEvent::Ack(event) => emit(event),
            TerminalWorkerEvent::Pty(PtyReadEvent::Chunk(chunk)) => {
                let batch = drain_pty_read_batch(chunk, &read_rx)?;
                metrics.chunks_read += batch.chunks;
                metrics.bytes_read += batch.bytes.len();
                terminal.write(&batch.bytes);
                if let Some(raw) = terminal.title()
                    && last_title.as_ref() != Some(&raw)
                {
                    last_title = Some(raw.clone());
                    emit(EngineEvent::Title(raw));
                }
                terminal.scroll_bottom();
                pending_frame = true;
                pending_progress = true;
                match batch.deferred_event {
                    Some(DeferredPtyReadEvent::Exited { child_success }) => {
                        metrics.child_success = child_success;
                        break;
                    }
                    Some(DeferredPtyReadEvent::Failed(message)) => bail!(message),
                    None => (),
                }
            }
            TerminalWorkerEvent::Pty(PtyReadEvent::Exited { child_success }) => {
                metrics.child_success = child_success;
                break;
            }
            TerminalWorkerEvent::Pty(PtyReadEvent::Failed(message)) => bail!(message),
            TerminalWorkerEvent::FrameDeadline => (),
        }
    }

    guard.0 = None;
    #[cfg(unix)]
    pty.controller.finish_reaped_group();
    for ack in ack_rx.try_iter() {
        emit(ack);
    }
    if pending_frame && terminal_frame_interval(&viewport).is_some() {
        metrics.emit_frame(&mut terminal, generation, emit)?;
        pending_progress = true;
    }
    if pending_progress {
        metrics.progress(emit);
    }
    metrics.rust_elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    if metrics.frames_emitted > 0 {
        metrics.avg_emit_ms = metrics.total_emit_ms / metrics.frames_emitted as f64;
    }
    Ok(metrics)
}

impl EngineExit {
    fn progress(&self, emit: &mut impl FnMut(EngineEvent)) {
        emit(EngineEvent::Progress {
            frames_emitted: self.frames_emitted,
            bytes_read: self.bytes_read,
        });
    }

    fn emit_frame(
        &mut self,
        terminal: &mut GhosttyTerminalState<'_, '_>,
        generation: u32,
        emit: &mut impl FnMut(EngineEvent),
    ) -> Result<()> {
        let frame = terminal.frame()?;
        let started = Instant::now();
        emit(EngineEvent::Frame(encode_frame(&frame, generation)));
        let elapsed = started.elapsed().as_secs_f64() * 1000.0;
        self.total_emit_ms += elapsed;
        self.max_emit_ms = self.max_emit_ms.max(elapsed);
        self.frames_emitted += 1;
        Ok(())
    }
}

struct PtyWrite {
    bytes: Vec<u8>,
    request_id: Option<u64>,
}

struct PtyControl {
    controller: PtyController,
    write_tx: Sender<PtyWrite>,
    stop_at: Option<Instant>,
}

/// A CLI can stop reading its input. Keep writes ordered on a separate thread
/// so that a blocked paste cannot prevent a resize, PTY drain or stop.
fn spawn_pty_writer_thread(
    controller: PtyController,
) -> Result<(Sender<PtyWrite>, Receiver<EngineEvent>)> {
    let (writes, input) = bounded::<PtyWrite>(128);
    let (ack, replies) = bounded(128);
    thread::Builder::new()
        .name(format!("reverie-pty-writer-{}", controller.terminal_id()))
        .spawn(move || {
            for write in input {
                let result = controller
                    .write_input(&write.bytes)
                    .map_err(|err| err.to_string());
                if let Some(request_id) = write.request_id
                    && ack.send(EngineEvent::Ack { request_id, result }).is_err()
                {
                    break;
                }
            }
        })
        .context("failed to spawn terminal writer thread")?;
    Ok((writes, replies))
}
fn drain_pty_read_batch(
    first_chunk: Vec<u8>,
    receiver: &Receiver<PtyReadEvent>,
) -> Result<PtyReadBatch> {
    let mut bytes = first_chunk;
    let mut chunks = 1;
    let mut deferred_event = None;

    while chunks < PTY_DRAIN_MAX_CHUNKS && bytes.len() < PTY_DRAIN_MAX_BYTES {
        match receiver.try_recv() {
            Ok(PtyReadEvent::Chunk(chunk)) => {
                chunks += 1;
                bytes.extend_from_slice(&chunk);
            }
            Ok(PtyReadEvent::Exited { child_success }) => {
                deferred_event = Some(DeferredPtyReadEvent::Exited { child_success });
                break;
            }
            Ok(PtyReadEvent::Failed(message)) => {
                deferred_event = Some(DeferredPtyReadEvent::Failed(message));
                break;
            }
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                bail!("terminal reader disconnected before reporting process exit")
            }
        }
    }

    Ok(PtyReadBatch {
        bytes,
        chunks,
        deferred_event,
    })
}

fn spawn_pty_reader_thread(
    terminal_id: TerminalId,
    mut reader: reverie_core::pty::PtyReader,
    sender: Sender<PtyReadEvent>,
) -> Result<()> {
    thread::Builder::new()
        .name(format!("reverie-pty-reader-{terminal_id}"))
        .spawn(move || {
            let result = (|| -> Result<()> {
                let mut buf = [0_u8; READ_BUFFER_BYTES];
                loop {
                    let read = reader.read_chunk(&mut buf)?;
                    if read == 0 {
                        break;
                    }
                    if sender
                        .send(PtyReadEvent::Chunk(buf[..read].to_vec()))
                        .is_err()
                    {
                        return Ok(());
                    }
                }

                let status = reader.wait()?;
                let _ = sender.send(PtyReadEvent::Exited {
                    child_success: status.success(),
                });
                Ok(())
            })();

            if let Err(error) = result {
                let _ = sender.send(PtyReadEvent::Failed(error.to_string()));
            }
        })
        .context("failed to spawn terminal reader thread")?;
    Ok(())
}

/// Result of draining the worker's command queue for one loop iteration. The
/// session generation is bumped in place on resize (see `apply_terminal_commands`),
/// so this only reports whether a frame should be emitted afterward.
#[derive(Clone, Copy, Debug, Default)]
struct AppliedCommands {
    needs_frame: bool,
    seed: bool,
}

enum TerminalWorkerEvent {
    Command(EngineCommand),
    Ack(EngineEvent),
    Pty(PtyReadEvent),
    FrameDeadline,
}

fn apply_terminal_commands(
    terminal_id: TerminalId,
    receiver: &Receiver<EngineCommand>,
    terminal: &mut GhosttyTerminalState<'_, '_>,
    mut controller: Option<&mut PtyControl>,
    viewport_state: &mut TerminalViewportState,
    generation: &mut u32,
    emit: &mut impl FnMut(EngineEvent),
) -> Result<AppliedCommands> {
    let mut applied = AppliedCommands::default();

    for command in receiver.try_iter().take(16) {
        let next = apply_terminal_command(
            terminal_id,
            command,
            terminal,
            controller.as_deref_mut(),
            viewport_state,
            generation,
            emit,
        )?;
        applied.needs_frame |= next.needs_frame;
        applied.seed |= next.seed;
    }

    Ok(applied)
}

fn apply_terminal_command(
    terminal_id: TerminalId,
    command: EngineCommand,
    terminal: &mut GhosttyTerminalState<'_, '_>,
    controller: Option<&mut PtyControl>,
    viewport_state: &mut TerminalViewportState,
    generation: &mut u32,
    emit: &mut impl FnMut(EngineEvent),
) -> Result<AppliedCommands> {
    let mut applied = AppliedCommands::default();
    match command {
        EngineCommand::Resize { cols, rows, anchor } => {
            terminal.resize_with_anchor(cols, rows, anchor)?;
            // Resize the PTY only once the VT has the new size. The CLI redraws
            // on the SIGWINCH this sends, and its output is read on this same
            // worker after this command, so it always lands in the resized VT.
            if let Some(controller) = controller {
                controller.controller.resize(cols, rows)?;
            }
            // Reflow renumbers rows, so bump the generation immediately; the
            // forced Full frame that follows carries the new generation, and
            // a history-range request drained after this resize is served at
            // (and tagged with) the post-resize generation.
            *generation = generation.saturating_add(1);
            applied.needs_frame = true;
        }

        EngineCommand::Input { bytes, request_id } => {
            enqueue_input(controller, Ok(bytes), request_id, emit);
        }
        EngineCommand::PasteText { text, request_id } => {
            enqueue_input(controller, terminal.encode_paste(&text), request_id, emit);
        }
        EngineCommand::Reseed => {
            terminal.force_next_full_frame();
            applied.seed = true;
        }
        EngineCommand::Stop { force } => {
            let pty = controller.context("stop requires a PTY")?;
            if force {
                pty.stop_at = Some(Instant::now());
            } else if pty.stop_at.is_none() {
                pty.controller.request_terminate();
                pty.stop_at = Some(Instant::now() + Duration::from_millis(400));
            }
        }
        EngineCommand::ReadRows {
            start_id,
            count,
            generation: requested_generation,
            request_id,
        } => {
            // Map the requested stable id to a buffer position using the live
            // floor (oldest_id = lines_evicted): below the cap oldest_id is 0
            // so id == position; a requested id below the floor (its row has
            // evicted) clamps to position 0, the oldest still-buffered row.
            let oldest_id = terminal.oldest_id();
            let start = start_id.saturating_sub(oldest_id) as usize;
            // Serve the band only if the frontend's generation still matches
            // the live one; a resize the frontend has not seen yet renumbers
            // rows, so an old-generation request is answered with an empty
            // band (the frontend re-seeds and re-requests against the new
            // generation). The reply is always stamped with the live
            // generation so the frontend can re-check on receipt.
            let rows = if requested_generation == *generation {
                // A read error must NOT kill the worker (that would take the
                // whole session down over a transient scroll-back read). Log
                // it and serve an empty band, which the `read_terminal_rows`
                // caller receives normally and the frontend re-requests.
                // `read_rows` already restores the viewport pin even on error.
                match terminal.read_rows(start, count) {
                    Ok(rows) => rows,
                    Err(error) => {
                        eprintln!(
                            "[reverie-terminal] read_rows failed for terminal {terminal_id} \
                             (start_id={start_id}, count={count}): {error}"
                        );
                        Vec::new()
                    }
                }
            } else {
                Vec::new()
            };
            // Echo the ACTUAL served start id (= served position + floor): a
            // request whose id fell below the floor is keyed by the frontend
            // at the floor, not at its (now evicted) requested id.
            let served_start_id = oldest_id.saturating_add(start as u64);
            let band = encode_row_band(&rows, *generation, served_start_id);
            emit(EngineEvent::Rows {
                request_id,
                bytes: band,
            });
        }
        EngineCommand::SetDefaultColors {
            foreground,
            background,
        } => {
            terminal.set_default_colors(foreground, background)?;
            applied.needs_frame = true;
        }
        EngineCommand::SetFrontendActive(active) => {
            viewport_state.frontend_active = active;
            if active && viewport_state.window_visible {
                terminal.force_next_full_frame();
                applied.needs_frame = true;
            }
        }
        EngineCommand::SetWindowVisible(visible) => {
            viewport_state.window_visible = visible;
            if visible && viewport_state.frontend_active {
                terminal.force_next_full_frame();
                applied.needs_frame = true;
            }
        }
    }
    Ok(applied)
}

fn enqueue_input(
    controller: Option<&mut PtyControl>,
    bytes: Result<Vec<u8>>,
    request_id: u64,
    emit: &mut impl FnMut(EngineEvent),
) {
    let queued = bytes.and_then(|bytes| {
        let pty = controller.context("input requires a PTY")?;
        if pty.stop_at.is_some() {
            bail!("terminal is stopping");
        }
        pty.write_tx
            .try_send(PtyWrite {
                bytes,
                request_id: Some(request_id),
            })
            .map_err(|_| anyhow::anyhow!("terminal input queue is full or unavailable"))
    });
    if let Err(error) = queued {
        emit(EngineEvent::Ack {
            request_id,
            result: Err(error.to_string()),
        });
    }
}

fn wait_for_terminal_worker_event(
    command_rx: &Receiver<EngineCommand>,
    read_rx: &Receiver<PtyReadEvent>,
    ack_rx: &Receiver<EngineEvent>,
    timeout: Option<Duration>,
) -> Result<TerminalWorkerEvent> {
    let timer = timeout
        .map(crossbeam_channel::after)
        .unwrap_or_else(crossbeam_channel::never);
    select! {
        recv(command_rx) -> command => command
            .map(TerminalWorkerEvent::Command)
            .context("terminal command channel disconnected"),
        recv(read_rx) -> event => event
            .map(TerminalWorkerEvent::Pty)
            .context("terminal reader disconnected before reporting process exit"),
        recv(ack_rx) -> event => event
            .map(TerminalWorkerEvent::Ack)
            .context("terminal writer disconnected"),
        recv(timer) -> _ => Ok(TerminalWorkerEvent::FrameDeadline),
    }
}

fn terminal_frame_interval(state: &TerminalViewportState) -> Option<Duration> {
    if state.frontend_active && state.window_visible {
        Some(TERMINAL_FRAME_INTERVAL)
    } else {
        None
    }
}

fn terminal_frame_due(
    pending_frame: bool,
    last_frame_emit: Instant,
    state: &TerminalViewportState,
    now: Instant,
) -> bool {
    pending_frame
        && terminal_frame_interval(state)
            .is_some_and(|interval| now.saturating_duration_since(last_frame_emit) >= interval)
}

fn terminal_frame_wait_timeout(
    pending_frame: bool,
    last_frame_emit: Instant,
    state: &TerminalViewportState,
    sync_output_started_at: Option<Instant>,
    now: Instant,
) -> Option<Duration> {
    if !pending_frame {
        return None;
    }
    let interval = terminal_frame_interval(state)?;
    let frame_due_at = last_frame_emit.checked_add(interval).unwrap_or(now);
    let deadline = if let Some(started_at) = sync_output_started_at {
        let sync_due_at = started_at
            .checked_add(SYNC_OUTPUT_FRAME_TIMEOUT)
            .unwrap_or(now);
        frame_due_at.max(sync_due_at)
    } else {
        frame_due_at
    };
    Some(deadline.saturating_duration_since(now))
}

fn terminal_frame_ready(
    pending_frame: bool,
    last_frame_emit: Instant,
    state: &TerminalViewportState,
    terminal: &GhosttyTerminalState<'_, '_>,
    sync_output_started_at: &mut Option<Instant>,
    now: Instant,
) -> Result<bool> {
    if !terminal_frame_due(pending_frame, last_frame_emit, state, now) {
        return Ok(false);
    }

    if terminal.sync_output_mode()? {
        let started_at = sync_output_started_at.get_or_insert(now);
        if now.saturating_duration_since(*started_at) < SYNC_OUTPUT_FRAME_TIMEOUT {
            return Ok(false);
        }
        *sync_output_started_at = Some(now);
        return Ok(true);
    }

    *sync_output_started_at = None;
    Ok(true)
}

#[cfg(test)]
mod tests;
