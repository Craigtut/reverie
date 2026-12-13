# Terminal continuity, agent hooks and activity

[Decision record](README.md) · [Host lifecycle](session-host.md) · [Existing terminal design](../terminal/README.md)

An application restart no longer implies a terminal restart. Native resume still means a fresh process. No raw terminal bytes, grid snapshots or scrollback are added to persistent storage.

## Split the existing worker by ownership

The [engine](../../../apps/desktop/src-tauri/src/terminal/engine.rs) owns the PTY and Ghostty. [Desktop links](../../../apps/desktop/src-tauri/src/terminal/runtime/link.rs) correlate replies and replace the WebView channel on attachment. The full client protocol below extends this single-viewer path.

| Host engine | Runtime | Viewer |
| --- | --- | --- |
| Own PTY reader, writer, child wait, VT, command queue, title observations, byte and activity counters. | Own launch context and native binding, agent-specific title policy, interaction routing, frame demand and controller selection. | Hold row mirror, canvas, focus, selection, IME and scroll anchor. |
| Respond to terminal queries via the existing PTY callback even with no viewer. | Route callbacks by RunKey, replace a lost sink, verify lifecycle before arming input. | Drop old subscriptions on tab change or connection loss. |
| Encode frames and rows once. | Forward binary payloads unchanged and schedule bounded requests. | Decode and batch paints as today. Never use React elements for cells. |

Keep Ghostty confined to the VT worker. A blocking reader feeds a bounded queue. Worker serializes output, VT reads, resizes, terminal responses and snapshots. Prevent an operation flood from starving PTY reads. Do not block the worker on a slow socket, WebView callback, approval wait or database write. Give stop and control delivery reserved capacity. Always drain terminal output while detached and keep last-output timestamps current independent of frame emission.

## Bind and handoff

1. Runtime observes `Running(RunKey)`. Request control or an allowed read-only view through the [client protocol](connections.md). Acquire an attachment ID even if the same TerminalId was previously visible. Never call `start_session` to repair a lost subscription.
2. Establish the event reader first. Send Bind with the requested grid only for a controller. Preserve the last valid grid when no device controls the session. Never resize to zero when hidden. Other viewers can follow the controlling grid or show a controlled-elsewhere state.
3. Apply pending theme and resize on the VT worker. Preserve the existing order in `apply_terminal_command`. Resize Ghostty with the appropriate tracked anchor before resizing the PTY so CLI redraw lands in the new grid. On partial failure stop accepting geometry-dependent input, report the mismatch and reconcile dimensions before seeding. Do not claim success while sizes disagree.
4. Call [force_next_full_frame](../../../apps/desktop/src-tauri/src/terminal/ghostty.rs) and send the current viewport even if the CLI is completely quiet. Bind returns current modes, generation and an ordered Full seed. Never wait for a new output byte to unblank a terminal.
5. The client clears previous stream state, validates the Full and installs the baseline. Arm input only after current run, lease and seed agree. Discard a late Full as well as a late diff from an earlier attachment. Preserve the user's draft independently. Never send it just because control returned.
6. On release or connection loss, revoke write capability, detach the sink, cancel its queued history requests and keep the worker. A new controller gets a new lease, measured grid and fresh Full.

The [current binary format](../terminal/wire-protocol.md) uses kind 1 for a viewport frame and kind 2 for a row band. Keep the little-endian payloads and stable row IDs. Add stream metadata outside those bytes. Scope each message by RunKey, attachment ID and stream sequence. Preserve the VT generation across reattachment unless a resize or explicit generation reset occurred. A new attachment invalidates its predecessor even at the same generation. A gap in a partial sequence requires another Full. Retain the old image as visibly stale until the new seed arrives. Never merge across generations.

The host emits a single authoritative stream to the runtime. Use one encoder and fan out there. If another viewer needs a Full, request a fresh broadcast seed or use a verified current mirror. Multiple independent reads consuming Ghostty dirty flags can lose diffs. Default to one live controlling viewer plus status elsewhere for the first implementation.

## History and flow control

- Preserve [stable row coverage](../terminal/scrollback-coverage-design.md), frontend-driven scrolling and [resize anchoring](../terminal/resize-reflow-anchoring.md). A history request carries request ID, stream, generation and absolute row range. Clamp to retained rows and the existing 4,096-row engine cap. Apply a separate byte budget for remote replies. A trimmed or stale range returns its actual start, current floor and explicit stale/empty outcome.
- Keep the existing 100 MiB lazy scrollback limit per VT for the first measurement. Report actual private memory and shared mappings separately. Do not infer cost by multiplying the cap or summing shared pages.
- A slow subscriber has a bounded outbound queue. On overflow discard its dependent diffs, mark it unsynchronized and schedule a new seed once writable. Never silently drop PTY input or a lifecycle event. If control delivery cannot recover, close the subscription with a resumable reason and require a snapshot.
- Preserve [bracketed paste and terminal modes](../../../apps/desktop/src-tauri/src/terminal/ghostty.rs) at the host. Input and paste are distinct operations. Validate stream and lease again before enqueueing. Serialize paste and adjacent input. On an ambiguous disconnect return an uncertain outcome. Never replay keystrokes.
- The shell can keep [useTerminalSession](../../../apps/desktop/web/hooks/useTerminalSession.ts) and the existing Tauri binary channel as adapters during cutover. Split its launch and listener setup from attachment and viewport state. Keep [frame backlog handling](../../../apps/desktop/web/terminal/frameBacklog.ts) as a second line of defense. Do not double-encode or turn frame bytes into JSON arrays.

## Preserve agent behavior across runtime replacement

A launched process keeps its environment, hook settings and helper paths. Recreating a listener on a new ephemeral port during boot leaves that process pointing at a dead endpoint. Move the *stable ingress* into its host. Keep interpretation behind a replaceable runtime subscriber.

| Source | Per-run responsibility | Recovery |
| --- | --- | --- |
| Claude | Host binds a loopback hook endpoint and per-run token before launch. Runtime writes launch settings and records the injected session ID only with spawn evidence. | Preserve the settings path and token. Replay exact SessionStart binding, including a deliberate in-TUI conversation switch. Reinstall transcript polling for that native ID. |
| Codex | Host receives token-bound events through the staged forwarder. Runtime owns config/trust generation and exact native ID correlation. | Restore the matching rollout watch after rebinding. Do not guess the latest log by cwd. Retain a callable trusted helper at the launch path. |
| Cortex | Runtime runs scoped metadata discovery and state-file watching. Host retains launch time, cwd and identity evidence required to resume capture. | Reconcile the native state and matching outstanding request before writing any decision. An ambiguous match stays unbound. |
| All | Host observes raw title, progress, exact start and exit. Runtime applies title policy, timeline, completion and re-entry logic. | Never let an exit or title from an old run update its replacement. |

Keep the [activity pipeline](../activity-ingestion.md). The host validates hook origin and captures bounded, versioned facts required to interpret the event. Refactor [hook_server](../../../packages/reverie-core/src/hook_server.rs) to separate HTTP and pending-response lifetime from normalization. The runtime feeds the existing [correlator](../../../apps/desktop/src-tauri/src/correlator.rs), reconciler and persistence, then publishes the committed state. Keep source sequence, host fact sequence and client view revision distinct.

The host retains a bounded in-memory event window until acknowledged. Preserve a separate current summary of native identity, pending interactions and exit evidence even if older events roll off. On reconnect, take a snapshot and its high-water sequence atomically and continue with subsequent events. If the runtime cursor is inside the retained window, replay only missing facts. Otherwise raise a gap, rebuild from authoritative pending state and native logs, and mark any remaining uncertainty. Never infer a completed turn from a missing activity source. An exited detached host leaves minimal private final evidence for later reconciliation. No promise of an exhaustive tool-event log.

Do not call `begin_run` on reattach. Bind watches to the same run, deduplicate replayed facts and preserve reviewed/unseen timestamps. Restore live registrations before starting idle parking. Exclude disconnected or uncertain activity from idle eligibility until reconciled. Keep the existing [idle policy](../../../apps/desktop/src-tauri/src/terminal/reaper.rs) for healthy, safely parkable sessions and protect any live controller and unresolved response.

## Approvals and inter-agent communication

The [approval registry](../../../packages/reverie-core/src/approval.rs) owns waiting channels. Keep each HTTP request open in the host with its original monotonic deadline. The current HTTP timeout is 570 seconds. Register the waiter before advertising the request. Bind replies to RunKey, request identity and a per-wait nonce. Enforce current permission and control at the runtime, then compare and consume exactly one waiter in the host. Reconnection never extends the deadline. If it lapses, return the existing no-decision behavior and point the UI to the agent terminal. Never infer consent. A lost reply is queried by interaction ID, never blindly resent. Preserve Cortex's separate decision-file path in [resolve_permission](../../../apps/desktop/src-tauri/src/commands.rs) on the execution machine.

[The bridge](../../../apps/desktop/src-tauri/src/bridge.rs) currently chooses a per-app socket, and [ConnectionService](../../../packages/reverie-core/src/connection_service.rs) keeps live registrations and waiters in memory. Bind a stable per-run agent-facing endpoint at the host. Authenticate the existing session-scoped helper there and forward authenticated requests over the private owner channel. Retain policy, messages, request decisions and DB access in the runtime. Reconstruct registrations and pending requests on adoption from authoritative rows and host facts. Do not forward machine-level remote credentials to agents.

During downtime fail new bridge calls with an explicit temporary unavailability result. Preserve the helper connection where possible. Do not fabricate a delivery or clear an undelivered message. Rebind the next call without restarting the CLI. Give in-flight mutations stable request IDs before retrying. A waiting bridge client may need to query its prior request after reconnect. Keep the pre-turn hook bounded and return no extra context if unavailable. Test the existing degraded helper behavior outside Reverie. Device connectivity does not authorize new agent-to-agent connections.

## Evidence before cutover

- Drive a real PTY fixture producing a known scrollback sentinel, a continuous counter, full-screen redraw, terminal queries, Unicode and bracketed paste. Kill the application mid-output, leave the host running, then bind an empty client. Verify same process identity, counter progression, correct grid, retained reachable sentinel and a working input round trip.
- Repeat with a quiet prompt, resize during handoff, an evicted anchor, stale history and a stalled subscriber. Check the existing [performance budgets](../terminal/performance-and-acceptance.md) on the focused local path before and after IPC.
- Disconnect during native capture, permission wait, pre-turn message delivery and final exit for each supported adapter. Exercise an expired decision and concurrent replies. Assert one accepted answer, no duplicate launch, no false success and no fabricated completion.
- Stop while the child floods output or a helper retains the PTY. Control and termination must make progress. Record only timings, IDs scoped to test runs and byte counts in diagnostics.
