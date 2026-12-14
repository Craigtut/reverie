# WP0 dependency probe review

Independent review by GPT-6.3 Astra (`gpt-6.3-astra`), 2026-12-13.

## Verdict

Retain [Gate A](device-links-implementation.md#wp0-dependency-probe) for the disposable prototype. The [WP0 record](device-links-evidence.md#wp0-dependency-probe-2026-12-13) addresses all nine questions and proposes ports and budgets. I reproduced the decisive result on macOS. After the final endpoint handle dropped, an independent UDP bind succeeded, Iroh rebound the same identity and port, and a pinned peer exchanged bytes again, including from a different source port.

The gate explicitly permits server early data and the stock listener limits. Both require defenses above the transport. I found no blocker to the probe's feasibility conclusion. The verdict relies on the original Windows build, Mac retention run and interface observations. It closes no product invariant and grants no approval for real identities, trust storage or cutover.

I used the [design of record](device-links.md), [implementation plan](device-links-implementation.md) and [remote operations](connections.md) in that order. The scope is the [standalone probe](../../../spikes/device-link-probe/) and WP0 evidence only. Source paths below refer to its `src/` directory unless a dependency is named. Dependency references use the locally cached crates matching the probe lockfile.

## Findings by severity

### Medium 1. T8 overstates control of resumption

[T8](device-links.md#threats-and-defenses) says no resumption until review. [Endpoint configuration](device-links.md#endpoint-configuration) makes disabling server tickets conditional. In [Q1](../../../spikes/device-link-probe/src/tls.rs#L13-L70), a listener configured with zero cached tickets still completed the early reconnect. Iroh `src/tls.rs` lines 54-89 and 110-127 apply the setting to the client store and enable server early data. Noq-proto `src/crypto/rustls.rs` lines 265-280 expose no general resumption verdict. The zero-cache client control checks that it cannot enter early mode. It cannot classify arbitrary incoming handshakes.

Keep the Gate A exception. Reconcile T8 with the measured server behavior before relying on it in a trust review. Require fresh challenges and per-direction admission on every connection, including connections with false stream flags. The test establishes when the dialer queued bytes and what the listener read. It does not timestamp their transmission.

### Medium 2. A 512-byte poll has no demonstrated lock-time bound

The [writer](../../../spikes/device-link-probe/src/frames.rs#L38-L63) holds the grant mutex during a native poll or finish. Noq `src/send_stream.rs` lines 139-164, 189-200 and 352-358 take another lock through `src/connection.rs` lines 1465-1468. That lock uses `std::sync::Mutex::lock` in `src/mutex.rs` lines 122-140. The [blocked case](../../../spikes/device-link-probe/src/frames.rs#L120-L149) verifies release after Pending on a single-thread runtime. A contended native call could still delay revocation while holding the grant mutex.

Credit the recheck and reset results. Keep lock contention and revocation latency open under the [nonblocking reservation rule](device-links.md#removing-a-device). Measure the actual native calls under concurrent connection activity. A bound on bytes alone gives no elapsed-time guarantee. I observed no deadlock or post-revocation write.

### Medium 3. Failed outbound resolution can also consume a mapping

The [Q5 sampler](../../../spikes/device-link-probe/src/retention.rs#L120-L182) counts listener insertions after inbound handshakes. On the dialing side, Iroh `src/endpoint.rs` lines 1205-1227 resolve before starting Noq. In `src/socket/remote_map.rs` lines 311-339 and 370-378, resolution starts an actor and obtains its mapping before the result is known. A fresh invitation target can therefore consume a slot even if TLS never starts.

Apply the [lifetime accounting proposal](device-links-evidence.md#proposed-starting-limits-for-wp1) before outbound resolution too. Include cancelled and failed new targets in boundary tests, with a repeated target as the control. This is a source finding. Q5 provides no outbound memory measurement.

### Low 1. Some controls would miss regressions

- [Q2](../../../spikes/device-link-probe/src/tls.rs#L81-L124) checks alert 40 at both ends in each direction. A successful X25519-only pair would independently establish that the classical fixture works. Check its group separately from the hybrid-only validator.
- [Q3](../../../spikes/device-link-probe/src/listener.rs#L79-L106) can pass Ignore on timeout and zero replies even if the filter never runs. Count the Ignore calls and require at least one. Keep exact datagram totals observational.
- [Q6 and Q9](../../../spikes/device-link-probe/src/sockets.rs#L37-L69) print the held-clone bind result, [family-port equality](../../../spikes/device-link-probe/src/sockets.rs#L84-L110) and [interface counts](../../../spikes/device-link-probe/src/sockets.rs#L127-L175). Preserve these observations separately from the assertions. A passing test alone cannot reconstruct them. Record sanitized summaries on rerun, including whether the OS census actually contained each expected Tailscale family.

## Question-by-question evidence

| Question | Independent check and scope |
| --- | --- |
| 1. Early data | Reproduced client cache 8 and 0 against listener setting 0. Two queued streams were accepted with both flags false in the first case. Noq `src/connection.rs` lines 1166-1178 sample handshake state at stream acceptance. |
| 2. Group | Reproduced hybrid negotiation, matching exporters and both classical refusals. The [checker](../../../spikes/device-link-probe/src/driver.rs#L103-L140) uses public handshake data, checks ALPN and disabled datagrams, and rejects absent or wrong-type data. The initial connected pair checks both IDs. |
| 3. Manual screen | Reproduced [all four verdicts](../../../spikes/device-link-probe/src/listener.rs#L15-L77). Dialer/listener datagrams were 8/8 for Accept, 16/11 for Retry with one Retry packet, 2/1 for Reject with CONNECTION_REFUSED and 4/0 for Ignore over 1.5 s. Counts differ from the original run as expected. |
| 4. Listener caps | Reproduced [two simultaneous pending handles](../../../spikes/device-link-probe/src/listener.rs#L124-L171) after per-accept limits of one, with and without an ALPN reset. Noq-proto `src/config/mod.rs` lines 254-256 and `src/endpoint.rs` lines 219-235 and 455-463 establish the 65,536 attempt and 10/100 MiB buffer defaults. The byte ceilings exclude initial datagrams and were never load-tested here. |
| 5. Retention | Source review only. The [original samples](device-links-evidence.md#5-what-survives-a-denial) show 256 insertions, zero responding actors at 65 s, reuse without reinsertion, then insertion 257 after replacement. The metadata counter depends on Iroh `src/socket/mapped_addrs.rs` lines 341-355. It uses public tracing APIs and a version-specific event. RSS rose 2,304 KiB from 128 to 256 keys. This supports provisional thresholds, with no live heap or concurrent-load bound. A closed endpoint always returns None. |
| 6. Replacement | Reproduced busy socket with clone held and successful exclusive bind 6.24 ms after drop, including polling. The test asserts identity, address, successful exchange and changed peer port. This is a pinned in-memory peer, with no durable pairing or proof that every native task stopped. |
| 7. Reset | Reproduced 4,096 bytes across 10 native polls, no extra native poll on recheck, explicit reset after a 4,094-byte body prefix and zero effects. [The second case](../../../spikes/device-link-probe/src/frames.rs#L159-L189) distinguishes clean truncation, revoked finish and one valid effect. It uses one frame per stream and manually repolls the blocked future. |
| 8. Features | Reproduced the Mac [transport subset](device-links-evidence.md#8-unified-features-with-mdns) and inverse tree. Iroh had only `tls-ring,tls-ring-ml-kem`. The mDNS dependency added no Iroh features. Portmapper was absent. Relay and DNS libraries still compile. This says nothing about discovery behavior or shipping traffic. |
| 9. Bind and interfaces | Source review only. [The fixture](../../../spikes/device-link-probe/src/sockets.rs#L71-L125) checks one wildcard socket per family on 54681 and 54682, retries both on address-in-use with the same key, and matches each advertised port to its family. Fallback ports can differ by address family. Actual route availability depends on the network. |

## Reproduction and limits

On macOS, arm64, Rust and Cargo 1.97.1, the following passed from `spikes/device-link-probe/`. Nine focused tests passed across the two invocations.

```sh
cargo fmt --check
cargo clippy --offline --locked --all-targets -- -D warnings
cargo tree --offline --locked --prefix none --format '{p} [{f}]'
cargo tree --offline --locked -e features -i iroh --charset ascii
CARGO_NET_OFFLINE=true cargo test --locked --offline -- q1_ q2_ q6_ q7_ q8_ --test-threads=1 --nocapture
CARGO_NET_OFFLINE=true cargo test --locked --offline -- q3_ q4_ --test-threads=1 --nocapture
```

The [manifest](../../../spikes/device-link-probe/Cargo.toml) isolates the workspace and pins Iroh and Noq 1.7.0. The [lockfile](../../../spikes/device-link-probe/Cargo.lock) resolves registry dependencies only. I found no product dependency on the probe. The [factory](../../../spikes/device-link-probe/src/driver.rs#L19-L55) owns endpoint binds and uses public APIs. No fork or patch was required.

An offline Windows-target tree check stopped because `ipconfig 0.3.5` was absent from the local cache. I did not run Windows, the retention experiment, wildcard binds, Tailscale, multicast, packet capture, application builds or broad suites. Runtime checks used disposable loopback peers only.
