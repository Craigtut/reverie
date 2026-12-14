# WP4 correction review

The coordinator selected GPT-6.3 Astra for this independent review on 2026-12-13.

Reviewed the working tree based on `b7b7f20` on 2026-12-13. This is an independent source review of the [original findings](device-links-wp4-review.md). I read the test bodies and ran no tests, builds or dependency queries. I used no network, installed app, vault, device list or real data. No result below is a reproduced pass.

Keep WP4 open for the missing [test matrix](device-links-implementation.md#test-matrix) cases below. The revised source addresses the seven original findings and the additional schedules found during this review. I found no remaining high-priority issue in the reviewed paths. Execution of the revised tests still needs separate evidence.

## Additional schedules corrected during review

- Initial attach previously passed the grant check before snapshot and view preparation, then sent host commands synchronously before starting its timer. [Screens::open](../../../packages/reverie-core/src/peer/link/terminal.rs) now starts the deadline before setup and watches for reset and release while setup runs. [The desktop](../../../apps/desktop/src-tauri/src/terminal/runtime/remote.rs) queues one demand and resize batch under the view and run locks. The insertion checks the attachment, deadline and exact connection. The delayed-attach fixture expects zero claims after dropping the sender, expiry despite an early renewal, or removal. The desktop fixture separately checks that rejected insertion leaves the view unclaimed and the barrier clear.
- Restoration previously depended on free queue space after disconnect. Local broadcasts could fill the slots left by remote traffic. A device lease now reserves a [writer](../../../apps/desktop/src-tauri/src/terminal/runtime/link.rs) slot before acquisition. The paused-writer fixture fills ordinary capacity with reseeds, reclaims and checks that the host sees the restored grid before the next local key.
- History could previously finish after takeover while the frame producer was blocked. Desktop disconnect now retires the shared attachment synchronously before waking the producer. The revised takeover fixture releases history after retirement and before forcing a frame error. It then checks the retained input and history handles.
- A replacement lookup could previously race a definite local send failure in either order. The updated viewer resolves both schedules as described in row 4 below.

## What the corrections and tests support

| Original finding | Evidence from inspection |
| --- | --- |
| 1. Ordering | The per-link FIFO serializes remote input, indivisible resize batches and reclaim. The Unix paused-writer fixture decodes commands from a local stream, checks the remote and restored grids in order, and verifies failed resize insertion leaves no barrier. Its local key uses `Link::send` directly. |
| 2. Lease expiry | The command loop pins the in-progress read across acknowledgement completions. It bounds outstanding replies and waits outside seat state. History drops its strong seat reference before waiting. The [withheld-history fixture](../../../packages/reverie-core/src/peer/link/tests/terminal.rs) checks an input echo, explicit renewal and eventual expiry while the simulated reply is blocked. It does not stall desktop IPC. |
| 3. Accepted operation | [Owner::control](../../../packages/reverie-core/src/peer/link/owner.rs) keeps the pairing, viewer and operation marker on the blocking worker. The [replacement fixture](../../../packages/reverie-core/src/peer/link/tests/control.rs) keeps the worker paused before recording the result through repeated lookups, then expects one accepted mutation and one final repository lookup. This requires the same Owner across reconnects. |
| 4. Definite failure | [The driver](../../../packages/reverie-peer/src/viewer/driver.rs) tracks the requested lookup ID. [The outbox](../../../packages/reverie-peer/src/viewer/outbox.rs) lets a definite failure supersede a matching Pending or Unknown, consumes a matching obsolete lookup, and keeps final outcomes across disconnect. The new tests cover both lookup orders, mismatched IDs, expiry notification, no replay and immediate disconnect after a completed receipt. |
| 5. History identity | The owner and [viewer](../../../packages/reverie-peer/src/viewer/terminal.rs) now check the band itself. Tests cover generation, backward start, excessive count and truncation, allowing a forward shift for eviction. The takeover test now covers retirement before frame closure. |
| 6. Route replacement | [Registration](../../../packages/reverie-core/src/connection_service/paired/exchange.rs) checks connection authority under the route lock. Cleanup holds a bounded worker permit and uses the old connection or retired grant. The [replacement test](../../../packages/reverie-core/src/peer/link/tests/agents.rs) attempts late publication and explicit stale cleanup, then checks the new exchange. |
| 7. Allocation | [The codec](../../../packages/reverie-peer/src/link/codec.rs) counts decoded UTF-8 bytes before owned JSON decoding. Tests cover exact limits and one byte over with escaped ASCII and surrogate pairs. [The frame reader](../../../packages/reverie-peer/src/link/frame.rs) walks rows, cells and link trailers. The truncation test uses a zero-row frame. Add a populated desktop frame and truncate inside its cells and trailer. |

## Priority, isolation and coverage

[Outgoing streams](../../../packages/device-link/src/pairing/streams.rs) select the kind priority before writing the opener. Accepted streams set the return writer's priority after validating the opener and before exposing the channel. [The native worker](../../../packages/device-link/src/driver/frame.rs) acknowledges that change before accepting the next write. The blocked 2 MiB projection fixture checks receipt progress on a separate stream. It cannot distinguish priority levels or establish latency under congestion.

The manifests keep device-link optional. The core link module, viewer driver and terminal queue are feature gated. The default hub still checks authority under its lock and SSH route publication retains its existing behavior. This is a source-level isolation check only.

Still missing from the inspected stream tests are a reset mid-command with lookup and zero replay, both paused removal orders for an actual one-time decision and message, projection invalidation without a workspace commit, and explicit parity for duplicate terminal input, attachment replacement and release. This review closes no gate.
