# WP4 runtime parity review

The coordinator selected GPT-6.3 Astra for this review. The [subsequent desktop session work](device-links-evidence.md#runtime-parity-and-desktop-sessions) extends the disposable integration beyond the snapshot reviewed here.

Independent review on 2026-12-13 of the working tree based on `b7b7f20`. I compared the former worker tests (removed in WP6) with the [stream requirements](device-links.md#reverie-protocol-on-streams), [test matrix](device-links-implementation.md#test-matrix) and open items from the [previous review](device-links-wp4-followup.md).

The previously missing application cases passed on loopback. The correction below addresses the ordering issue I found during review. I found no remaining blocker in the WP4 application cases reviewed. This review closes no gate.

## Corrected finding

Initially the viewer could start a second attachment before the first one reached the owner. The [dispatcher](../../../packages/reverie-core/src/peer/link/owner.rs) starts independent tasks. Each [open](../../../packages/reverie-core/src/peer/link/terminal.rs) reads its own first instruction before registering the lease. An older task delayed at that read could resume after the newer view had its first frame and retire the newer lease. I identified this schedule by inspection.

The corrected [viewer](../../../packages/reverie-peer/src/viewer/terminal.rs) serializes openings by run within each connection. It starts an independent reader before writing Attach. That reader holds the opening lock until the owner responds or the stream ends, even when the caller never polls frames. By inspection, a waiting attach times out after six seconds. If the reader itself times out after 16 seconds, that run stays blocked until reconnect. I did not exercise these timeout branches.

I reran the [regressions](../../../packages/reverie-core/src/peer/link/tests/terminal/parity.rs). With the first stream held before owner registration and its frames unpolled, a second opening waited while another run could open. After the owner handled the first request, the replacement received its own full frame and delivered the only input. In the reset case, dropping the first input and suspending the queued viewer retired its pending attach. A fresh request succeeded after the earlier stream closed.

## Reproduced results

I ran these commands locally with disposable identities, discovery off, loopback endpoints and in-memory stores.

```sh
cargo test --offline --locked -p reverie-core --features device-link-loopback --lib peer::link::tests:: -- --test-threads=2
cargo test --offline --locked -p reverie-core --features device-link-loopback --lib peer::link::tests::agents:: -- --test-threads=2
cargo test --offline --locked -p reverie-core --features device-link-loopback --lib peer::link::tests::terminal:: -- --test-threads=2
```

The first run passed 21 tests in 35.13 seconds. During review the agent fixture gained separate registration replacement and restart scenarios. The second run passed all five agent tests in 7.90 seconds, including the revised assertions. After the attachment correction, all 11 terminal tests passed in 22.96 seconds. The selections overlap.

| Contract | Evidence and limits |
| --- | --- |
| I6 decisions | The [decision fixture](../../../packages/reverie-core/src/peer/link/tests/decision.rs) decodes a phone command and resolves a real approval waiter through a fixture controller. Removal before acceptance leaves the question available for denial. Acceptance first allows exactly one answer after removal. The reservation covers queue insertion. The pause inside the accepted closure occurs after the reservation ends. Desktop digest matching and native hook delivery were outside this fixture. |
| I6 messages | The [agent fixture](../../../packages/reverie-core/src/peer/link/tests/agents.rs) pauses a decoded message on either side of insertion while keeping the route alive. Removal first leaves the transcript empty and the received index unchanged. Acceptance first stores one message and advances the acknowledgement. This isolates the grant check from route cleanup. |
| Desktop agents | The revised conversation checks matching workspace IDs, local scope isolation, destination-only approval, distinct local connection IDs, offline disappearance and restoration of both routes before replying. Both transcripts contain the same two ordered messages. Changing only the registration secret rejects the old destination immediately and replaces the source alias. A separate restart changes the epoch. Both reject stale sends. This resolves the missing registration case identified during review. |
| I11 delivery | The [loopback writer](../../../packages/device-link/src/driver/frame.rs) accepts the length and one payload byte before failing. The [control test](../../../packages/reverie-core/src/peer/link/tests/control.rs) observes offline Pending, a different connection, one lookup of the original ID, Unknown and zero accepted mutations. The separate lost-receipt test covers an accepted operation that finishes during reconnect. The prefix observation is at the sender. |
| Projections | A changed availability flag pushes both updates without a repository edit. A blocked projection allows a receipt to progress. Neither test measures congestion latency. |
| I6, I10 and I11 terminals | [Desktop fixtures](../../../packages/reverie-core/src/peer/link/tests/terminal.rs) exercise both directions and independent suspension. The phone cases cover history, resize, expiry, takeover, duplicate sequence, replacement after a first frame, release and reacquisition. Duplicate input reaches the simulated host once. The duplicate test drives the stream handler directly. The replacement test uses the dispatcher and pauses an old command before insertion. |

## Source-only checks and scope

The former pairing tests span two layers now. The [application fixture](../../../packages/reverie-core/src/peer/link/tests/mod.rs) checks matching numbers and both machine bindings after approval. [Attempt tests](../../../packages/device-link/src/pairing/tests/attempts.rs) cover competing claims and obsolete approvals. [Node tests](../../../packages/device-link/src/pairing/node/tests.rs) cover reconnect and removal. I did not rerun the lower-layer tests. The old SSH host string check has no corresponding application field.

The [desktop controller](../../../apps/desktop/src-tauri/src/peers/links/mod.rs) returns a link receiver from test-only startup. WP5 still needs to connect that receiver to the serving loop, keep one owner across reconnects, retain the viewer per grant, publish local changes and retire offline routes on removal. A paired node reporting a connection does not establish that both workspace projections or agent directories are ready. The revised agent fixture waits for both routes after reconnect. The [desktop frame test](../../../apps/desktop/src-tauri/src/terminal/wire.rs) now checks all prefixes of a populated frame and band with an optional hyperlink trailer.

I did not run desktop builds, repository-wide checks, the SSH suite, platform trials or benchmarks. I used no installed data, credential store or external machine.
