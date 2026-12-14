# Pairing save and cancellation review

Independent review, 2026-12-13. GPT-6.3 Astra, as identified by the coordinator. Working tree based on `b7b7f20`, including revisions during review.

## Disposition

The focused tests and source support closing [R2 and R3](device-links-protocol-review.md) and [WP3-1](device-links-wp3-review.md) for the reusable crate. The revised disposable desktop adapter addresses both issues raised during inspection. One desktop integration case remains open below. Keep Gate B open. This review covers save outcomes, concurrency and the native result projection only.

## What I verified

- **R2.** In [trust.rs](../../../packages/device-link/src/pairing/trust.rs), the adapter calls `CommitPermit::write` after reversible preparation. [Guard::begin_write](../../../packages/device-link/src/pairing/attempt.rs) checks the attempt, pairing, phase, deadline and original connection under the attempt lock. A cancellation or network change that wins first prevents activation. Once the permit wins, the writer owns the result. The public cancel call waits through `Writing` outside the command queue. Both roles passed pauses before and after permission, including expiry and disconnect. Reopening the memory store agreed with the stored row, including an unknown write that had actually succeeded.
- **R3.** The [save sequence](../../../packages/device-link/src/pairing/ceremony.rs) persists local activation and evidence of peer confirmation separately. Losing the receipt leaves only the joiner active. A lost or malformed final notification leaves its grant unconfirmed. A failed confirmation write preserves known activation. An unknown write reports uncertainty and stops further edits. The tests covered both possible durable outcomes at each write and reopened saved prefixes. The host gives the joiner up to three seconds within the original deadline to finish confirmation. That wait alone provides no evidence of success.
- **WP3-1.** The [public node test](../../../packages/device-link/src/pairing/node/tests.rs) paused host activation, dropped waiters, cancelled and changed networks. The saved IDs and confirmation flags agreed across progress, grant snapshots and stored rows. Removal by ID succeeded. A retained progress receiver still identified the prior attempt after replacement.

I ran the following command with disposable fixtures and loopback. All 20 selected tests passed, including the added confirmation delay case.

```sh
cargo test --offline --locked -p device-link --lib -- pairing::tests::activation i4_
```

## Desktop findings by inspection

1. **Corrected.** A successful rename followed by a failed directory sync could return unknown, then reopen a visible row without establishing durability. Revised [FileStore::load](../../../apps/desktop/src-tauri/src/peers/links/store.rs) syncs the directory on Unix after recovery and fails the load on sync error. Startup ignores the staging file.
2. **Corrected.** The [native controller](../../../apps/desktop/src-tauri/src/peers/links/mod.rs) originally discarded progress receivers and omitted the candidate pairing ID. It now retains up to 16 results by local operation, exposes the candidate separately from a known save, and includes the attempt ID on each durable grant. A historical save remains a record of that operation. The current grant list determines whether it still exists.
3. **Open for WP5.** The controller records the receiver after awaiting the vote. Dropping the outer desktop future after queueing approval but before that return can leave the operation without a progress lookup. The node still publishes the current attempt and any durable grants. Exercise this interval with a disposable controller before production wiring. Verify lookup after a subsequent attempt, or establish that the native command owner always runs through registration.

I did not build or run the desktop app, inject filesystem sync failures, simulate power loss or verify non-Unix storage. Reopening a memory snapshot tests recovery rules only. I used no installed data, vault, real identities, physical devices or external network. This review makes no finding about the rest of WP3, the separate protocol review or release readiness.
