# WP1 review of the private device link driver

Hold WP1 sign-off. A supported frame timed out with an active reader on a delayed loopback path. A dial also succeeded using a different path from the hint the caller would record as successful. Both need regression tests before relying on this transport. The grant gate and the tested shutdown paths held.

The coordinating agent identified the reviewer as GPT-6.3 Astra (`gpt-6.3-astra`), selected by the agent launcher. This review covers the local working tree on 2026-12-13, based on `b7b7f20`. The package was uncommitted. I used the [design of record](device-links.md), [WP1 criteria](device-links-implementation.md#L121-L134) and [remote operations](connections.md#L39-L47). The findings concern the driver and the immediate callers that consume its results. This review does not close Gate B.

## Findings by severity

### High. A large frame can time out while the reader keeps up

The [factory](../../../packages/device-link/src/driver/factory.rs#L125-L137) sets both receive windows to 4 KiB. [Activation](../../../packages/device-link/src/driver/session.rs#L297-L308) raises only the connection window to 256 KiB. In the locked `noq-proto` 1.7.0 source, `src/connection/streams/state.rs:856-870` changes the connection limit. Per-stream credit still depends on bytes read plus the original window in `src/connection/streams/recv.rs:119-131`. A large frame keeps waiting for credit while the [write](../../../packages/device-link/src/driver/frame.rs#L204-L218) and [partial read](../../../packages/device-link/src/driver/frame.rs#L253-L277) timers run. Both expire after [10 seconds](../../../packages/device-link/src/driver/frame.rs#L20-L22).

The [projection codec](../../../packages/reverie-peer/src/link/codec.rs#L113-L120) permits [8 MiB](../../../packages/reverie-peer/src/link/codec.rs#L16). The [owner](../../../packages/reverie-core/src/peer/link/owner.rs#L86-L97) writes a projection as one frame. A write error ends [dispatch](../../../packages/reverie-core/src/peer/link/owner.rs#L181-L202). A reconnect that needs the same snapshot can encounter the same failure.

I measured one 8 MiB synthetic frame per condition with a concurrent reader. The disposable test used two loopback endpoints, the WP1 admission fixture and a local UDP forwarder. The delay applied only to the return direction.

| Stream window | Added delay | Elapsed | Result |
| --- | --- | --- | --- |
| 4 KiB | 0 ms | 1.360 s | All 8,388,608 bytes delivered |
| 4 KiB | 10 ms | 10.090 s | Writer returned `PossiblySent(Timeout)`, reader returned `Timeout` |
| 32 KiB | 0 ms | 0.660 s | All bytes delivered |
| 32 KiB | 10 ms | 4.023 s | All bytes delivered |

The default path selector bypassed the delay in an initial trial. The forwarder saw just 15,847 outbound bytes during a successful 8 MiB transfer. For all four rows I enabled Iroh's `unstable-custom-transports` feature in a temporary copy solely to prefer the forwarder with a test path selector. Only the last two rows changed stream credit. No dependency was patched. This measures a controlled path, with no claim about LAN or Tailscale timing.

Fix before sign-off. Separate application stream credit from the pre-admission connection cap. Keep the 4 KiB negotiation budget and bounded frame deadline. Choose credit with tests for large frames under delay, multiple slow streams and a prompt control receipt. The 32 KiB trial demonstrates the cause and needs those checks before adoption.

### Medium. The requested address can be promoted without evidence that it worked

The [driver](../../../packages/device-link/src/driver/screen.rs#L160-L198) submits a hint and charges its IP. Its [dial result](../../../packages/device-link/src/driver/screen.rs#L35-L46) correlates the request and authenticates the peer but supplies no observed path. [The caller](../../../packages/device-link/src/pairing/node/service.rs#L400-L415) promotes `dial.route` into the [successful slot](../../../packages/device-link/src/pairing/routes.rs#L129-L159), which takes precedence and escapes hint expiry. This breaks the [separation of hints and working routes](device-links.md#L187-L196). The peer key check still holds.

With ordinary driver settings I completed one loopback connection, dropped it, waited 700 ms and dialed the same key with only a silent local UDP socket as the hint. A second authenticated control exchange completed within four seconds. The [earlier timeout test](device-links-evidence.md#L201-L204) also encountered a cached path. Iroh 1.7.0 merges supplied paths in `src/socket/remote_map/remote_state.rs:870-879` and can use a selected path or multiple known paths at lines 805-845.

Fix across the WP1 and WP3 boundary. Return a policy-checked observed route from the private driver if one is available. Leave ambiguous hints subject to expiry. Test the silent hint with a warm path, then replace the endpoint and check that the working route still wins. Describe outbound IP charges as applying to requested destinations.

### Medium. The first scheduled replacement immediately drops live links

The [ledger](../../../packages/device-link/src/driver/budget.rs#L146-L149) schedules replacement at 128 mappings or uncertain entries. The [supervisor tick](../../../packages/device-link/src/driver/supervisor.rs#L325-L334) calls [replacement](../../../packages/device-link/src/driver/supervisor.rs#L279-L290) immediately. A live link delays replacement only when a previous replacement started a cooldown. The [design](device-links.md#L331-L338) prefers an idle interval and the [hard cap](../../../packages/device-link/src/driver/budget.rs#L183-L196) is 256.

With one live loopback link, 128 synthetic denials and no prior replacement, the generation changed and the original reservation returned `Retired`. The [existing test](../../../packages/device-link/src/driver/tests/traffic.rs#L9-L61) creates the live link after the first replacement. Its live-link check exercises the cooldown only.

Defer scheduled replacement while links are active and headroom remains. Test the transition to idle, forced replacement at the hard limit, and continued reserved dialing during cooldown. Keep the hard limit independent of the timer.

### Low. Dropping activation during identity loading still permits a transient bind

The [owner](../../../packages/device-link/src/driver/supervisor.rs#L365-L375) checks the waiter before configuration and detects abandonment again after completion. [Binding](../../../packages/device-link/src/driver/supervisor.rs#L219-L241) checks the driver stop token after loading the identity, but does not check the waiter there.

I repeated the [delayed source case](../../../packages/device-link/src/driver/tests/lifecycle.rs#L67-L106) and observed generation 2 on the first completed activation. Generation advances only after native bind succeeds. The cancelled activation had bound and retired generation 1. No listener remained after the serialized check. I did not test traffic during cancellation.

Recheck initial activation interest after the blocking load and before publishing routes. Retain cleanup for cancellation during native bind. Extend the test to expect generation 1 when cancellation precedes bind.

## Checks and limits

On Apple Silicon, Darwin 27.0.0, Cargo and Rust 1.97.1, I ran the following with disposable identities.

```sh
cargo test --offline --locked -p device-link --lib driver:: -- --test-threads=2
cargo test --offline --locked -p device-link --test dependencies --test reservation_model
cargo test --offline --locked -p device-link --doc
```

All 23 enabled driver tests, both integration tests and seven compile-fail examples passed. The wildcard test stayed ignored. Review probes ran separately in a temporary copy with dependency versions and checksums matched to the root lockfile.

By inspection, the [grant gate](../../../packages/device-link/src/driver/gate.rs#L55-L91) installs a distinct winner even for a repeated connection ID. A [reservation](../../../packages/device-link/src/driver/gate.rs#L117-L129) holds the endpoint epoch and checks the exact winner under the [same mutex used for retirement](../../../packages/device-link/src/driver/gate/slot.rs#L28-L42). [Shutdown](../../../packages/device-link/src/driver/supervisor.rs#L181-L196) retires that epoch and joins the connection tasks before [probing socket release](../../../packages/device-link/src/driver/factory.rs#L160-L182). Only the [link negotiation type](../../../packages/device-link/src/driver/session.rs#L148-L184) supports promotion. The driver relies on pairing for mutual acceptance.

| Contract | Assessment |
| --- | --- |
| I6, I11 | [Loom](../../../packages/device-link/tests/reservation_model.rs#L9-L39) exercises the shared mutex slot. The [stress test](../../../packages/device-link/src/driver/gate.rs#L165-L198) races eight threads with retirement. [Each write poll](../../../packages/device-link/src/driver/frame.rs#L147-L167) and [finish](../../../packages/device-link/src/driver/frame.rs#L187-L195) reserve again. Blocked writes and late sends produced distinct outcomes. Loom covers the slot only. |
| I7, I8, I12, I13 | [Seed validation](../../../packages/device-link/src/driver/factory.rs#L28-L40), [private construction](../../../packages/device-link/src/driver/factory.rs#L111-L157), [screening](../../../packages/device-link/src/driver/screen.rs#L99-L143) and [TLS checks](../../../packages/device-link/src/driver/screen.rs#L285-L324) match the reviewed boundaries. Test-only early data stays behind [test configuration](../../../packages/device-link/src/driver/mod.rs#L62-L63). Missing handshake metadata and invalid source policy have unit checks. The [refusal suite](../../../packages/device-link/src/driver/tests/refusal.rs#L80-L184) does not demonstrate every refusal through live I/O. |
| I9, I14 | The [burst](../../../packages/device-link/src/driver/tests/traffic.rs#L176-L228) used 25 keys from one source. A known outbound link opened. Larger threshold checks use synthetic ledger entries. [Replacement](../../../packages/device-link/src/driver/tests/mod.rs#L170-L196) invalidated old handles and reconnected. [Shutdown](../../../packages/device-link/src/driver/tests/traffic.rs#L159-L174) released the socket with blocked I/O. These checks do not measure peak memory or prove every native queue bound. |

I inspected normal dependency graphs with `cargo tree --offline --locked -e normal --prefix none --format '{p} [{f}]'` for the crate with defaults and discovery, the root workspace, and desktop with and without `device-link`. Desktop defaults exclude the driver. Enabled graphs showed Iroh 1.7.0 with `tls-ring,tls-ring-ml-kem` and Noq 1.7.0 with `ring,ring-ml-kem,runtime-tokio,rustls`. No portmapper appeared. DNS and relay libraries remained present. The crate graph excluded Reverie, Tauri and SQLite.

I ran no broad suites, ignored cases, app builds, external network checks or platform runners. No real credentials or device records were accessed. Packet destinations, diagnostic filtering, production storage, the [native listener limits](device-links-evidence.md#L59-L63) and mutual admission remain outside these measurements.
