use super::*;
use crossbeam_channel::unbounded;

fn expect_rows(event: EngineEvent, replies: &Sender<Vec<u8>>) {
    match event {
        EngineEvent::Rows {
            request_id: 42,
            bytes,
        } => replies.send(bytes).unwrap(),
        unexpected => panic!("unexpected reply {unexpected:?}"),
    }
}

#[test]
fn read_rows_command_serves_a_decodable_band_at_the_current_generation() {
    use crate::terminal::wire::decode_row_band;

    let (sender, receiver) = unbounded();
    let mut terminal = GhosttyTerminalState::new(10, 3).unwrap();
    let mut viewport_state = TerminalViewportState {
        frontend_active: true,
        window_visible: true,
    };
    let mut generation: u32 = 1;

    for index in 1..=20 {
        terminal.write(format!("L{index:02}\r\n").as_bytes());
    }
    terminal.scroll_bottom();
    let _ = terminal.frame().unwrap();

    let (reply_tx, reply_rx) = unbounded();
    sender
        .send(EngineCommand::ReadRows {
            start_id: 0,
            count: 4,
            generation: 1,
            request_id: 42,
        })
        .unwrap();
    let applied = apply_terminal_commands(
        TerminalId::new_v4(),
        &receiver,
        &mut terminal,
        None,
        &mut viewport_state,
        &mut generation,
        &mut |event| expect_rows(event, &reply_tx),
    )
    .unwrap();
    // Serving a band is not a paint-triggering command.
    assert!(!applied.needs_frame);

    let band_bytes = reply_rx.recv().unwrap();
    let band = decode_row_band(&band_bytes).unwrap();
    assert_eq!(band.generation, 1);
    assert_eq!(band.start_id, 0);
    let text = band
        .rows
        .iter()
        .map(|row| row.plain_text().trim_end().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(text, vec!["L01", "L02", "L03", "L04"]);

    // After the serve the next live extract still shows the tail (the worker
    // re-pins, and read_rows restores the pin too).
    let after = terminal.frame().unwrap();
    assert!(after.scrollback.at_bottom);
}

#[test]
fn read_rows_command_returns_an_empty_band_for_a_stale_generation() {
    use crate::terminal::wire::decode_row_band;

    let (sender, receiver) = unbounded();
    let mut terminal = GhosttyTerminalState::new(10, 3).unwrap();
    let mut viewport_state = TerminalViewportState {
        frontend_active: true,
        window_visible: true,
    };
    // The live generation is 2, but the request carries the stale 1.
    let mut generation: u32 = 2;

    for index in 1..=20 {
        terminal.write(format!("L{index:02}\r\n").as_bytes());
    }
    terminal.scroll_bottom();

    let (reply_tx, reply_rx) = unbounded();
    sender
        .send(EngineCommand::ReadRows {
            start_id: 0,
            count: 4,
            generation: 1,
            request_id: 42,
        })
        .unwrap();
    apply_terminal_commands(
        TerminalId::new_v4(),
        &receiver,
        &mut terminal,
        None,
        &mut viewport_state,
        &mut generation,
        &mut |event| expect_rows(event, &reply_tx),
    )
    .unwrap();

    let band = decode_row_band(&reply_rx.recv().unwrap()).unwrap();
    // Stamped with the live generation, with no rows: the frontend drops it
    // and re-requests against the new generation.
    assert_eq!(band.generation, 2);
    assert!(band.rows.is_empty());
}

#[test]
fn read_rows_command_replies_and_the_worker_keeps_draining_after_it() {
    // A ReadRows must always reply (so the `read_terminal_rows` caller never
    // hangs) and must never break the command drain: a command queued after
    // it in the same batch is still applied. This guards the worker against
    // dying on a serve (an internal read error replies an empty band instead
    // of propagating).
    use crate::terminal::wire::decode_row_band;

    let (sender, receiver) = unbounded();
    let mut terminal = GhosttyTerminalState::new(10, 3).unwrap();
    let mut viewport_state = TerminalViewportState {
        frontend_active: true,
        window_visible: true,
    };
    let mut generation: u32 = 1;

    for index in 1..=20 {
        terminal.write(format!("L{index:02}\r\n").as_bytes());
    }
    terminal.scroll_bottom();
    let _ = terminal.frame().unwrap();

    // A ReadRows followed by a SetFrontendActive in the same drain.
    let (reply_tx, reply_rx) = unbounded();
    sender
        .send(EngineCommand::ReadRows {
            start_id: 0,
            count: 4,
            generation: 1,
            request_id: 42,
        })
        .unwrap();
    sender
        .send(EngineCommand::SetFrontendActive(false))
        .unwrap();

    apply_terminal_commands(
        TerminalId::new_v4(),
        &receiver,
        &mut terminal,
        None,
        &mut viewport_state,
        &mut generation,
        &mut |event| expect_rows(event, &reply_tx),
    )
    .unwrap();

    // The reply was sent (caller never hangs)...
    let band = decode_row_band(&reply_rx.recv().unwrap()).unwrap();
    assert_eq!(band.rows.len(), 4);
    // ...and the command queued after ReadRows was still applied, proving the
    // drain (and thus the worker loop) survived the serve.
    assert!(!viewport_state.frontend_active);

    // The serve restored the pin, so the next live extract still shows the tail.
    let after = terminal.frame().unwrap();
    assert!(after.scrollback.at_bottom);
}

#[test]
fn resize_command_bumps_the_generation_and_forces_a_full_frame() {
    // A resize bumps the per-session generation in place and the post-resize
    // frame is Full, which the frontend adopts as the new generation. This
    // pins both halves of that contract.
    let (sender, receiver) = unbounded();
    let mut terminal = GhosttyTerminalState::new(10, 3).unwrap();
    let mut viewport_state = TerminalViewportState {
        frontend_active: true,
        window_visible: true,
    };
    let mut generation: u32 = 1;

    // Drain the initial forced-full frame so the next frame reflects only
    // the resize.
    let _ = terminal.frame().unwrap();

    sender
        .send(EngineCommand::Resize {
            cols: 20,
            rows: 5,
            anchor: None,
        })
        .unwrap();
    sender
        .send(EngineCommand::Resize {
            cols: 24,
            rows: 6,
            anchor: None,
        })
        .unwrap();
    let applied = apply_terminal_commands(
        TerminalId::new_v4(),
        &receiver,
        &mut terminal,
        None,
        &mut viewport_state,
        &mut generation,
        &mut |_| panic!("unexpected reply"),
    )
    .unwrap();
    assert!(applied.needs_frame);
    assert_eq!(generation, 3);

    let frame = terminal.frame().unwrap();
    assert_eq!(
        frame.dirty,
        reverie_core::terminal::TerminalDirtyState::Full
    );
    assert_eq!(frame.cols, 24);
}

#[test]
fn terminal_commands_suppress_frame_cadence_when_frontend_backgrounds_terminal() {
    let (sender, receiver) = unbounded();
    let mut terminal = GhosttyTerminalState::new(10, 3).unwrap();
    let mut viewport_state = TerminalViewportState {
        frontend_active: true,
        window_visible: true,
    };
    let mut generation: u32 = 1;

    assert_eq!(
        terminal_frame_interval(&viewport_state),
        Some(TERMINAL_FRAME_INTERVAL)
    );

    sender
        .send(EngineCommand::SetFrontendActive(false))
        .unwrap();
    assert!(
        !apply_terminal_commands(
            TerminalId::new_v4(),
            &receiver,
            &mut terminal,
            None,
            &mut viewport_state,
            &mut generation,
            &mut |_| panic!("unexpected reply"),
        )
        .unwrap()
        .needs_frame
    );
    assert!(!viewport_state.frontend_active);
    assert_eq!(terminal_frame_interval(&viewport_state), None);

    sender.send(EngineCommand::SetFrontendActive(true)).unwrap();
    assert!(
        apply_terminal_commands(
            TerminalId::new_v4(),
            &receiver,
            &mut terminal,
            None,
            &mut viewport_state,
            &mut generation,
            &mut |_| panic!("unexpected reply"),
        )
        .unwrap()
        .needs_frame
    );
    assert!(viewport_state.frontend_active);
    assert_eq!(
        terminal_frame_interval(&viewport_state),
        Some(TERMINAL_FRAME_INTERVAL)
    );
}

#[test]
fn hidden_window_suspends_frames_and_showing_it_forces_a_full_seed() {
    let (sender, receiver) = unbounded();
    let mut terminal = GhosttyTerminalState::new(10, 3).unwrap();
    let mut viewport_state = TerminalViewportState {
        frontend_active: true,
        window_visible: true,
    };
    let mut generation: u32 = 1;

    let _ = terminal.frame().unwrap();
    sender.send(EngineCommand::SetWindowVisible(false)).unwrap();
    let hidden = apply_terminal_commands(
        TerminalId::new_v4(),
        &receiver,
        &mut terminal,
        None,
        &mut viewport_state,
        &mut generation,
        &mut |_| panic!("unexpected reply"),
    )
    .unwrap();
    assert!(!hidden.needs_frame);
    assert_eq!(terminal_frame_interval(&viewport_state), None);

    terminal.write(b"hidden output\r\n");
    sender.send(EngineCommand::SetWindowVisible(true)).unwrap();
    let shown = apply_terminal_commands(
        TerminalId::new_v4(),
        &receiver,
        &mut terminal,
        None,
        &mut viewport_state,
        &mut generation,
        &mut |_| panic!("unexpected reply"),
    )
    .unwrap();
    assert!(shown.needs_frame);
    assert_eq!(
        terminal_frame_interval(&viewport_state),
        Some(TERMINAL_FRAME_INTERVAL)
    );
    assert_eq!(
        terminal.frame().unwrap().dirty,
        reverie_core::terminal::TerminalDirtyState::Full
    );
}

#[test]
fn drain_pty_read_batch_coalesces_queued_chunks() {
    let (sender, receiver) = unbounded();
    sender.send(PtyReadEvent::Chunk(b"b".to_vec())).unwrap();
    sender.send(PtyReadEvent::Chunk(b"c".to_vec())).unwrap();

    let batch = drain_pty_read_batch(b"a".to_vec(), &receiver).unwrap();

    assert_eq!(batch.bytes, b"abc");
    assert_eq!(batch.chunks, 3);
    assert!(batch.deferred_event.is_none());
}

#[test]
fn drain_pty_read_batch_defers_exit_until_after_chunks() {
    let (sender, receiver) = unbounded();
    sender.send(PtyReadEvent::Chunk(b"b".to_vec())).unwrap();
    sender
        .send(PtyReadEvent::Exited {
            child_success: true,
        })
        .unwrap();

    let batch = drain_pty_read_batch(b"a".to_vec(), &receiver).unwrap();

    assert_eq!(batch.bytes, b"ab");
    assert_eq!(batch.chunks, 2);
    assert!(matches!(
        batch.deferred_event,
        Some(DeferredPtyReadEvent::Exited {
            child_success: true
        })
    ));
}

#[test]
fn terminal_frame_due_suppresses_background_sessions_under_output_pressure() {
    let active_frames = simulated_pending_frame_emits(true, 500, 4);
    let background_frames = simulated_pending_frame_emits(false, 500, 4);

    assert!(active_frames >= 30, "active frames: {active_frames}");
    assert_eq!(background_frames, 0);
}

#[test]
fn terminal_frame_due_flushes_pending_background_frame_when_reactivated() {
    let start = Instant::now();
    let last_frame_emit = start;
    let mut viewport_state = TerminalViewportState {
        frontend_active: false,
        window_visible: true,
    };
    let pending_frame = true;
    let next_tick = start + Duration::from_millis(80);

    assert!(!terminal_frame_due(
        pending_frame,
        last_frame_emit,
        &viewport_state,
        next_tick
    ));

    viewport_state.frontend_active = true;

    assert!(terminal_frame_due(
        pending_frame,
        last_frame_emit,
        &viewport_state,
        next_tick
    ));
}

#[test]
fn terminal_worker_wait_receives_commands_without_pty_output() {
    let (command_tx, command_rx) = unbounded();
    let (_read_tx, read_rx) = bounded::<PtyReadEvent>(1);

    command_tx
        .send(EngineCommand::SetFrontendActive(false))
        .unwrap();

    match wait_for_terminal_worker_event(&command_rx, &read_rx, &crossbeam_channel::never(), None)
        .unwrap()
    {
        TerminalWorkerEvent::Command(EngineCommand::SetFrontendActive(false)) => {}
        _ => panic!("expected frontend-active command"),
    }
}

#[test]
fn terminal_worker_wait_reports_frame_deadline() {
    let (_command_tx, command_rx) = unbounded::<EngineCommand>();
    let (_read_tx, read_rx) = bounded::<PtyReadEvent>(1);

    let event = wait_for_terminal_worker_event(
        &command_rx,
        &read_rx,
        &crossbeam_channel::never(),
        Some(Duration::ZERO),
    )
    .unwrap();

    assert!(matches!(event, TerminalWorkerEvent::FrameDeadline));
}

#[test]
fn terminal_frame_wait_timeout_tracks_frame_and_sync_deadlines() {
    let start = Instant::now();
    let viewport_state = TerminalViewportState {
        frontend_active: true,
        window_visible: true,
    };

    assert!(terminal_frame_wait_timeout(false, start, &viewport_state, None, start).is_none());
    assert_eq!(
        terminal_frame_wait_timeout(
            true,
            start,
            &viewport_state,
            None,
            start + Duration::from_millis(5),
        ),
        Some(TERMINAL_FRAME_INTERVAL - Duration::from_millis(5))
    );
    assert_eq!(
        terminal_frame_wait_timeout(
            true,
            start,
            &viewport_state,
            Some(start),
            start + Duration::from_millis(900),
        ),
        Some(Duration::from_millis(100))
    );
}

#[test]
fn terminal_frame_ready_buffers_synchronized_output_until_timeout() {
    let mut terminal = GhosttyTerminalState::new(10, 3).unwrap();
    let viewport_state = TerminalViewportState {
        frontend_active: true,
        window_visible: true,
    };
    let now = Instant::now();
    let last_frame_emit = now.checked_sub(TERMINAL_FRAME_INTERVAL).unwrap_or(now);
    let mut sync_output_started_at = None;

    terminal.write(b"\x1b[?2026h");

    assert!(
        !terminal_frame_ready(
            true,
            last_frame_emit,
            &viewport_state,
            &terminal,
            &mut sync_output_started_at,
            now,
        )
        .unwrap()
    );
    assert!(sync_output_started_at.is_some());
    assert!(
        terminal_frame_ready(
            true,
            last_frame_emit,
            &viewport_state,
            &terminal,
            &mut sync_output_started_at,
            now + SYNC_OUTPUT_FRAME_TIMEOUT,
        )
        .unwrap()
    );

    terminal.write(b"\x1b[?2026l");

    assert!(
        terminal_frame_ready(
            true,
            last_frame_emit,
            &viewport_state,
            &terminal,
            &mut sync_output_started_at,
            now + SYNC_OUTPUT_FRAME_TIMEOUT + Duration::from_millis(1),
        )
        .unwrap()
    );
    assert!(sync_output_started_at.is_none());
}

fn simulated_pending_frame_emits(active: bool, duration_ms: u64, tick_ms: u64) -> usize {
    let start = Instant::now();
    let mut last_frame_emit = start.checked_sub(TERMINAL_FRAME_INTERVAL).unwrap_or(start);
    let viewport_state = TerminalViewportState {
        frontend_active: active,
        window_visible: true,
    };
    let mut frames = 0_usize;
    let ticks = duration_ms / tick_ms;

    for tick in 0..=ticks {
        let now = start + Duration::from_millis(tick * tick_ms);
        if terminal_frame_due(true, last_frame_emit, &viewport_state, now) {
            frames += 1;
            last_frame_emit = now;
        }
    }

    frames
}

#[test]
fn terminal_frame_segments_preserve_line_boundaries_for_scrollback_reconstruction() {
    let chunk = b"one\r\ntwo\r\nthree";
    let segments = terminal_frame_segments(chunk, 512)
        .iter()
        .map(|segment| std::str::from_utf8(segment).unwrap().to_owned())
        .collect::<Vec<_>>();

    assert_eq!(segments, vec!["one\r\n", "two\r\n", "three"]);
}

#[test]
fn terminal_frame_segments_split_long_unbroken_output() {
    let chunk = b"abcdefghijkl";
    let segments = terminal_frame_segments(chunk, 5)
        .iter()
        .map(|segment| std::str::from_utf8(segment).unwrap().to_owned())
        .collect::<Vec<_>>();

    assert_eq!(segments, vec!["abcde", "fghij", "kl"]);
}
fn terminal_frame_segments(chunk: &[u8], max_segment_bytes: usize) -> Vec<&[u8]> {
    if chunk.is_empty() {
        return Vec::new();
    }

    let max_segment_bytes = max_segment_bytes.max(1);
    let mut segments = Vec::new();
    let mut start = 0_usize;

    for index in 0..chunk.len() {
        let byte = chunk[index];
        let line_break = byte == b'\n' || (byte == b'\r' && chunk.get(index + 1) != Some(&b'\n'));
        let too_large = index + 1 - start >= max_segment_bytes;

        if line_break || too_large {
            segments.push(&chunk[start..=index]);
            start = index + 1;
        }
    }

    if start < chunk.len() {
        segments.push(&chunk[start..]);
    }

    segments
}
