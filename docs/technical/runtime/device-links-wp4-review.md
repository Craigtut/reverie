# WP4 independent review

Reviewer model requested and selected by the launcher was GPT-6.3 Astra. Reviewed the local working tree based on `b7b7f20` on 2026-12-13.

**Verdict** Keep WP4 open. The new handoff passed both removal schedules with a simulated screen. The desktop adapter still allows local takeover to race a host write. Slow host work can also delay lease expiry, and a replacement connection can lose the outcome of a command still running on the previous connection. These are WP4 concerns under [the stream contract](device-links.md#reverie-protocol-on-streams) and [the completion criteria](device-links-implementation.md#wp4-reverie-protocol-on-streams).

## Findings

All findings are open. The schedules below come from source inspection. The passing tests are listed separately.

### High 1. Local reclaim can overtake a remote write

`apps/desktop/src-tauri/src/terminal/runtime/remote.rs:264-285,300-350` validates the lease and run at insertion, then releases the view and run locks before sending input. Resize also releases the view before sending three separate host commands. A local write can reclaim, restore its grid and send a local key in that gap (`remote.rs:52-84,213-225`). The old remote key or resize can then reach the host last. The stream mutex serializes individual sends only (`runtime/link.rs:49-51,81-97`). The final view check occurs after the effect.

Use one bounded ordering point per host link for local reclaim, remote commands and the resize barrier. Order the operations under the view and run locks, take the grant gate last for remote insertion, and keep blocking IPC outside the locks. Pause between validation and host send in a local stream fixture. Assert that no stale key or grid change follows reclaim. The existing test at `remote.rs:444-497` sends a late key only after reclaim has finished and never installs the link watcher.

### High 2. Slow history or host IPC can hold the lease and block input

`packages/reverie-core/src/peer/link/terminal.rs:66-125,128-158,163-188,252-258` holds the same seat mutex through history, frame drain and command application. Each producer immediately consumes its own queue entry. A history request can hold the lock through a host reply wait of up to four seconds (`apps/desktop/src-tauri/src/terminal/runtime/link.rs:87-104`). A key, frame push or renewal must wait. The six-second timeout runs only during the next read. A blocked command can extend its own lease because the code renews it after application. A detached blocking worker can retain the terminal after the stream ends.

Separate lease expiry from command completion. Give the writer ownership of ordered sends, release seat state before waiting for replies and recheck liveness at handoff. Test with a withheld history reply while input, renewal and expiry proceed. Bound blocking work across reconnects. Also move potentially blocking reclamation out of async task destruction (`remote.rs:401-411`).

### Medium 3. Receipt lookup can finish before the accepted operation

`packages/reverie-core/src/peer/link/owner.rs:109-132,193-208` serializes control within one connection. Cancelling the task leaves a started blocking worker running. A replacement can look up the operation while that worker is between acceptance and commit, or between launch reservation and finalization. `apps/desktop/src-tauri/src/peers/control.rs:50-60,192-225,336-338` maps an absent or unfinished record to `Unknown`. The viewer stops looking up anything other than `Pending` (`packages/reverie-peer/src/viewer/outbox.rs:133-139,195-221`). A successful launch can therefore lose its final receipt even when both runtimes survive.

Track in-flight operations across connection changes by pairing, viewer and operation. Return `Pending` while the original worker is running, and preserve the unknown outcome for genuinely unresolvable cases. Hold the old worker through the first lookup in a test. The current fixture releases it before reconnect and records the operation before pausing (`peer/link/tests/control.rs:33-48,184-205`).

### Medium 4. Definite send failures can lose their outcome

`packages/reverie-peer/src/viewer/driver.rs:128-146,166-188` uses a live grant check to record a local `Delivery::Unsent` result. If the link has closed, that update fails and the outbox keeps a pending lookup for a command known to be unsent. If the update succeeds, immediate disconnect clears the rejection (`viewer/outbox.rs:167-189`). A watch subscriber can miss the intermediate state. Queue expiry inside `next` also returns to the wait without notifying subscribers.

Correlate local failures with the operation and originating connection independently of permission to send. Preserve a visible unsent outcome through disconnect. Test definite failure, expiry and a reset partway through a command. Verify lookup only for uncertain delivery and zero replay in every case.

### Medium 5. Terminal end does not reliably invalidate history

`packages/reverie-peer/src/viewer/terminal.rs:117-151,217-255` accepts a matching echoed header and a bounded blob. A read error in `Frames::next` returns without closing the shared grid. If the caller retains the handles after an owner takeover, a delayed history reply can still pass both checks. The owner echoes the request separately from the actual band (`packages/reverie-core/src/peer/link/terminal.rs:261-281`). The band carries its own generation, served start and count (`apps/desktop/src-tauri/src/terminal/wire.rs:372-385`). The current fixture returns 72,000 identical bytes and tests resize only (`peer/link/tests/terminal.rs:99-104,190-220`).

Invalidate shared attachment state on terminal failure and takeover. Verify the band header against the attachment generation and bounded request, accounting for the host's eviction floor. Test a delayed valid band after takeover while retaining both handles, and an inconsistent band with a matching envelope.

### Medium 6. An old connection can overwrite a newer agent route

`packages/reverie-core/src/peer/link/owner.rs:153-160` checks the connection and then calls `Routes::online` separately. `packages/reverie-core/src/connection_service/paired/exchange.rs:171-195` replaces the link unconditionally for the same grant. If the old task resumes after the new one registered, it can replace the new route, then mark it offline on drop. The new worker's exchange fails the link check. Retirement can also perform synchronous repository writes from `Routes::drop` on a Tokio worker (`peer/link/agents.rs:51-60`, `connection_service/paired/conversation.rs:114-130`).

Serialize route publication with the exact connection check under the route lock. Keep persistence on bounded blocking workers. Test delayed old registration and cleanup after the replacement becomes ready.

### Medium 7. Field budgets apply after allocation

`packages/reverie-peer/src/link/codec.rs:134-150,168-201` decodes owned strings before checking the 8,192-byte prompt and 32 KiB message limits. Outer packet caps still bound individual reads to 128 KiB and 2 MiB respectively. The projection and directory pre-counts are useful, but they do not enforce these field limits before allocation as I9 requires.

Check bounded text before constructing owned fields, including escaped JSON. Cover exact limits and one byte over for commands and agent events. Exercise malformed and truncated terminal frames. The current six-byte header check (`link/terminal.rs:135-143`) alone cannot establish frame validity.

## Verification and remaining coverage

I reproduced 21 passing tests with Cargo offline and locked. The loopback fixtures used disposable identities and in-memory stores.

| Selection | Result |
| --- | --- |
| `reverie-core`, feature `device-link-loopback`, `peer::link::tests::`, two test threads | 11 passed, including both terminal removal orders, desktop control in both directions, suspension, idle expiry, delayed history during resize, blocked projection, receipt lookup and agent restart |
| Same crate and feature, `i6_ssh_baseline` | 1 passed. The old path accepted one simulated input after removal returned |
| `reverie-peer`, feature `device-link`, `link::` and `viewer::outbox::` | 3 profile and codec tests and 6 outbox tests passed |

Offline normal dependency trees reproduced the separation in [the evidence](device-links-evidence.md#wp4-reverie-stream-protocol-2026-12-13). Default core and desktop omitted device-link and Iroh. The enabled viewer included Iroh and retained Snow, with no core, persistence, PTY, Ghostty, speech or Tauri dependency. Inspection found feature gates on the new product paths and strict workspace decoding. The owner uses the existing projection allowlist, coalesces changes and reconciles every three seconds. The approved machine binding controls the phone role. The phone fixture exercised topic creation. The other action types share the dispatcher by inspection.

The paired runtime cases still need explicit parity checks. The old suite exercises duplicate input, replaced attachments, release and registration replacement (`packages/reverie-core/src/peer/worker/tests.rs:175-229,370-375`). The new decision test counts a closure before and after removal (`peer/link/tests/control.rs:136-153`). The agent test delivers two directories on opposite sides of removal (`peer/link/tests/agents.rs:176-209`). Add both paused schedules for an actual one-shot decision and message delivery, plus projection invalidation without a workspace commit. The lost-receipt test covers a completed command. The matrix also calls for reset during transmission.

I did not repeat broad suites, desktop builds, fuzzing, installed trials or platform checks. I used no real identities or devices. Desktop startup, vault and trust storage, the separate launch secret, consent UI and WebView integration belong to WP5 after Gate B. Installed cross-platform and latency evidence belongs to Gate C. This review closes no gate.
