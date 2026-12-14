# WP2 implementation review

2026-12-13. Independent review of the [pairing package](device-links-implementation.md#wp2-pairing-module) against the [design](device-links.md#pairing) and [test matrix](device-links-implementation.md#test-matrix). This extends the [earlier documentation audit](device-links-wp2-review.md) with source inspection and one local reproduction. The [wire review](device-links-protocol-review.md) is separate. I could not verify the reviewer model designation from this session.

## Reproduced locally

```sh
cargo test --offline --locked -p device-link --lib pairing::tests::interruptions::recovery::i4_stop_either_side_before_and_after_each_save -- --exact
```

One test passed, 95 filtered out. The [fixture](../../../packages/device-link/src/pairing/tests/interruptions/recovery.rs) ran all 24 combinations of six writes, before or after the write, stopping the host or joiner. It drops a ceremony task, waits for the survivor to see disconnection and reopens both writers and attempt registries. It retains the disposable identities and transport drivers.

| Last durable step | What the test checked on reopen |
| --- | --- |
| None, a, b or c | No grant or pin survives. Each incomplete row becomes a retired ID. |
| d | Only the joiner has an active, unconfirmed grant. Removal commits. |
| e | Both grants survive. Fresh admission and reservations succeed on both sides. Only the host has confirmation metadata. |
| Joiner confirmation | Both sides retain confirmation. Fresh admission and reservations succeed. |

The earlier rows check grant lookup and pins. The fixture does not run a command at each boundary. The [desktop process exits](device-links-evidence.md#file-recovery) give separate file recovery evidence. I did not rerun those, a platform suite, installed software or the protocol vectors.

## Implementation by inspection

- [Node service](../../../packages/device-link/src/pairing/node/service.rs) owns local host and join requests. The [invitation codec](../../../packages/device-link/src/wire/invite.rs) applies network policy on export and import. An invitation for an existing target refreshes routes. [Attempts](../../../packages/device-link/src/pairing/attempt.rs) own the claim, review and cancellation state. The facade takes the reviewed value for approval or decline and the pairing ID for removal. Its revisioned snapshot separates status from invitation and review retrieval.
- [Enrollment](../../../packages/device-link/src/pairing/mod.rs) passes the authenticated peer and decoded profile to the application, then checks binding uniqueness through the writer. The [ceremony](../../../packages/device-link/src/pairing/ceremony.rs) compares enrollments and obtains both approvals before saving. The host and joiner use the original exchange for a through e. The final joiner write records confirmation independently of activation.
- The [trust writer](../../../packages/device-link/src/pairing/trust.rs) checks the expected revision, local identity, uniqueness and permitted state transitions. The adapter must use the commit permit at the irreversible step. An unknown result stops further edits pending recovery. Removal fences local work before waiting for storage. A definite failure can leave the old file intact. [Routes](../../../packages/device-link/src/pairing/routes.rs) are separate from the grant list.
- [Admission](../../../packages/device-link/src/pairing/link.rs) checks the local grant around the bounded preface callback, after exchanging acceptance and stream values, and after driver selection. The returned link carries the approved binding and the selected connection. [Stream slots](../../../packages/device-link/src/pairing/streams.rs) live until both halves release them.

## Matrix findings

Except for the recovery run above, these conclusions come from inspection and the [recorded checks](device-links-evidence.md). Open items identify missing evidence in the material reviewed. They do not establish a runtime failure.

| ID | Evidence and disposition |
| --- | --- |
| I1 | [Interruption tests](../../../packages/device-link/src/pairing/tests/interruptions.rs) check both admission results when either validator rejects or either acceptance is lost. [Admission tests](../../../packages/device-link/src/pairing/tests/admission.rs) cover stale IDs in both roles. Pending and committed snapshots are reopened on the listener, which retires them. Open evidence for dialing from each incomplete state and for explicit unknown peers in both directions. The [driver fixture](../../../packages/device-link/src/driver/tests/refusal.rs) distinguishes an unknown outbound target, a wrong pin and a known peer with a disallowed direction. |
| I2 | Open. The one-stream listener withheld second-stream credit. [Reconnect counters](../../../packages/device-link/src/pairing/node/tests/effects.rs), separate early-data measurements and valid stream exchange do not establish the combined queued-stream sequence for current, stale and revoked grants with all handler, prompt and vault counts. |
| I3 | [Attempt tests](../../../packages/device-link/src/pairing/tests/attempts.rs) cover concurrent claim calls, wrong proof, reuse, review cancellation and late approval after replacement. The driver exercises closed pairing. Recovery resets the registry. Open distinction between advancing Tokio time by 121 seconds and expiry across OS sleep. The claim race uses threads against one attempt, not two full joining nodes. |
| I4 | The [approval fixture](../../../packages/device-link/src/pairing/tests/mod.rs) changes name, role, enrollment bytes and number separately and retries the original token. Ordered message loss, write outcomes and the six recovery boundaries have distinct fixtures. The generic self and duplicate binding tests use peer IDs and opaque keys. Open evidence for two distinct devices supplying the same Reverie machine UUID through the application validator. |
| I5 | The [route fixture](../../../packages/device-link/src/pairing/tests/attempts.rs) explicitly uses a known peer for the false address, rejects an unknown target, checks the revision and rejects a late update after removal. This covers route-table behavior. The owner's stock mDNS cache exception applies only to I9. |
| I6 | The [gate stress test](../../../packages/device-link/src/driver/gate.rs), [partial write test](../../../packages/device-link/src/driver/tests/traffic.rs), removal outcomes and later [application and file checks](device-links-evidence.md#runtime-parity-and-desktop-sessions) cover distinct parts of the matrix. The driver revokes while one stream is blocked after a prefix and a second has written a complete frame. It checks the second stream’s finish separately. |
| I7 | Subprocess output, provider panic and [desktop crash logging](../../../apps/desktop/src-tauri/src/crash_log/device_link.rs) have disposable marker coverage. Open evidence for persisted WebView state and installed diagnostic output. |
| I10 | The admission and exchange fixtures cover absent or stale values, kind and direction, excess streams, and denial of agent streams for the dial-only role. This is role-level coverage in the crate. |

No other exception was assumed. The open items above remain unverified by this review.

## Coordinator follow-up

The same reviewer inspected the subsequent revisions. The invitation handle retains a weak reference. Rendering checks the phase and both deadlines. The camera example hands the borrowed display text to a bounded import before awaiting. Desktop display copies text and QR rows for the requested local presentation. Ending the attempt prevents later calls through the handle. It cannot revoke an existing copy. The reviewer requested no further change to this API.

The reviewer also checked the two full joining nodes, the desktop UUID cases and wall clock expiry with Tokio time held still. The first checks the losing node after failure. The clock case models suspension without putting the OS to sleep. This follow-up was inspection only. See the [implementation runs](device-links-evidence.md#gate-b-follow-up) for results.

### R5 follow-up

A fresh GPT-6.3 Astra reviewer inspected the [queue model](../../../packages/device-link/src/pairing/streams/queued.rs), [reconnect cases](../../../packages/device-link/src/pairing/node/tests/effects.rs) and [admission cases](../../../packages/device-link/src/pairing/tests/admission.rs) on 2026-12-13. The reviewer ran no tests. This is the coordinator's record of the findings.

The independent queue model covers both directions and has fresh positive controls. It models the bytes in a stream opener. It cannot establish native stream timing. The [wire rule](device-links-wire.md#link-admission) now specifies what the receiver can observe. The ticket case exercises pairing. The reconnect cases exercise ordinary link negotiation. The combined early control case on the link protocol remains unverified for current, stale and removed grants. Keep I2 open.

The reviewer also confirmed the cache exception and the device-level discovery rule resolve WP3-2 and WP3-6. See [evidence](device-links-evidence.md#discovery-decision-and-admission-evidence).
