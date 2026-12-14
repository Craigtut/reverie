# WP1 correction review

2026-12-13. Independent review requested as GPT-6.3 Astra by the coordinator. I inspected the local working tree against the [four WP1 findings](device-links-wp1-review.md) and [driver criteria](device-links-implementation.md#wp1-driver). I ran no tests and reproduced no measurements. Admission changes were outside this review. No network, credentials or device records were used.

All four causes are addressed by inspection. Runtime verification remains open pending results for the corrected tree. This review does not close WP1 or Gate B.

## High. Large frame timeout

The [factory](../../../packages/device-link/src/driver/factory.rs) sets 32 KiB per stream and 4 KiB initial connection credit. [Activation](../../../packages/device-link/src/driver/session.rs) raises connection credit to 1 MiB for 32 streams. That is 16 MiB across 16 active links, or 32 MiB counting all 32 transport slots conservatively. Credit does not measure native heap usage. The [frame layer](../../../packages/device-link/src/driver/frame.rs) retains cumulative 4 KiB control limits per direction including prefixes and 10 s frame deadlines. Separate [payload budgets](../../../packages/device-link/src/driver/budget.rs) remain 8 MiB per frame, 16 MiB per peer and 64 MiB overall.

The [traffic tests](../../../packages/device-link/src/driver/tests/traffic.rs) check that byte 4,097 stalls without reads, verify an 8 MiB payload with 10 ms Tokio park delays, and require a receipt within one second with eight unread streams and a pending bulk write. The bulk reader starts after the receipt. The scheduling test requires at least one delay and does not reproduce the original controlled return-path delay. The earlier 32 KiB trial is the evidence for that condition.

## Medium. Route attribution

[Activation](../../../packages/device-link/src/driver/session.rs) reports a selected IP path only with stream frames in both directions and a passing route policy check. The [node](../../../packages/device-link/src/pairing/node/service.rs) promotes only that observation for a current outbound completion. Missing evidence leaves the [successful slot](../../../packages/device-link/src/pairing/routes.rs) unchanged. [Outbound accounting](../../../packages/device-link/src/driver/screen.rs) charges the requested IP. The warm-path test checks a silent hint and redials the observed address after endpoint replacement. It passes that address directly, so candidate ranking and expiry through the node were checked only by inspection.

## Medium. First scheduled replacement

The ledger waits at 128 mappings or uncertain entries until active and unadmitted counts are both zero. At 256 it blocks new unknown-cost reservations independently of the timer. The [supervisor](../../../packages/device-link/src/driver/supervisor.rs) can still defer replacement during a live link's ten-minute cooldown. Traffic tests cover first replacement on idle or saturation, plus a second pinned dial during cooldown. Threshold fills use synthetic ledger entries. They do not measure memory or native queue pressure.

## Low. Cancelled activation

The supervisor checks opening interest after identity loading and again after bind before publication. Cancellation during bind retires the endpoint. The [lifecycle test](../../../packages/device-link/src/driver/tests/lifecycle.rs) expects offline state, a second identity read and generation one on the next activation. Generation now advances after the second check, so this assertion alone cannot detect a transient native bind. The pre-bind check is established by inspection.
