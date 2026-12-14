# WP3 independent review

Reviewed 2026-12-13 by a fresh Codex agent configured as GPT-6.3 Astra. The review covers the working tree based on `b7b7f20cb6b9`, including the uncommitted device-link crate. Code references below are relative to [packages/device-link](../../../packages/device-link/).

## Verdict

WP3 remains open. The camera compiles against the public API and the offline boundary checks pass. The facade can report cancellation while a grant is active. Network changes can leave stale work eligible to affect reconnection. The [WP3 evidence](device-links-evidence.md#wp3-public-facade-and-discovery-2026-12-13) also leaves the upstream discovery bound and interface handling unresolved. Keep Gate B open. This package review does not cover the separate protocol and vector review.

## Findings by severity

### High, open. WP3-1. Cancellation can hide a durable grant

The [facade contract](device-links.md#the-reusable-crate) requires a durable outcome. `approve` returns `Result<()>` after changing the local phase, before any save. `cancel` also returns unit and can set `Cancelled` during `Saving` (`src/pairing/node/mod.rs:229-239`, `src/pairing/node/service.rs:305-316`, `src/pairing/attempt.rs:150-162,176-190`).

There is a concrete interval on the joiner. The writer commits and publishes the active grant, then the ceremony sends the receipt and waits for the final notification (`src/pairing/trust.rs:248-253,276-282`, `src/pairing/ceremony.rs:249-263`). A local cancellation or network change in that interval publishes `Cancelled` with no pairing ID. The later `Done` is ignored because the stop token is already set (`src/pairing/attempt.rs:204-217`, `src/pairing/ceremony.rs:89-94`). The node also skips the initial routes when the saved ID is absent (`src/pairing/node/service.rs:388-395`). An aggregate active count cannot identify that grant for removal. This case follows local approval.

Give the writer's result precedence once activation is in flight. Return an attempt-specific outcome that distinguishes pending, saved with ID, failed and uncertain. Test cancellation, dropped waiters and a network change while the final notification is paused. Compare the public result with the stored row, live directory and ability to remove by ID.

### High, open. WP3-2. Optional discovery still exceeds the scope of the proven bounds

The [dependency finding](device-links-evidence.md#wp3-dependency-review-i9) places the upstream peer cache before subscription. The active-ID filter, 16-address limit and bounded event queue operate after that allocation (`src/driver/discovery.rs:52-70,94-104,119-123`). Restarting after 600 seconds limits lifetime only (`src/driver/discovery.rs:155-159`). The recorded owner decision permits continuing with stock discovery. The evidence explicitly keeps I9 open.

Keep discovery opt-in and record an explicit disposition of the remaining I9 exposure before claiming the invariant. A fix needs a bound before caching. Measure retention and shutdown under load separately. I inspected the adapter and the existing dependency evidence, without independently auditing upstream source or measuring memory.

### Medium, open. WP3-3. Network invalidation ends too early

`network_changed` clears candidates, cancels pending requests and restarts the browser (`src/pairing/node/service.rs:336-343`, `src/pairing/node/reconnect.rs:73-82`). Two paths can cross that boundary.

- A completed pairing can be waiting in the job set when the change runs. Its routes carry no generation. A finished attempt keeps its saved ID, so processing that completion later builds a fresh target for old addresses (`src/pairing/node/service.rs:39-42,254,274-280,388-395`, `src/pairing/attempt.rs:159-162,204-213`). The public hint API likewise takes only peer and pairing IDs plus addresses (`src/pairing/node/mod.rs:249-256`).
- After the driver returns a link candidate, admission runs independently of the request token. It can install a winner and cancel a newer, nonpreferred connection before the service discards the stale result (`src/pairing/node/service.rs:363-383,400-405`, `src/pairing/link.rs:103-117`, `src/driver/gate.rs:70-81`). The stale completion check protects local delivery but comes after selection.

Carry the original generation through route collection and admission. Serialize the final generation check with winner installation. Pause each path across a change and verify that old hints stay absent and the new winner survives. The OS callback is still pending per [the evidence](device-links-evidence.md#wp3-public-facade-and-discovery-2026-12-13). I found no production caller of `network_changed`.

### Medium, open. WP3-4. Detached validators can outlive the node

Enrollment and preface callbacks run via `spawn_blocking` inside cancellable futures (`src/pairing/mod.rs:47-56`, `src/pairing/ceremony.rs:70-81`, `src/pairing/link.rs:98-102,142-151`). Losing the surrounding wait drops the join handle. An already running blocking callback continues. The service joins its outer jobs, driver and writer without tracking that callback (`src/pairing/node/service.rs:481-494`). With a slow application validator, the 32-job limit does not bound outstanding validator work across cancellations. This finding concerns application callbacks. I found no evidence here that a native socket survives shutdown.

Hold bounded capacity until each callback exits and track completion through shutdown. Use a barrier in an in-memory validator to verify cancellation, capacity and shutdown ordering.

### Medium, open. WP3-5. The last eligible route can expire before its first try

With 16 unverified routes received together and no further sightings, the 16th dial waits at least 603 seconds after the first. Fifteen delays total `1 + 2 + 4 + 8 + 16 + 32 + 9 × 60` seconds before jitter or dial duration (`src/pairing/node/reconnect.rs:46-50,123-137,147-158`). The hints expire at 600 seconds (`src/pairing/routes.rs:14-15,121-125,143-159`). A usable address at the end of the list can go untried.

Schedule bounded passes over distinct candidates with backoff between passes. Test a full list with only the last route usable, using paused time. Keep the one-pending-dial limit and bound repeated sightings.

### Medium, open. WP3-6. Multicast updates lose interface identity

`Sighting` carries a peer and addresses only. Each discovery update removes all earlier multicast hints for that pairing, including when expiry produces an empty list (`src/driver/discovery.rs:29-32,52-70`, `src/pairing/routes.rs:81-90,109-125`). The [design](device-links.md#finding-a-paired-device) calls for coalescing by interface and instance. The evidence acknowledges that the subscriber omits the interface index.

Verify whether upstream provides a complete aggregate across interfaces and how withdrawal works. Test two interfaces and withdrawal of just one. If the contract cannot be met through the stock adapter, bring the specific limitation to the owner before changing the design.

## What I ran

Darwin arm64, Rust and Cargo 1.97.1. All commands passed offline.

- `cargo test --offline --locked -p device-link --all-features --lib driver::discovery::tests::` passed two tests for publication filtering, expiry event filtering and namespace labels.
- `cargo test --offline --locked -p device-link --all-features --test dependencies` passed the feature and package boundary check.
- `cargo test --offline --locked -p device-link --all-features --doc` passed all seven compile-fail examples.
- `cargo check --locked --offline -p device-link --example camera` type-checked the example with default features.

## What I verified by inspection

- The public exports and private fields in `src/lib.rs:35-55`, `src/pairing/link.rs:28-41,180-208` and `src/pairing/streams.rs:69-116,135-216` keep native handles behind typed channels. The negative tests exercise specific paths. I found no exposed Iroh handle.
- The camera uses in-memory storage, disposable identities and discovery off. It checks both displays, exchanges a fixture twice across a reconnect and removes on both sides (`examples/camera.rs:16-73,110-160`).
- Discovery defaults off. Enabling it requires both the Cargo feature and local policy. The node checks active pins before browsing, and dial-only roles suppress publication (`Cargo.toml:8-11`, `src/pairing/node/mod.rs:43-51`, `src/pairing/node/discovery.rs:50-93`, `src/driver/discovery.rs:40-50,101-110`). Reset awaits runtime teardown (`src/driver/discovery.rs:128-135,165-168`).

## What remains unverified

- The findings above come from code inspection and timing arithmetic. I did not reproduce the races or run networked fixtures. The prior camera run, loopback tests and single-Mac multicast result remain evidence from the implementer.
- The blocked test short-circuits before browser creation (`src/pairing/node/discovery.rs:83-89`, `src/pairing/node/tests.rs:157-161`). A running browser with multicast blocked remains untested. The live test uses one development namespace. Cross-channel isolation on the same network remains unmeasured.
- The route tests cover stale targets and TTL in the table (`src/pairing/tests/attempts.rs:166-196,300-339`). They do not exercise a false known-ID sighting through dial and refusal, or delayed completion across network change. Add those cases and assert unchanged trust and zero delivered links for a false destination.
- I did not run broad builds, Windows, mobile, installed applications, packet captures or real storage. The previous Windows launch failure remains unresolved in the WP3 evidence.
