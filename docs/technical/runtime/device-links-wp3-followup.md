# WP3 follow-up on routing and admission

The coordinator selected GPT-6.3 Astra for this independent review on 2026-12-13.

Independent source review, 2026-12-13. I found no regression in the ordering changes below. The dispositions cover [WP3-3 through WP3-5](device-links-wp3-review.md) and [R4](device-links-protocol-review.md) only. Gate B remains open. Paths are relative to [the crate source](../../../packages/device-link/src/).

## Findings

- **WP3-3. Addressed in the node.** `pairing/routes.rs` retains the original network generation for invitation routes and public hint targets. `driver/screen.rs` captures the generation before the handshake. In `driver/gate.rs`, retiring that generation excludes both later negotiation writes and winner installation under the same read/write lock. Established leases survive. The tests cover delayed pairing routes, stale hint targets and a stale preferred connection competing with a newer winner. I found no production caller of `network_changed`. Automatic OS notification remains unverified.
- **WP3-4. Addressed for explicit shutdown.** Both validator paths use `Callbacks::run` in `pairing/mod.rs`. The blocking closure holds one of 32 permits even if the waiter is cancelled. `Service::shutdown` joins submitters before draining all permits. The cancellation test in `pairing/tests/mod.rs` checks saturation and drain directly. It does not run a blocked validator through public node shutdown. A callback that never returns can still delay shutdown indefinitely.
- **WP3-5. Original scheduling defect addressed.** `pairing/node/reconnect.rs` tracks distinct addresses per pass, permits one outstanding dial per peer and increases backoff between passes. With 15 ten-second failures and less than 1.75 seconds between tries, the last of 16 stable candidates is due in under 177 seconds before scheduling delays. The paused-clock test checks route order and backoff. It never connects to a working last address. A local capacity deferral still consumes a turn because `next_route` records the choice before the driver reserves capacity. Reachability under contention remains unproven.
- **R4. Final replies fenced.** `pairing/link.rs` binds the contender before opening control. Each native write poll in `driver/frame.rs` goes through `Access::reserve` and the same grant slot that removal retires. A poll accepted before retirement can still take effect. Preference is checked provisionally during negotiation. Only a successful exchange of both values can replace the existing winner, consistent with [the wire document](device-links-wire.md). The tests in `pairing/tests/admission.rs` pause before each final request while a third grant keeps the endpoint bound, then separately drop the preferred connection's last reply and exercise the existing link. They do not force a pending native write at the instant of retirement.

## Verification limits

I inspected local source and existing tests only. I ran no tests and reproduced no runtime results. This review does not resolve the separate discovery bounds, interface handling, activation or protocol vector findings.

## Address withdrawal follow-up

2026-12-13. Coordinator record of a fresh GPT-6.3 Astra source review of WP3-6. The reviewer did not run tests. See the [live results](device-links-evidence.md#wp3-multicast).

The stock publisher constructs a response from the currently advertised addresses. The subscriber receives the snapshot from a message without a receiving interface index. Its expiry event describes the whole peer. The [route table](../../../packages/device-link/src/pairing/routes.rs) replaces the multicast hints for that pairing on each delivered snapshot. An independently added hint or a previously successful address may still be present.

The [live test](../../../packages/device-link/src/driver/discovery/live.rs) changes each publisher's advertised list from two addresses to one and back. It verifies the delivered sets for two service names. A single multicast path can carry every response. This test cannot establish which network interface delivered a record or when one receiving interface stopped hearing it. The original per-interface requirement remains distinct from the accepted [I9 cache exception](device-links-evidence.md#owner-decision-on-the-mdns-cache).
