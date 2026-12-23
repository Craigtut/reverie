# Device link evidence

See [WP6 desktop cutover](#wp6-desktop-cutover) and the [development cutover decision](#wp5-completion-and-gate-c).

[Design of record](device-links.md) · [Implementation plan](device-links-implementation.md) · [WP0 probe](../../../spikes/device-link-probe/) · [Independent reviews](#independent-reviews-2026-12-13) · [First corrections](#review-corrections-and-disposable-wp5-work) · [Runtime parity](#runtime-parity-and-desktop-sessions) · [Pairing recovery and device status](#pairing-recovery-and-device-status) · [Pushed desktop terminal](#pushed-desktop-terminal-and-wake) · [Process recovery and network changes](#process-recovery-and-network-changes) · [I9 decision](#owner-decision-on-the-mdns-cache) · [Gate B follow-up](#gate-b-follow-up) · [Discovery decision](#discovery-decision-and-admission-evidence) · [I2 and Gate B](#i2-assessment-and-gate-b-determination) · [Installed WP5 trial](#wp5-installed-desktop-trial) · [Input latency](#installed-input-to-echo-under-load)

## WP0. Dependency probe, 2026-12-13

[Gate A](device-links-implementation.md#wp0-dependency-probe) passed for the disposable prototype. All nine experiments ran on macOS and the native Windows build check passed. Stock Iroh supports replacement and reconnect. The plan explicitly allows the two limits found here, server early data and listener queue settings. No design decision or invariant changed.

### What ran

The [standalone workspace](../../../spikes/device-link-probe/Cargo.toml) pins Iroh and Noq to 1.7.0. Its [lockfile](../../../spikes/device-link-probe/Cargo.lock) also resolves noq-proto and noq-udp 1.7.0, rustls 0.23.49, ml-kem 0.3.8, Tokio 1.54.2 and iroh-mdns-address-lookup 0.6.1. All came from crates.io. No forks, patches or product dependencies. The [private driver](../../../spikes/device-link-probe/src/driver.rs) owns the only bind. All keys were disposable and stayed in memory. The probe never opened the product vault or device list.

| Host | Checks | Result |
| --- | --- | --- |
| macOS, Apple Silicon, Rust and Cargo 1.97.1 | Format, Clippy with warnings denied, all tests including the Tailscale check, separate retention executable | Passed, 11 tests and the 256-key experiment |
| Windows x64, Rust and Cargo 1.97.1 | Native `cargo check --locked --all-targets`, feature tree, linked and ran the tests with `--skip q9` in a temporary directory | Passed, 9 tests. No Windows interface or RSS measurement |
| macOS, current working tree | Repository `npm run check`, including the default root tests and Zig-wrapped desktop tests and check | Passed with existing lint, bundle size and linker warnings. The suite ignored three desktop cases for installed Codex, cached speech and a child fixture. No product `device-link` feature exists at WP0 |

Failed development checks on macOS. The first TLS test build failed because the exporter error does not implement `std::error::Error`. The probe now maps it explicitly. The first classical-only check failed because `Incoming::accept()` returned TLS alert 40 immediately, before the test could examine both outcomes. Awaiting `Incoming` directly covers immediate and asynchronous failures. Both checks passed on rerun.

To repeat from `spikes/device-link-probe/` on a Mac with Tailscale up, its CLI on PATH and both proposed UDP ports free, run

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked -- --include-ignored --test-threads=1 --nocapture
cargo run --locked -- retention
cargo tree --locked --prefix none --format '{p} [{f}]'
cargo tree --locked -e features -i iroh --charset ascii
```

Q9 briefly binds wildcard sockets without accepting connections. All peer traffic in the other experiments uses IPv4 loopback. Only the test dialer in Q1 opts into early data. The probe uses a single synthetic ALPN. No application protocol or mDNS service runs.

### 1. Server early data, tickets and resumption

No public server switch for either setting, and no general full-versus-resumed verdict on the completed connection.

- **Measured.** With `max_tls_tickets(0)` on the listener and 8 on the dialer, [the dialer](../../../spikes/device-link-probe/src/tls.rs) reconnected and wrote two streams before the listener polled accept. The client saw `ZeroRttStatus::Accepted`. The listener waited for TLS and read both bytes on their respective streams with `is_0rtt() == false`. With both caches set to zero the dialer could not enter early mode and completed a normal dial.
- **Source.** [Iroh's TLS configuration](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/tls.rs#L52-L128) applies the limit to the client store and sets server early data to `u32::MAX`. [Noq sets the stream flag at accept](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq/src/connection.rs#L1166-L1179). [HandshakeData](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/crypto/rustls.rs#L267-L280) exposes ALPN, server name and group.
- **Consequence for I2.** Set the client cache to zero. Never opt into early mode in product code. Require fresh challenges and per-direction stream admission even after a completed handshake. A false flag proves nothing about when the bytes were sent.

### 2. Negotiated group

**Measured.** Restricting the explicit provider to X25519MLKEM768 left one group. Both peers reported that group on the original dial and the early-data reconnect through `Connection::handshake_data()` downcast to `noq::crypto::rustls::HandshakeData`. The positive control also checked both pinned IDs, ALPN, matching 32-byte exporters and disabled datagrams. An X25519-only peer failed as both client and server with TLS handshake failure (alert 40) on each end. Timeouts cannot pass this test. Missing and wrong-type handshake data fail the same group checker.

### 3. Manual pre-handshake screen

**Measured.** Call the filter on each `Endpoint::accept()` result before starting TLS. The [manual loop](../../../spikes/device-link-probe/src/listener.rs) uses a loopback UDP forwarder that counts datagrams without saving payloads. Counts below are one Mac run through the end of each exchange. They vary with packet timing.

| Verdict | Action | Observed on the wire or at the peer |
| --- | --- | --- |
| Accept | `incoming.accept()?.await` | TLS completed and the group checked on both ends. 10 datagrams in each direction |
| Retry | `incoming.retry()`, recheck the next attempt and accept only when `remote_addr_validated()` | Exactly one [QUIC v1 Retry](https://www.rfc-editor.org/rfc/rfc9000.html#section-17.2.5), then validated TLS. 10 dialer and 9 listener datagrams |
| Reject | `incoming.refuse()` | One listener datagram. Dialer decoded transport close `CONNECTION_REFUSED` |
| Ignore | `incoming.ignore()` on every attempt | Four dialer datagrams, zero listener datagrams in 1.5 s. The test deadline expired |

[The router](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/protocol.rs#L568-L598) normally invokes this predicate. A manual loop owns the call and must handle a retry error by taking back and refusing the attempt. [Version negotiation](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/endpoint.rs#L160-L205) precedes this layer. Ignore gives no blanket guarantee of network silence.

### 4. Pending attempts and buffers

No public Iroh setter reaches the listening queue. **Measured.** The [per-accept builder](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint/quic.rs#L653-L707) accepted limits of one attempt and one byte for each buffer cap. The handshake via `accept_with` succeeded. The same listener subsequently delivered two pending attempts from different sockets while both handles were held. This also worked after `set_alpns`.

**Source.** [Bind](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint.rs#L243-L258) and [ALPN updates](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint.rs#L1043-L1052) build a [fresh server configuration](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket.rs#L252-L263). Noq checks [queue length](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/endpoint.rs#L448-L466) and [buffer bytes](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/endpoint.rs#L216-L236) before application acceptance. Its [defaults](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/config/mod.rs#L245-L258) are 65,536 pending, 10 MiB buffered per attempt and 100 MiB total. These are dependency ceilings. We did not exhaust them. T3 remains open below the driver even when its own budgets hold.

### 5. What survives a denial

**Measured on the Mac.** [The retention executable](../../../spikes/device-link-probe/src/retention.rs) ran the dialers in a child process. The listener completed TLS, checked the group, then sent an application close. Every client checked the denial code. The listener sampled its own resident set with `ps`. Times in the first four rows after bind start at the beginning of the client run. Idle times start after the last new key.

| Sample | Peers answering `remote_info` | Cumulative mapping insert events | Listener RSS, KiB |
| --- | ---: | ---: | ---: |
| Bound | 0 | 0 | 16,384 |
| 1 key, 0.02 s | 1 | 1 | 19,264 |
| 64 keys, 1.83 s | 64 | 64 | 21,632 |
| 128 keys, 3.70 s | 128 | 128 | 22,832 |
| 256 keys, 6.87 s | 256 | 256 | 25,136 |
| Idle 5 s | 256 | 256 | 25,152 |
| Idle 55 s | 192 | 256 | 25,152 |
| Idle 65 s | 0 | 256 | 25,152 |
| First key again, after 68 s | 1 | 256 | 25,152 |
| After close, handle retained | 0 | 256 | 25,168 |
| One second after final drop | unavailable | 256 | 25,232 |

A public tracing subscriber counted only event metadata from the mapped address module. It never inspected field values. A repeat of the first key brought an actor back without another insertion. After replacement, the same peer connected and received a two-byte marker. The counter advanced to 257.

**Source and interpretation.** [Actor creation](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/remote_map.rs#L370-L383) ensures a mapping. [One trace event follows both forward and reverse inserts](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/mapped_addrs.rs#L335-L373). On this direct-only listener that supports one entry in each index per fresh key. The trace is a version-specific measurement aid. There is no public live table length. Do not base enforcement on tracing.

[Remote info](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket.rs#L1342-L1355) asks an existing actor. The [idle timer](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/remote_map/remote_state.rs#L248-L348) is 60 s per actor. Earlier keys were already several seconds old at the start of the idle measurements. A closed endpoint always returns `None`, so the closed row cannot establish actor teardown. RSS rose 2,304 KiB between keys 128 and 256 (18 KiB per additional key in that interval). It did not fall on expiry or drop. This includes allocator retention and probe overhead. It cannot establish live heap size, a leak rate or a worst case under concurrent load.

### 6. Replacement with a pinned peer

**Measured on both hosts.** [The socket test](../../../spikes/device-link-probe/src/sockets.rs) verified the port was busy, exchanged bytes, awaited close, then kept a clone. The socket was still busy. After dropping that clone, an independent UDP bind succeeded in 7.8 ms on the Mac and 0.23 ms on Windows in the final run, including polling delay. The test released that socket and rebound Iroh with the same key and port. The original client reconnected and exchanged bytes. The same client identity also connected from a new source port. Q5 separately repeated replacement after the 256-key run.

[Close requires dropping all endpoint clones for socket release](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint.rs#L1794-L1799). WP1 must own every clone, join work and verify release. A timeout must report incomplete cleanup. The known peer here was pinned in memory. No durable pairing was involved.

### 7. Gated writes and reset

**Measured on both hosts.** [The send wrapper](../../../spikes/device-link-probe/src/frames.rs) sets priority before writing, locks for each native `poll_write` of at most 512 bytes and takes the same lock for finish. The test declared an 8,192-byte body with a two-byte header. After 10 native polls the 4,096-byte window was full. The mutex was available while pending. Revoking and polling the same future again made zero more native calls. The receiver read the header and 4,094 body bytes before the writer was dropped, then observed the explicit reset code. Zero effects.

The second test revoked after the whole body but before finish, sent a short body with clean FIN, and sent a valid frame. Only the valid frame produced an effect, exactly once. The probe uses one frame per bidirectional stream. [Dropping a plain Noq sender can finish it](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq/src/send_stream.rs#L417-L440). Reset cannot recall an already accepted handoff. The blocked case must be treated as possibly sent.

### 8. Unified features with mDNS

**Measured.** Both native graphs resolved the following transport subset. The [regression check](../../../spikes/device-link-probe/src/main.rs) reads the locked Cargo graph and fails if portmapper appears. The inverse tree shows the probe selecting `tls-ring-ml-kem`, which enables `tls-ring`. The mDNS adapter shares that Iroh and adds no Iroh feature.

| Package | Unified features |
| --- | --- |
| iroh-mdns-address-lookup 0.6.1 | none |
| iroh 1.7.0 | tls-ring, tls-ring-ml-kem |
| iroh-base 1.7.0 | key, relay |
| iroh-dns 1.7.0 | default, tls-ring |
| iroh-relay 1.7.0 | tls-ring, tls-ring-ml-kem |
| iroh-metrics 1.0.3 | none |
| noq 1.7.0 | ring, ring-ml-kem, runtime-tokio, rustls |
| noq-proto 1.7.0 | ring, ring-ml-kem, rustls |
| noq-udp 1.7.0 | default, tracing, tracing-log |

Iroh defaults, including port mapping, metrics collection and the fast Apple datapath, stayed off. The factory also sets `PortmapperConfig::Disabled`, clears relay transports and address lookup, and disables key logging. Relay and DNS libraries are still compiled. A feature graph alone cannot prove traffic absence. The shipping graphs and network captures remain outstanding.

### 9. Dual bind, fallback and Tailscale

**Measured on the Mac.** Clearing IP transports and requesting one required wildcard bind per family worked on both UDP 54681 and 54682. Each test held the first endpoint open. The second bind hit `BindError::Sockets` with `AddrInUse`. Retrying both families with port zero and the same key succeeded. IPv4 and IPv6 got different ports on both retries. Every returned address matched its family's actual bound port. Save and advertise socket addresses individually. A single fallback port would lose information.

[The interface check](../../../spikes/device-link-probe/src/sockets.rs) compared advertised routes with active interfaces. The endpoint advertised only a subset of available addresses. A bound IPv6 socket did not guarantee an advertised IPv6 route.

### Proposed starting limits for WP1

These are proposals for boundary tests. Only the socket, retention and flow-control observations above are measurements.

| Item | Proposal | Basis |
| --- | --- | --- |
| Fixed UDP ports | Production 54681, development 54682. Retry both on zero only for address in use | Both passed Q9. These are private-use choices and can collide |
| Fresh rejected identities per endpoint | Schedule replacement at 128. Hard cap 256, reserving a slot before each potentially new inbound handshake | At 128, RSS was 3,568 KiB above the first-key sample. The cap stays within the measured range |
| Replacement rate | Prefer idle replacement. At most one per 10 min while links are live | At the hard cap refuse further unknown-cost accepts until replacement is allowed. Keep outgoing pinned dials available |
| Handshakes through admission and draining | 32 total, 4 per source IP, reserve 4 of the 32 for known outbound dials | Avoid waiting for untrusted work to drain before dialing |
| Incoming rate | Token buckets for first attempts, 8/s with burst 16 globally and 2/s with burst 4 per IP. Bound source accounting to 256 buckets. Refuse overflow | Starting values for flood and reconnect tests. Retry must also stay bounded |
| Admission | 10 s total, 4 KiB received per connection, 16 KiB per source and 128 KiB overall at those concurrency limits | Q7 exercised the receive window. A credit window alone cannot cap cumulative reads or Noq's earlier queue |
| Writes and liveness | 512 bytes per gated poll for the first tests, keepalive 5 s, idle timeout 15 s | Probe settings. Measure throughput and dead paths before fixing them |

Keep the [remaining plan budgets](device-links-implementation.md#budgets), including 16 peers and 120 s per attempt. Charge potential mappings until denial or admission is known. Count distinct identities for the lifetime of the endpoint, including retired grants, and account separately for the bounded set of pinned peers. Never free a mapping slot solely because an actor expired. WP1 must exercise saturation and cooldown while a known peer needs to reconnect.

### Invariant coverage and limits

| Contract | Passing probe evidence | Still open |
| --- | --- | --- |
| I2 | Q1 reproduces the hazard on two streams | Zero effects before admission, including revoked and stale grants |
| I6, I11 | Q7 rechecks a blocked write and finish, resets on abandon and rejects incomplete frames | Gate model and stress, application handoffs, delivery reporting and no replay on reconnect |
| I8 | Q2 checks the negotiated group and negative cases. Q8 checks the probe graph. Q9 checks bind policy | Production factory, shipping graphs, packet captures |
| I9 | Q4 demonstrates the lower-layer limit. Q5 measures fresh-key retention. Q7 hits a flow-control boundary | Enforced driver budgets, hostile input, concurrent load and fuzzing |
| I14 | Q5 and Q6 prove socket reuse and authenticated reconnect after replacement | In-flight writes, cancelled bind and completion of all native work |

No product invariant is closed at WP0. I1, I3 to I5, I7, I10, I12 and I13 have no implementation tests yet. No installed app, cross-machine traffic, real LAN or tailnet dial, discovery interoperability, credential storage or independent protocol review was exercised. Gate B and Gate C remain open.

## WP1. Private transport, 2026-12-13

[device-link 0.1.0](../../../packages/device-link/Cargo.toml) is a root workspace member with its own version. Only its [private factory](../../../packages/device-link/src/driver/factory.rs) constructs endpoints. The [supervisor](../../../packages/device-link/src/driver/supervisor.rs) owns the socket lifetime and joins the connection tasks. Each connection owns its native stream tasks. Callers hold bounded channels so a held handle cannot keep the socket alive. Loopback tests live beside this code to exercise the private boundary without making any native API public.

The driver takes a caller's Tokio handle and loads a seed into zeroing scratch space on a blocking worker. No key is generated on a missing, locked or corrupt read. The tests used disposable identities in memory. The default SSH path, desktop integration and credential stores were untouched.

### Checks

Both hosts from WP0 ran stock Iroh and Noq 1.7.0 with rustls 0.23.49, Tokio 1.54.2 and Loom 0.7.3. Run from the root with the development UDP port free to exercise the additional wildcard bind test.

```sh
cargo fmt --check -p device-link
cargo clippy --locked -p device-link --all-features --all-targets -- -D warnings
cargo test --locked -p device-link --all-features -- --include-ignored
cargo tree --locked --workspace --prefix none --format '{p} [{f}]'
npm run check
```

| Host | Result |
| --- | --- |
| macOS, root workspace | Format and Clippy passed. All 26 crate tests passed, including wildcard port collision and release for both address families. |
| macOS, repository | `npm run check` passed, including the default root tests, desktop tests and desktop check. The default suite skipped the wildcard case run separately above and three existing desktop tests. Existing lint and bundle warnings remain. |
| Windows, temporary native workspace containing just the crate and its pruned lockfile | All 26 passed with two test threads, including the dual-stack bind, Loom and dependency tests. No Windows desktop build. |

The [dependency test](../../../packages/device-link/tests/dependencies.rs) checks the crate graph. The root workspace tree also showed `iroh [tls-ring,tls-ring-ml-kem]` and `noq [ring,ring-ml-kem,runtime-tokio,rustls]`, with no portmapper, Swift, FluidAudio, Ghostty or Zig dependency. No shipping binary uses this crate yet. The application feature tests and shipping binary graphs start with those integrations.

### Measured coverage

| Contract | Passing tests and limits |
| --- | --- |
| I6 | [Loom](../../../packages/device-link/tests/reservation_model.rs) uses the same mutex state machine as the grant gate. The [stress test](../../../packages/device-link/src/driver/gate.rs) runs eight threads with 10,000 attempts each against revocation. A superseded connection cannot reserve even with the same ID. A retired slot cannot be reinstalled. |
| I7 | [Identity tests](../../../packages/device-link/src/driver/tests/lifecycle.rs) reject unavailable and mismatched seeds before binding. Idle startup reads no seed. Cancelling an activation discards the loaded key. Public peer debug output is redacted. |
| I8, I12 | [Screening tests](../../../packages/device-link/src/driver/tests/refusal.rs) reject classical-only and cross-channel peers in both directions. Tests cover missing or unrecognized handshake data, wrong pins, unknown peers, disallowed directions, closed pairing, route policy and request correlation. Refusals deliver no candidate or buffered frame at the rejecting boundary. Deferred, cancelled, refused and timed out dials are distinct. A transport refusal says nothing about a removed grant. |
| I9 | [Budget tests](../../../packages/device-link/src/driver/budget.rs) cover per-source and global saturation, refill, duplicate keys, the 128 and 256 thresholds, and buffer lifetime across replacement. The lifecycle test timed out an idle negotiation after 10 s. [Traffic tests](../../../packages/device-link/src/driver/tests/traffic.rs) cover malformed lengths, cumulative control limits, a stalled reader and a burst of 25 real keys from one source. A known outbound link still opened. |
| I11 | After a prefix of an 8 MiB frame, revocation woke a blocked sender with a possibly sent result. A new write was definitely unsent. Finish failed as possibly sent and the incomplete frame never reached the reader. |
| I13 | The graph has no Reverie, UI or database dependency. The private pairing connection exposes one control stream and cannot promote itself to a link. |
| I14 | Replacement invalidated held streams and leases, kept the key and port and allowed a new authenticated connection. Shutdown released the socket with a blocked write and live clones. A cancelled activation left no listener. A second shutdown returned the same result. |

For the automatic replacement test, 127 denials were entered in the accounting table, then one real unknown peer triggered replacement on the supervisor timer. With a live link on the new endpoint, 256 synthetic entries filled the table. Another unknown-cost reservation failed, replacement was deferred during cooldown, and an outgoing connection to a second pinned peer succeeded. This tests the policy separately from the 256 real handshakes and memory observations in WP0.

### Limits in use

- The driver counts unadmitted, active and draining connections together against 32 global and four per IP. Four global places and one per IP are reserved for known dials. The 256 source rows also reserve four for known dials. The WP0 token buckets charge the original request and the validated retry.
- Each potential mapping is charged before TLS. Unknown-cost mappings, including cancellations that could have registered a key, count toward replacement at 128 and refusal at 256. The first 16 outbound pins have separate space. Only verified endpoint retirement clears the mapping ledger. Active links impose a ten-minute replacement cooldown.
- Before admission the single control stream allows 4,096 bytes per direction including length prefixes, with 10 s from handshake start. Each native send poll reserves at most 512 bytes. Frame payloads are limited to 8 MiB each, 16 MiB per peer and 64 MiB overall, including frames held after replacement. These counters exclude native QUIC buffers.
- [Noq's connection task](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq/src/connection.rs#L250-L290) retains a native reference while draining. The driver checks a weak handle. When a failed handshake provides no handle it charges a conservative 60 s or until endpoint retirement, based on [Noq's close interval](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/connection/mod.rs#L6709-L6718). This can defer legitimate dials. The listener queue limits in Q4 still apply below these controls.

### Failed checks and remaining work

- The first compile failed with E0583 while the private module was missing. Clippy later rejected loading the gate module twice in one test crate. The model now compiles the shared slot in a separate integration test. Both checks passed on rerun.
- The timeout test failed when a previously contacted key had another reachable route. A fresh key with only a silent socket now times out. The first admission expiry test failed during shutdown with Tokio time paused. Running the real transport and the test on the same clock passed.
- A ledger test failed because it expected a known repeated inbound key to be identifiable before TLS at slot 256. The corrected test checks duplicate accounting below the cap and requires deferral at the cap.
- Restoring the old locked rustc-hash 2.1.2 failed dependency resolution. n0-dns-resolver 0.1.2 requires at least 2.1.3. The root lockfile uses stock 2.1.4.

No measurement contradicted the design. The tests use a fixture for choosing an admitted link after the driver checks. They do not establish mutual acceptance, durable consent or removal, safe early-data handling, application replay behavior or stream policy. No packet capture, application tracing or secret-marker audit, codec fuzz run, discovery test, real LAN or tailnet link, throughput or dead-path measurement ran in WP1. The keepalive and idle timeout remain provisional. Gate B and Gate C remain open.

## WP2. Pairing and admission, 2026-12-13

The [wire draft](device-links-wire.md) came first. Its fixtures use fixed exporter outputs so an independent reviewer can reproduce the application calculations without controlling a TLS handshake. Python's standard library produced the vectors independently of the Rust implementation. [Rust tests](../../../packages/device-link/src/wire/tests.rs) read them directly from the draft, check the authenticated messages byte for byte and reject one-byte changes. This is a consistency check. The independent protocol review is still required.

[The pairing module](../../../packages/device-link/src/pairing/mod.rs) owns local attempts, review tokens, enrollment and preface checks, the ordered saves, simultaneous dial selection, and admission on a fresh connection. A single writer checks every durable revision. A separate route table can only look up an existing grant. The receiver checks the opening value, connection, kind, direction and limits before returning any stream. Each grant's revoker fences work before waiting for storage.

### Checks and evidence

Same macOS and Windows hosts, Rust version and transport versions as WP1. The crate uses hmac 0.13.0, sha2 0.11.3, getrandom 0.4.2, base64ct 1.8.3 and subtle 2.6.1. All identities were disposable. The injected stores were in memory. No product credential, real device list or desktop adapter was used.

- The WP1 format, Clippy and all-feature test commands passed on the Mac. All 48 tests passed, including the previously ignored dual-stack test. Windows passed the same 48 tests with two test threads, in a temporary workspace containing the crate, the wire draft and a pruned lockfile.
- Repository `npm run check` passed. The default root suite ran 47 device-link tests, skipping only the separately exercised wildcard bind. Three existing desktop tests were ignored. The workspace tree retained the WP1 Iroh and Noq features and remained free of Swift and Zig. No Reverie binary has a device-link feature to run at WP2.
- An initial compile failed because the role enum had insufficient visibility for its re-export. The enum is now public with native policy internals kept private. Clippy initially failed on a manual multiple-of check in the fault fixture. The corrected build and Clippy reruns passed.
- No measured pairing result contradicted the interruption table. The source review for discovery below found a separate WP3 constraint.

| Contract | Passing tests on both hosts |
| --- | --- |
| I1 | [Admission](../../../packages/device-link/src/pairing/tests/admission.rs) and [interruption](../../../packages/device-link/src/pairing/tests/interruptions.rs) tests rejected stale IDs on either side, pending, committed and removed grants, preface rejection and lost acceptance in either direction. Opposite dials converged on the smaller dialer key and a late loser close left the winning stream usable. |
| I2 | A [ticket-capable test peer](../../../packages/device-link/src/driver/early.rs) resumed with early bytes on the control stream. It received no credit for a second stream during the 50 ms check. The stale answer caused no claim, review, validator call or write. The normal listener allows one control stream before admission. WP0 separately observed two early streams with more native credit. |
| I3, I4 | [Attempt tests](../../../packages/device-link/src/pairing/tests/attempts.rs) covered a racing claim, wrong proof, reuse, expiry, cancellation, network change, late approval, self-pairing and duplicate application keys. Both users saw the same number and could not approve changed review fields or reuse the token. Each of the five writes failed in turn before commit. Each of the five corresponding messages was separately dropped after commit. Reopening every saved prefix retired incomplete rows. Only the joiner remained active after a lost receipt. Both remained active after a lost final notification. |
| I5 | An unknown ID, false address, stale network generation, oversized list and delayed refresh after removal could not create, revise or restore trust. This used the in-memory candidate table, without multicast. |
| I6 | [Removal faults](../../../packages/device-link/src/pairing/tests/interruptions.rs) covered committed, definitely failed, and unknown outcomes on either side of a simulated durable write. All fenced reservations locally. Unknown blocked competing writes. Reopen returned only the actual durable state. |
| I7 | A subprocess forced a provider panic with synthetic seed and invitation markers and checked stdout and stderr, including the panic output. No markers appeared. Cancellation cleared the attempt secret and review. This does not test application crash logs or UI persistence. |
| I9, I10 | The parser rejected truncation, extra bytes, invalid names, expired invitations, excess routes and invalid lengths. The stream checks rejected absent, stale, wrong-direction and unknown openers, a viewer-only agent stream and a ninth terminal on either side. A fresh permitted stream worked after release. |

Local choices for review include 16 routes per peer, a ten-minute lifetime for unverified hints and a durable set of retired pairing IDs. The writer reserves room for every existing entry and refuses additional pairing at 65,536 total current and retired generations. It never evicts a retired ID. The wire draft names the final saved notification. Loss of that notification leaves both entries active as required by row e.

### Still unverified

No real disk rename, power loss, installed vault, persisted UI, diagnostic archive, application queue handoff, fuzz campaign, real network or multicast check ran here. Restart tests reload in-memory durable snapshots. The one-stream credit prevented sending a second early stream through the normal listener. The two-stream early-data experiment, stale and revoked admission cases, and invalid post-admission openers ran separately. They do not demonstrate a second early stream being read on a successfully admitted production connection. No product feature has been enabled. Gate B and Gate C remain open.

### WP3 dependency review, I9

**Source finding.** The WP0 graph includes iroh-mdns-address-lookup 0.6.1 and swarm-discovery 0.6.6. The [builder](https://github.com/n0-computer/iroh-address-lookups/blob/0f5f547cc65514e4537d4e66f776319ea8e30a2e/iroh-mdns-address-lookup/src/lib.rs#L161-L246) filters addresses being published. It has no inbound peer filter or count limit. The [lookup task](https://github.com/n0-computer/iroh-address-lookups/blob/0f5f547cc65514e4537d4e66f776319ea8e30a2e/iroh-mdns-address-lookup/src/lib.rs#L370-L435) caches a discovered ID before a subscriber sees it. Its [cache insertion](https://github.com/n0-computer/iroh-address-lookups/blob/0f5f547cc65514e4537d4e66f776319ea8e30a2e/iroh-mdns-address-lookup/src/lib.rs#L563-L587) has no count bound. The [underlying updater](https://github.com/rkuhn/swarm-discovery/blob/6ab4e590b36efd0135d25a3f2cf5520f074daefd/src/updater.rs#L35-L85) also retains peers and adjusts expiry with population. Expiry cannot enforce a maximum count before allocation.

The 16-route cap applies after those allocations. A bounded subscriber or a service name cannot enforce I9 inside the named adapter. This is a source finding, with no multicast load or memory measurement. The WP0 feature-tree result still holds. No adapter was added, forked or patched. Changing the discovery adapter in the design of record requires the owner's decision.

## WP3. Public facade and discovery, 2026-12-13

The owner chose to continue with the planned stock adapter after discussing the denial of service risk above. Discovery remains opt-in. The upstream count bound in I9 remains open. No fork, patch or custom mDNS protocol was introduced.

The [public facade](../../../packages/device-link/src/lib.rs) exposes local pairing actions, explicit invitation display, revisioned snapshots, a bounded receiver of admitted links, connection-specific reservations and complete frames. The [node task](../../../packages/device-link/src/pairing/node/service.rs) owns commands, route refresh and link delivery. There are 32 command slots, 32 concurrent jobs and 16 queued links. A removal waits for command capacity. Every dequeued link is checked again. Reconnect allows one pending dial per peer with exponential backoff capped at 60 seconds plus up to 749 ms jitter. Repeated sightings cannot bypass a pending attempt or reset the timer.

The [mDNS adapter](../../../packages/device-link/src/driver/discovery.rs) lives inside the private driver because it uses Iroh types. It subscribes separately and never registers a resolver on an endpoint. The application and release channel select a DNS-SD name. The upstream handles abort on drop without exposing a join operation. A dedicated current-thread Tokio runtime owns those tasks only while browsing. Reset and shutdown wait for its destruction. The node and connection tasks use the caller's runtime.

The adapter checks active IDs before allocating its own route vector. The [candidate table](../../../packages/device-link/src/pairing/routes.rs) checks the current grant and network generation, coalesces normalized addresses for an instance and keeps a successful route separate. The cap is 16 per peer including that route. Unverified hints expire at 600 seconds. A multicast expiry leaves manual and verified routes alone. A network change clears the table and restarts discovery. The browser also restarts after 600 seconds to limit cache lifetime. This cannot bound a burst inside that period. The subscriber has no interface index, so it cannot distinguish two interfaces reporting the same address. The OS callback that will call `network_changed` is still pending.

### Measured on macOS

Same Mac and toolchain as WP2. Stock Iroh and Noq 1.7.0, iroh-mdns-address-lookup 0.6.1, swarm-discovery 0.6.6. All key material and trust lists were disposable and in memory.

- `cargo test --locked -p device-link --all-features -- --include-ignored --test-threads=2` passed 54 unit, two integration and seven compile-fail documentation tests. The dual-stack bind and real multicast tests both ran.
- `cargo run --locked -p device-link --example camera` passed. The [consumer](../../../packages/device-link/examples/camera.rs) simulated pasting invitation text and both users approving the same displayed number. A dial-only camera exchanged a picture fixture and acknowledgement with an accept-only receiver, dropped the connection and repeated on a fresh connection under the same grant. Both removed it. Discovery was off. No UI, clipboard or physical camera was involved.
- Formatting and Clippy with warnings denied passed for the crate. Clippy covered all targets with defaults off and with all features. The root workspace graph retained the WP1 Iroh and Noq features, without port mapping, Swift or Zig.
- Repository `npm run check` passed. The default root suite included 58 device-link tests, skipping only the wildcard bind exercised separately. Three desktop tests were ignored. Product features start in WP4.
- A Windows runner launch check failed before building. The available host did not recognize the Windows command. WP3 has no native Windows test result.

| Contract | New checks |
| --- | --- |
| I1, I3, I6, I14 | [Facade tests](../../../packages/device-link/src/pairing/node/tests.rs) covered lazy binding, local decline, a network change during pairing, automatic reconnect, stale contexts, registration removal, closure with a held link, and shutdown with discovery active. |
| I5, I9 | A real multicast restart recovered the saved grant on one Mac without any retained route. Direct reconnect also passed with discovery off and with a simulated unavailable browser. Tests checked unknown IDs, active-only advertising, no dial-only advertisements, filtered routes, duplicates, the 16-address boundary and expiry at 600 seconds. Importing a fresh invitation for a trusted peer left its revision unchanged. These bounds apply to device-link's own state. |
| I12 | The service label differs across applications and release channels. This is a deterministic name test alongside the existing cross-channel TLS refusal tests. |
| I13 | Seven compile-fail examples blocked opening streams from invitations, review and preface data, naming the private driver, or reaching raw connections, key sources and streams. The dependency test ran with discovery included. |

No new measurement contradicted the design. No physical multicast block, cross-machine discovery, cross-channel packet capture, multicast memory stress, interface-specific expiry or mobile interoperability check ran. The live test used two nodes on one Mac. Gate B stays open for the independent wire and vector review, written disposition of findings and outstanding invariant coverage. No product key or device list was accessed.

## WP4. Reverie stream protocol, 2026-12-13

### First scheduling experiment

The suspected race reproduced on the existing SSH path. Before implementing the new transport, `cargo test --locked -p reverie-core --features device-link i6_ssh_baseline` passed the characterization test (removed with the SSH worker in WP6) on macOS. This is a failure of the old path to provide the I6 guarantee. Two disposable peers used the existing Noise exchange over the local relay fixture. The receiver paused in terminal dispatch after the hub, run and attachment checks. The engine queue was empty. The owner removed the viewer and checked that the connection was no longer active. Releasing the pause delivered exactly one input into a bounded test queue. No actual PTY, desktop IPC or physical keystroke was involved. No default SSH behavior changed.

### Scope and ownership

- The [Reverie codecs](../../../packages/reverie-peer/src/link/mod.rs) carry the exact application version, machine UUID and enrolled device kind. The machine UUID is the uniqueness key. A phone has the dial-only role. A desktop has both roles. Enrollment checks the role against the kind. Admission checks the local binding again. The device-link opener authenticates the type and direction once. Both native writers set stream priority before application data. Splitting a channel retains one credit until both halves are dropped.
- [The viewer](../../../packages/reverie-peer/src/viewer/driver.rs) retains one outbox per pairing. The control task hands off one operation or looks up its original ID. A separate task receives full projections. The [terminal client](../../../packages/reverie-peer/src/viewer/terminal.rs) uses a one-item send queue and independent pushed frames. The viewer must explicitly acknowledge the generation of a full frame before sending input. Application activity renews the lease. Suspending a viewer drops the sending half even if the WebView never calls back.
- [The owner](../../../packages/reverie-core/src/peer/link/owner.rs) uses the existing workspace allowlist and controller. Command receipts and projections have separate streams. A watch channel coalesces changes while a write is pending. The owner also reconciles every three seconds. The desktop can call `changed` for local invalidations. The agent stream uses the existing destination approval and ordered exchange. It only runs between two desktops. Retirement is scoped to the pairing generation.
- [The queue](../../../packages/reverie-core/src/peer/link/handoff.rs) reserves capacity before taking the grant lock. Only the insertion runs under that lock. For a prepared commit or decision that borrows a transaction, the same blocking worker drains the one-slot queue before returning. A [terminal attachment](../../../packages/reverie-core/src/peer/link/terminal.rs) has four command slots, one ordered consumer and a six-second idle lease. [The desktop adapter](../../../apps/desktop/src-tauri/src/terminal/runtime/remote.rs) checks the host lease, current run, resize barrier and generation at insertion. Only then can its writer issue IPC. The existing frame queue still caps at 64 frames or 1 MiB. Each history request and reply includes a request ID, exact attachment, run, connection, range and generation.
- The Cargo feature is `device-link` in all three product crates. The extra `reverie-core/device-link-loopback` test feature selects a loopback-only address policy and ephemeral port for the fixtures. The private factory remains the sole endpoint constructor. Neither the normal feature nor the default product graphs select the test policy.

### Measurements on the WP2 Mac

The tests used disposable identities, in-memory trust stores, temporary fixtures and simulated screens. No connection to another computer was needed. The desktop executable still starts its SSH service. The new stream runtime has no production startup, pairing UI or storage wiring until WP5.

| Contract | Observed result |
| --- | --- |
| I1, I4, I10 | [Profile tests](../../../packages/reverie-peer/src/link/profile.rs) rejected every truncated and single-byte changed preface, extra bytes, self, unsupported kind and kind/role mismatch. [Phone test](../../../packages/reverie-core/src/peer/link/tests/control.rs) received a projection and command receipt, with no owner registration and no agent stream. No mobile app was built. |
| I6 | [Queue test](../../../packages/reverie-core/src/peer/link/tests/mod.rs) delivered item 1 exactly once after removal. Item 2 paused before insertion and never entered the queue. [Terminal tests](../../../packages/reverie-core/src/peer/link/tests/terminal.rs) fixed the run and lease, then paused on either side of the actual new handoff. Removal first gave zero new accepted actions. The reverse schedule gave one. Decision and commit reservations accepted the prepared step only before retirement. [Agent test](../../../packages/reverie-core/src/peer/link/tests/agents.rs) rejected the second directory while the old route was deliberately still registered. |
| I9 | [Codec checks](../../../packages/reverie-peer/src/link/codec.rs) counted 50,000 combined projection rows before constructing records, rejected 50,001, rejected an extra workspace field and an oversized agent directory. Text payloads were checked at 128 KiB and one byte over. A wrapping history range failed. The upstream mDNS issue remains open. |
| I10, I11 | A control receipt arrived while a 2 MiB projection remained blocked on an unread stream. After a committed command lost its receipt, the viewer kept the pending ID. A new connection performed one lookup and the owner counted one mutation. Desktop fixtures controlled screens in both directions. Suspension released one direction without another UI call. Input before applying a full frame and stale input after resize failed. Resize discarded a delayed 72,000-byte band. An idle screen lost control while the link stayed connected. |
| I1, I6, I11 | Two desktop fixtures with identical local session IDs required destination consent, exchanged ordered messages across a disconnect and invalidated the previous route after a new runtime epoch. The test used the existing connection service and in-memory repository. |
| I8, I13 | The default core and desktop normal dependency trees contained neither device-link nor Iroh. The viewer feature tree excluded core, persistence, PTY, Ghostty, Tauri and speech. The root workspace tree included device-link and excluded Swift, FluidAudio, Ghostty and Zig. |

The feature-enabled desktop normal tree resolved `iroh 1.7.0 [tls-ring,tls-ring-ml-kem]`, `noq 1.7.0 [ring,ring-ml-kem,runtime-tokio,rustls]`, `iroh-mdns-address-lookup 0.6.1` and `swarm-discovery 0.6.6`. No portmapper. This separate lockfile selected rustls 0.23.49 with logging, ring, std and tls12, ml-kem 0.3.7 and Tokio 1.52.3. The root tests use the versions in WP2. A resolved feature tree is not evidence of packet destinations or the absence of sensitive logs. No other shipping binary gained a transport feature.

### Checks

```sh
cargo test --locked -p reverie-core -p reverie-peer --features reverie-core/device-link-loopback
cargo test --locked -p device-link --all-features -- --test-threads=2
node scripts/run-with-zig.mjs cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --features device-link
cargo tree --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --features device-link --edges normal --prefix none --format '{p} [{f}]'
npm run check
```

The feature-enabled core and peer runs passed 354 and 13 tests respectively. This includes 11 new link integration tests and the existing SSH-path characterization. Formatting of touched Rust files and whitespace checks passed. A development Clippy run with all features and targets in the three workspace crates passed with existing warnings, including the outbox method name and core test placement. It did not lint the desktop.

Failed checks. The first owner build failed with E0364 and E0603 because the commit function was private to the link module. The function now has peer-module visibility. The corrected tests passed. Restoring the desktop lockfile's plist 1.9.0 failed resolution. Iroh's netwatch 0.20.3 uses netdev 0.48.1, which requires plist 1.10 or newer. The desktop lockfile uses stock 1.10.5.

The final all-feature device-link run passed 52 unit tests, two integration tests and seven compile-fail examples. The split-stream test kept the terminal credit until both halves were dropped. The wildcard bind and live multicast were skipped in WP4. Both ran in WP3. The feature-enabled desktop rerun passed 173 unit tests and one session host test with three existing skips. Repository `npm run check` passed, including the default root tests, 174 desktop tests with the same three skips and the default desktop check. The desktop linker reported the existing duplicate framework rpath warning. The WP4 checks ran locally on macOS. No Windows result is claimed for WP4.

### Limits and gates

The new measurements confirm the suspected old-path ordering issue. No new measurement contradicted the stream design. The scheduling tests establish the ordering of the in-memory application handoff. They do not establish end-to-end behavior with an installed terminal process, a real approval prompt, actual database failure, a frozen WebView or an OS sleep cycle. No throughput or input latency measurement, packet capture, fuzz campaign, cross-machine test, installed identity or trust-store trial ran here. The phone was a protocol role inside a Rust test.

Gate B remains open. The stock discovery cache limit in I9, the independent wire and vector review and written disposition of findings remain outstanding. No part of WP5 was started. SSH remains the default. Gate C and cutover are still pending.

## Independent reviews, 2026-12-13

Gate A still covers the disposable prototype. Gate B remains open. The independent wire review is complete. The tables in this section record the initial findings before correction. See [current status](#review-corrections-and-disposable-wp5-work) for follow-up. Earlier WP entries record the results at the time of each milestone. The [reporting checklist](device-links-implementation.md#reporting) now calls for a fresh GPT-6.3 Astra reviewer at every package boundary, separate from the Gate B protocol reviewer.

### Protocol and vectors

The [independent protocol review](device-links-protocol-review.md) checked wire v1 against the working tree based on `b7b7f20`. The reviewer wrote a [separate calculation](../../../spikes/device-link-probe/check_wire_v1.py) before reading the Rust implementation. All 17 pairing and nine link rows matched. Two link rows check encoding only. The exporter outputs were fixed inputs. The reviewer passed seven selected unit tests and one Loom model. The implementer repeated the independent calculation and three offline Rust wire tests successfully.

| Finding | Current disposition |
| --- | --- |
| R1, critical | Source review found that one side can still choose enrollment data after the comparison becomes predictable. The number cannot provide the promised assurance under T6. No live demonstration ran. Ask the owner before revising the ceremony. Bind both contributions before the result can be predicted, then regenerate the vectors and repeat independent review. [RFC 6189 section 4.4.1.1](https://www.rfc-editor.org/rfc/rfc6189.html#section-4.4.1.1) describes the role of a commitment in another protocol. No replacement protocol has been selected. |
| R2, high | All six [activation checks](../../../spikes/device-link-probe/review_activation.rs) failed in a temporary crate copy. In both roles, cancellation, network change and connection loss during the final save left a grant active after reopening the in-memory store. Cancellation and network change reported cancelled. Connection loss reported done. This contradicts the intended interruption behavior. Define when activation becomes irreversible and order cancellation against it. |
| R3, high | Distinguish the local save outcome from confirmation by the peer, including uncertain writes. Track with WP3-1. |
| R4 to R6, medium | Recheck authority before admission replies, complete I2 evidence for early streams and specify the missing wire rules. The reviewer did not observe an application handoff after removal. |

### Package reviews

Each reviewer started with a separate context and the launcher set to `gpt-6.3-astra`. WP2 has a documentation audit only. The other package reports cover the uncommitted implementation. The reports distinguish reproduced results from inspection and identify the work still unverified.

| Package | Review and follow-up |
| --- | --- |
| [WP0](device-links-wp0-review.md) | Nine focused macOS tests passed. Keep the gate limited to feasibility. Reconcile the server resumption claim, measure lock contention, cover failed dials in lifetime accounting and strengthen the probe controls. |
| [WP1](device-links-wp1-review.md) | Hold sign-off. All 23 enabled driver tests, two integration tests and seven compile-fail examples passed. Separate probes found a frame timeout, a successful connection despite a silent route hint, a first scheduled replacement that dropped a live link and a transient bind after cancellation. |
| [WP2](device-links-wp2-review.md) | Implementation review incomplete. The platform stopped that reviewer for possible cybersecurity risk without identifying a line or test. A separate audit of the WP2 entry found complete documentation for I10 and gaps in I1 through I7. It ran no tests. A documentation gap alone does not establish a failure. The separate protocol review records the six actual failures. |
| [WP3](device-links-wp3-review.md) | Ten offline tests passed and the camera example type-checked. WP3-1 overlaps R2 and R3. WP3-2 keeps the upstream I9 cache bound open under the owner's choice to continue with stock discovery. WP3-3 through WP3-6 cover stale network work, validator lifetime, the last route expiring before its first try and lost interface identity. These are inspection findings. |
| [WP4](device-links-wp4-review.md) | Hold sign-off. All 21 focused tests passed, including both simulated terminal removal orders. Inspection found that a remote write can follow local takeover and blocked host work can delay lease expiry. Findings 3 through 7 cover receipt lookup, definite send failures, history invalidation, stale agent routes and field limits applied after allocation. The desktop races were not reproduced. |

The WP0 Windows-target dependency tree check initially failed offline because `ipconfig 0.3.5` was missing. After fetching the locked dependencies, the online and offline trees matched for `x86_64-pc-windows-msvc`. Iroh retained only `tls-ring,tls-ring-ml-kem`. Noq retained `ring,ring-ml-kem,runtime-tokio,rustls`. Portmapper was absent. This was a graph check on macOS. No native Windows check was repeated.

The WP1 reviewer measured a permitted 8 MiB frame with an active reader in a temporary copy. With 4 KiB stream credit it completed in 1.360 s at zero delay and failed at 10.090 s with 10 ms added on the return path. A trial with 32 KiB credit completed in 4.023 s under that delay. The default path selection bypassed the delay, so these measurements used a test selector. They establish a failure under controlled conditions. They do not set a new budget or predict performance on a particular network.

No invariant gains full sign-off from these reviews. WP1 through WP3 remain open for Gate B. WP4 still needs the missing runtime parity and ordering checks. SSH remains the default. WP5 has not started. No real identity or trust list was used.

## Review corrections and disposable WP5 work

Gate B remains open. The owner approved revisiting the matching number and beginning the disposable portion of WP5 in parallel. SSH remains the default. The new desktop command is feature-gated and has no installed startup owner. Its test owner uses temporary directories and disposable loopback identities. No real identity, real device list, Keychain or DPAPI access was enabled.

### Pairing corrections

| Finding | Verification and disposition |
| --- | --- |
| R1 | Corrected. The original comparison let a participant choose enrollment data too late. [Pairing v2](device-links-wire.md#pairing) commits both parties to fresh random contributions bound to the exact enrollments and authenticated context. A failed exchange ends the attempt. Both users still compare six digits and approve. The invitation and pairing ALPN require v2. Link admission stays at v1. The [independent recheck](device-links-pairing-v2-review.md) recommends closure. |
| R2 | Corrected. [The regression tests](../../../packages/device-link/src/pairing/tests/activation.rs) cover the six previously failing combinations of role and interruption, plus expiry in each role. Each pauses both before and after the single-use commit permit. Before permission, no active grant survived reopening. After permission, cancellation reported the writer's outcome, including a removable grant on success. |
| R3 and WP3-1 | Corrected in the crate. Local activation, the candidate ID and durable evidence of peer confirmation are separate. An unknown write blocks later edits pending inspection. A lost or invalid final notification leaves a visible unconfirmed grant. [Independent review](device-links-save-review.md) ran 20 focused tests and recommends closing R2, R3 and WP3-1 in the crate. |
| R4 and WP3-3 | Control writes and final selection check the exact grant and network generation. An old admission cannot replace a new winner. A preferred dial that fails before installation leaves the live fallback intact. Collect hints only after obtaining the opaque route target for the current network. Twelve focused tests and the Loom model passed, including delayed route completion and both final replies with a second grant still live. |
| R5 | Open. The combined early-stream sequence and all effect counters required by I2 remain unverified. Separate refusal and valid-stream tests do not supply that evidence. |
| R6 | Partial. The wire document now states approval order, local ID retirement limits, the fixed v1 stream profile, removal cleanup and save outcomes. The explicit display handle can still retain a copy until drop. No installed WebView retention or diagnostic test ran. |

Run `python3 -I -B spikes/device-link-probe/check_wire_v2.py` for the [current independent calculation](../../../spikes/device-link-probe/check_wire_v2.py). All 46 published rows matched, including supplied inputs, with comparison `614908`. Exporter outputs are fixed inputs. The original review and its v1 fixtures describe the prior revision. The current Rust tests also cover the rejection boundary, retry, final permitted block and exhaustion. The desktop projection checks `000000`, `000007` and `999999`. No numerical security probability or formal proof is claimed.

### Probe and transport corrections

- WP0 added a classical success control, an explicit Ignore call assertion, a held-clone bind assertion and separate family census summaries. Six focused tests, formatting and offline Clippy passed. The classical control negotiated X25519 and failed the hybrid validator as expected. Ignore ran twice with four dialer datagrams and no replies. The first exclusive bind succeeded 283 microseconds after dropping the clone, including polling. Q9 used a synthetic census. No new live interface or Windows result. T8 now states the stock server resumption limit. Native lock contention and outbound mapping memory remain unmeasured.
- The [WP1 follow-up](device-links-wp1-followup.md) found all four reported causes addressed by inspection. The driver tests passed 28 enabled cases with one wildcard skip. The negotiation connection window stays at 4 KiB. Byte 4,097 remained blocked for the 200 ms check. Each application stream has 32 KiB credit. Each admitted connection has 1 MiB, up to 32 MiB across all 32 slots including drain. Native heap overhead is separate from these limits and the application frame budgets.
- A stock loopback transfer of 8 MiB completed in 5.222 seconds with 313 runtime delays of 10 ms each. A control receipt arrived in 0.804 ms with eight unread streams and an 8 MiB projection pending. The old windows in a temporary control failed in 10.26 seconds. Runtime delays are different from the original delayed return path. No LAN or Tailscale latency result follows from these checks.
- Route promotion requires the observed selected IP path to have carried stream frames in both directions. The warm-cache case redialed the observed address after replacement. The soft threshold at 128 waits for idle. At 256 unknown-cost admissions stop and live-link cooldown still applies. A test counter at the bind call now distinguishes cancellation before binding from a short-lived unpublished bind.
- WP3-4 and WP3-5 have [callback](../../../packages/device-link/src/pairing/tests/mod.rs) and [routing](../../../packages/device-link/src/pairing/node/reconnect.rs) regressions. Both passed. Blocking validators retain their slot through cancellation and shutdown waits for them. Backoff increases between passes over distinct routes. All 16 candidates received a turn within the 600-second lifetime in paused time, including simulated ten-second dial durations. The upstream discovery cache and per-interface withdrawal limits in WP3-2 and WP3-6 remain open. Discovery stays opt-in.

### Desktop work in progress

The [native controller](../../../apps/desktop/src-tauri/src/peers/links/mod.rs) uses the same machine validator and exact-version preface as WP4. Its main-window command accepts host, join, review, approve, decline, cancel, progress, removal and status. Only an explicit host response contains invitation text. A local decision handle names one exact review. A second display invalidates the earlier decision. The controller tracks up to 16 recent operation results, with a durable attempt ID on each grant.

The [disposable file adapter](../../../apps/desktop/src-tauri/src/peers/links/store.rs) checks revisions under an exclusive owner lock. Recovery ignores reversible staging. A durable removal intent can retire only its recorded pairing. Tests cover recovery on either side of list replacement, a second reopening, competing owners, truncation, identity mismatch, stale intent and oversize input. On Unix the adapter syncs the directory before returning a recovered list. No power loss or Windows durability trial ran.

**Failed checks and corrections**

- The first expiry fixture froze the clock twice. After correcting the fixture, expiry passed in both roles on both sides of the commit boundary. Early driver builds overlapped the evolving store API and failed. The corrected shared tree compiled.
- The first two temporary-file pairing runs failed. The host could close the connection after sending the final notification while the joiner was still recording confirmation. The host now waits for normal peer shutdown up to three seconds within the original deadline. Closing the connection cannot substitute for the authenticated notification. An intermediate desktop build failed with E0308 during the terminal adapter transition. The next build passed all three desktop pairing and storage tests.
- The [desktop review](device-links-save-review.md#desktop-findings-by-inspection) found missing directory sync on reopen and missing operation correlation. Both were corrected. Its remaining dropped-waiter case now has a [passing regression](../../../apps/desktop/src-tauri/src/peers/links/tests.rs). Progress is captured with the review before the user votes. The test drops the approval future after its first pending poll, completes both saves, starts another attempt and still retrieves the original outcome. The extended run passed four tests, including a fresh admitted control stream, removal with that link open and reopening both stores. The controller was exercised below Tauri IPC. No installed app or WebView ran.
- The first crate formatting check flagged the discovery name closure after the ALPN constructor change. Formatting the file and rerunning the check passed.

### Runtime corrections and independent review

The [WP3 follow-up](device-links-wp3-followup.md) reviewed route ordering, admission, callback lifetime and retry scheduling. The review covered the node. OS network notifications and shutdown with a blocked application validator still need end-to-end checks.

The [WP4 follow-up](device-links-wp4-followup.md) found the seven original issues addressed in source. It also caught late attachment, queue saturation during takeover, late history and receipt ordering issues during the corrections. The reviewer inspected the fixes. The following runs provide separate execution evidence.

- I6, I10 and I11 have passing [terminal tests](../../../packages/reverie-core/src/peer/link/tests/terminal.rs). The per-host queue reserves room to restore local control. Delayed attachment cannot claim after release, expiry or removal. History cannot hold a lease alive. A desktop build failed with E0599 during the attachment change. The first delayed-attachment test also failed because it released the worker before the owner observed cancellation. The corrected fixture waits for the owner's stream task and checks that no claim was made.
- I1, I6, I10 and I11 have passing [control](../../../packages/reverie-core/src/peer/link/tests/control.rs) and [agent](../../../packages/reverie-core/src/peer/link/tests/agents.rs) cases. An accepted operation remains pending through replacement until the worker records its result. Reconnects must share the same owner. A retired route cannot replace or clear the new registration. A [definite send failure](../../../packages/reverie-peer/src/viewer/outbox.rs) and an unknown lookup now converge in either order. Final receipts survive immediate disconnect.
- I9 has passing decoded string bounds and [populated desktop frame tests](../../../apps/desktop/src-tauri/src/terminal/wire.rs). These check every truncated prefix of live and history frames including cells and the optional hyperlink trailer. A separate control test observes availability changes in both directions without a workspace commit. Both additions postdate the source review.

Still open in WP4 are a combined mid-command reset and lookup test, both removal orders during actual decisions and message delivery, and complete parity with SSH for duplicate input, terminal replacement and release. Receipt progress with blocked projection does not measure scheduling priority under congestion.

### Verification after the fixes

- `CARGO_NET_OFFLINE=true npm run check` passed. The default root run included 78 crate unit tests, two integration tests and seven doc tests, 342 core tests and ten peer tests. The desktop ran 173 unit tests and one integration test. The wildcard socket test, installed Codex, cached speech model and child-only terminal fixture were skipped.
- `cargo test --locked --offline -p device-link -p reverie-peer -p reverie-core --features device-link/discovery,reverie-core/device-link-loopback -- --test-threads=2` passed 81 crate unit tests, two integration tests, seven doc tests, 358 core tests and 18 peer tests. Wildcard bind and live multicast were skipped. After adding the availability regression, all 16 core link tests passed.
- `node scripts/run-with-zig.mjs cargo test --locked --offline --manifest-path apps/desktop/src-tauri/Cargo.toml --bin reverie-desktop --features device-link-loopback -- --test-threads=2` passed 179 tests including all four pairing and storage cases. Installed Codex and the cached speech model were skipped. The linker warned of a duplicate framework search path.
- `cargo clippy --offline --locked -p device-link --all-features --all-targets -- -D warnings`, `cargo fmt -p device-link -- --check` and the independent v2 fixture calculation passed.
- The full desktop test command above without `--bin reverie-desktop` also passed. It ran the same 179 unit tests and one integration test. The child-only terminal fixture remained skipped. The desktop `cargo check` with `--features device-link` and no loopback feature passed through the Zig wrapper.
- Offline Cargo dependency trees confirmed the default desktop excludes device-link and Iroh. The default root includes device-link without the Swift or Ghostty build dependencies. The crate's all-feature normal dependencies include stock Iroh and Noq 1.7.0 and exclude Reverie, Tauri and SQLite.
- The final full root run, `cargo test --locked --offline --features device-link/discovery,reverie-core/device-link-loopback -- --test-threads=2`, passed 528 tests including 359 core tests. The two network skips were unchanged. The feature runs used Cargo directly for the root and the Zig wrapper for the desktop. The npm script ran with its default features.

### Remaining checks

Passing tests now exercise cases under every ID from I1 to I14. This does not close the matrix. Gate B is open, including I2 combined effect checks, I9 discovery bounds and the incomplete WP2 implementation review. The independent pairing and save reviews covered their named findings. The stock discovery library remains opt-in with the owner's direction to proceed. Its cache behavior has not changed.

WP5 is partial. Startup with the installed identity, launch secret, OS integration, invitation display and QR, device management UI, terminal WebView, diagnostic filtering and installed machine checks remain outstanding. These local results say nothing about Windows durability or installed network behavior. Gate C has not run. SSH stays the default.

## Runtime parity and desktop sessions

### WP3 shutdown

[The public node test](../../../packages/device-link/src/pairing/node/tests.rs) held an enrollment validator during cancellation, then a preface validator during disconnect. In both cases the first shutdown waiter timed out after 500 ms while the callback was still running. A second shutdown completed after release, the receiver closed and the node reported no listener or connection. The first case saved no grant. The second kept its existing grant. This extends I14 coverage to the public service. The test does not bound a callback that never returns.

### WP4 application milestone

The [independent parity review](device-links-wp4-parity-review.md) found two gaps during this pass. A service restart did not exercise replacement of a single agent registration. Two requests for the same terminal could also complete in reverse order. The reviewer checked both corrections and found no remaining blocker for the reviewed application cases.

| Cases | Results |
| --- | --- |
| I1, I6, I10 | [Real control stream and approval waiter](../../../packages/reverie-core/src/peer/link/tests/decision.rs) with a fixture controller. Removal first leaves the local decision available. Acceptance first consumes it once. [Agent delivery](../../../packages/reverie-core/src/peer/link/tests/agents.rs) with the route held open stored zero or one message according to queue order. The same-service registration change retired the old address and rejected the stale send. The separate restart case still passed. Both check local scope, destination approval and both transcripts. |
| I11 | [Interrupted command](../../../packages/reverie-core/src/peer/link/tests/control.rs) used one disposable loopback connection. A test-only writer accepted the length and one payload byte, then reset. The replacement looked up the original pending ID once and returned Unknown. Zero mutations ran. The observation was at the local writer. The accepted command that loses its receipt has a separate test. |
| I6, I10, I11 | [Terminal parity](../../../packages/reverie-core/src/peer/link/tests/terminal/parity.rs) covers duplicate input, explicit release, reacquisition, a stale queued key, replacement, suspension and independent runs. Duplicate input reached the host once. The owner retires the previous lease before acquisition. The viewer orders same-run opens until the first response or closure, including when the UI never reads the first frame. |

The initial same-run replacement test failed with Offline instead of a new full frame. After fixing the owner, the new delayed-first-request test failed on the viewer. Both passed after the ordering change. The reviewer reran 11 terminal tests. A later silent-owner test took 17.23 seconds and exercised both the six-second wait and the 16-second first-response deadline. After timeout the same run requires a new connection. An unrelated run opened successfully. No application wire change was needed. An intermediate Rust build failed with E0277 on a test assertion about receipt status. The corrected control tests passed.

This meets the WP4 application test criteria on disposable loopback. It gives no installed SSH performance comparison. The simulated terminal and local approval fixture leave the native terminal and live hook checks for desktop integration.

### WP5 native work in progress

The [session registry](../../../packages/reverie-core/src/peer/link/sessions.rs) keeps one owner per node and one viewer per desktop grant. A replacement can recover a pending operation. Removing the grant clears the local viewer, including its cached receipt, and leaves the owner's SQLite record intact. A phone gets no reverse viewer. The [native review](device-links-wp5-native-review.md) identified four issues by inspection. All four were corrected and rechecked in source. The receipt cache change followed the review.

- [Desktop sessions](../../../apps/desktop/src-tauri/src/peers/links/tests/sessions.rs) use two disposable identities, two temporary SQLite databases and independent disposable launch secrets. The native controllers pair, publish workspace views in both directions and create a topic. A pause after SQLite commit but before the reply forces recovery. The controller saw one mutation and one lookup for the same ID. The replacement showed one topic with the saved ID and rejected the old command.
- [Approved names](../../../packages/reverie-peer/src/link/profile.rs) now travel in local application bindings alongside kind and UUID. The UUID remains the uniqueness key. The wire enrollment and preface are unchanged. The two names survived reconnection and [file reopen](../../../apps/desktop/src-tauri/src/peers/links/store/tests.rs). Prior disposable fixtures without a name fail validation. No installed data was migrated.
- I6 now covers an actual staging failure, an absent staging file after durable removal intent, and loss of the result after a successful file replacement. A failed staging write suspended access in memory and left the original grant on disk. A durable intent finished removal on reopen. A lost write result suspended the grant and blocked new pairing until inspection. Both paused cleanup schedules returned incomplete cleanup after three seconds. Cleanup finished after the service resumed. Closing the last registry handle cleared the retained viewer and prevented further commands.
- I7 now covers [private worker and command scopes](../../../apps/desktop/src-tauri/src/crash_log/device_link.rs). A separate desktop test process installed a verbose subscriber and planted synthetic values in tracing and a provider panic. Public control events on the same tracing target survived. Neither stdout, stderr nor the development crash file contained a marker. Redaction also ran before a file hook was available. The first desktop test build failed with E0603 because its scope assertion used a module-private function. The corrected test passed. No release binary or persisted WebView data was inspected.

### Check results and limits

| Check on macOS | Result |
| --- | --- |
| `CARGO_NET_OFFLINE=true npm run check` | Passed with default features. The root included the new crate. Default desktop tests passed 173 unit cases and one integration case. This run preceded the final feature-only corrections. |
| `cargo test --locked --offline --features device-link/discovery,reverie-core/device-link-loopback -- --test-threads=2` | 539 passed including 25 core link cases. The wildcard bind and live multicast cases were skipped. |
| `cargo test --locked --offline -p reverie-core -p reverie-peer --features reverie-core/device-link-loopback -- --test-threads=2` | After adding explicit receipt clearing on retirement, 368 core and 19 peer tests passed. |
| `node scripts/run-with-zig.mjs cargo test --locked --offline --manifest-path apps/desktop/src-tauri/Cargo.toml --features device-link-loopback -- --test-threads=2` | Final run passed 186 unit cases and one integration case. All 11 native device link tests ran. The installed Codex, cached Parakeet and child-only terminal fixtures were skipped. Duplicate framework search path warning. |
| Desktop `cargo check` through the same wrapper with `--features device-link` | Passed without the loopback feature. |
| `cargo clippy --offline --locked -p device-link --all-features --all-targets -- -D warnings` | Passed. The first scoped formatting check found an import ordering difference in the core module. Reformatting and repeating the check passed. |

The final desktop test checked that retirement clears the retained viewer's receipt and preserves the owner's SQLite record. The test controller uses the actual desktop workspace edit path with a stand-in for the process host. These runs do not verify installed agent or terminal cleanup, or any end-to-end WebView action. No result changed the transport design.

Gate B remains open for the combined I2 evidence, upstream I9 cache limit, incomplete WP2 implementation review and remaining matrix items. Discovery remains opt-in. WP5 still needs installed startup, channel-specific identity and launch secret storage, UI and QR, pushed frames in the WebView, platform callbacks, firewall and diagnostic checks. The runtime and file adapter were started only in disposable tests. Gate C has not run. SSH is still the default.

## Pairing recovery and device status

2026-12-13, macOS, Apple Silicon. Stock Iroh and Noq 1.7.0. The new runtime cases used loopback, disposable identities and memory or temporary file stores. No product identity, saved device list or platform credential service was used. SSH remains the default.

### WP2 lifecycle follow-up

The [independent lifecycle review](device-links-wp2-lifecycle-review.md) found four problems. All four reproduced. The reviewer rechecked the corrections and the delayed error follow-up by inspection. Runtime results below come from the implementation work.

| Invariant | Failing observation | Correction and passing result |
| --- | --- | --- |
| I3 | A delayed dial to the same host ended its replacement. | Each task retains [the original attempt](../../../packages/device-link/src/pairing/node/service.rs). The [replacement completed](../../../packages/device-link/src/pairing/tests/attempts.rs). A second test passed the old failure to the service and checked that the public snapshot retained its revision, open state and empty error. A failure of the current attempt did set the error. |
| I3, I9 | Importing a still-valid invitation again after cancelling it and another invitation reused a cancellation handle. | [Local attempt history](../../../packages/device-link/src/pairing/attempt.rs) holds only IDs and deadlines. An old ID stays retired through its expiry. I chose a cap of 128 unexpired local actions per node. At capacity the next action was deferred and the oldest ID stayed retired. No history is written to disk. |
| I3, I4 | Cancellation timed out while the host waited for the next message after its pending write. | [Cancellation interrupts network waits](../../../packages/device-link/src/pairing/ceremony.rs). A started write still reports its result. The [writer](../../../packages/device-link/src/pairing/trust.rs) retires a cancelled unfinished row before validating a replacement even if the old task has yet to resume. Both schedules passed at host pending, joiner pending and host committed with a second grant live. |
| I4 | A single failed retirement left an incomplete entry blocking another attempt. | One retry follows a definite failure. An unknown result stops writes until inspection. Four consecutive definite failures across cleanup and revalidation kept the row unavailable and the cleanup warning visible. A later attempt retired the old ID, saved a different ID and cleared the warning without restarting. |

The [24 recovery cases](../../../packages/device-link/src/pairing/tests/interruptions/recovery.rs) passed. Each stops either ceremony before or after each of the five ordered writes and the separate confirmation write. Both writers and attempt registries reopen against the saved lists. The tests check the surviving rows, retired IDs, pins, approved records and confirmation flags. At step d the joiner's unilateral grant could be removed. From step e fresh admission and reservations worked on both sides. The fixtures retain the disposable identities and transport drivers. They do not simulate a process kill, a power loss or an OS sleep.

[I1, I2 and I5 on ordinary reconnect](../../../packages/device-link/src/pairing/node/tests/effects.rs) passed. With a current grant, an outdated saved ID or removal while a validator waited, neither application receiver delivered a link before validation. The identity source reads, enrollment calls, attempt revisions and store writes stayed at their post-start baselines except for the requested removal write. Only the current pair exchanged the five-byte control payload after validation. These are disposable provider counters and local review state. The test does not observe the installed vault, UI prompts or the combined early-data sequence required by I2.

### WP3 reconnect follow-up

I5 and I9. With 16 hints a temporary capacity refusal on the final candidate made the [scheduler](../../../packages/device-link/src/pairing/node/reconnect.rs) wrap to the first candidate instead of trying the deferred one. The [paused-time tests](../../../packages/device-link/src/pairing/node/reconnect/tests.rs) now pass. One paced retry reached that candidate inside 180 simulated seconds. A second deferral let other candidates proceed. Repeated sightings preserved the retry deadline and a withdrawn route received no retry. Neither the grant nor the durable revision changed. A [late successful pairing result](../../../packages/device-link/src/pairing/tests/attempts.rs) after removal or network change installs no routes. These tests exercise local scheduling with discovery inputs. The upstream mDNS cache and per-interface withdrawal limitations are unchanged.

### WP5 native device status

- [Status](../../../apps/desktop/src-tauri/src/peers/links/mod.rs) now returns the approved display name and kind for a saved grant, connection and version flags per pairing, and a separate flag for pending cleanup. The [desktop tests](../../../apps/desktop/src-tauri/src/peers/links/tests.rs) check an approved connected desktop. The [file tests](../../../apps/desktop/src-tauri/src/peers/links/store/tests.rs) check the offline unconfirmed name on open and after failed and uncertain removal. A suspended grant never displays as connected. No pending review name, raw binding or peer key appears in the status response.
- I1 and I7. A [version warning](../../../packages/reverie-peer/src/link/profile.rs) requires the approved machine ID and kind and a different, syntactically valid app version. A mismatched identity or malformed version is a generic rejection. The optional feature uses the already resolved semver 1.0.28. Exact matching and the wire format stay unchanged. Both [desktop directions](../../../apps/desktop/src-tauri/src/peers/links/tests/versions.rs) rejected the link, displayed the warning only on the side that checked the differing version, omitted the supplied version text and cleared the warning on removal.
- The independent desktop reviewer checked the projection by inspection and noted that the desktop fixture changes only the advertised version. Both validators still run the current build. The [three-device fixture](../../../packages/device-link/src/pairing/node/tests/effects.rs) separately made both validators reject a version difference. The listener checked first and the caller learned only that it was offline. A compatible reconnect cleared the warning, kept the other peer online and left the saved revision unchanged. Closing the first peer left only the second connected. Neither test used two installed versions or established that a wire protocol mismatch can be diagnosed from a closed connection.

### WP5 Settings and invitation display

[Settings](../../../apps/desktop/web/components/settings/DevicesPanel.tsx) loads the direct panel only when a feature-enabled [desktop](../../../apps/desktop/src-tauri/src/peers.rs) advertises a running controller. The default snapshot omits that capability. There is no installed startup yet, so a normal build and a feature build without a controller still show the SSH panel. The web build produces a separate lazy UI chunk. The native command and QR dependency are behind the Cargo feature.

- I3, I4 and I7. [Add a device](../../../apps/desktop/web/components/settings/links/PairDialog.tsx) supports showing an invitation, pasting one, requesting review, comparing six digits including leading zeroes, confirming, declining and cancelling. The native [QR encoder](../../../apps/desktop/src-tauri/src/peers/links/qr.rs) returns a monochrome grid only in the explicit host response. The WebView paints it on a canvas. The copyable text is selectable and never copied automatically. Tests verify the quiet border, equality with the grid encoded from the response text and absence from status.
- A temporary macOS Core Image reader independently decoded two synthetic Base64URL-shaped strings of 160 and 683 characters. At six pixels per module, both the 61 by 61 grid and the 109 by 109 grid yielded the exact input. The reader used a local Swift test harness outside the workspace. Neither root Cargo tests nor the QR encoder require Swift. This was an in-memory grid check with synthetic strings, with no camera, native clipboard or real invitation.
- The [independent Astra review](device-links-wp5-panel-review.md) reproduced loss of the QR after an old status response and a missing cancellation when Settings closed during review. It also found redraws on unchanged revisions and an unrelated SSH status failure closing the direct panel. The [controller](../../../apps/desktop/web/components/settings/links/controller.ts) now honors revisions, expires the local display even when polling fails and cancels an abandoned request by its original operation. The node publishes state before answering host, vote and cancel. A separate capability flag survives a transient SSH poll failure. The reviewer reran all 16 focused [direct panel](../../../apps/desktop/web/store/deviceLink.test.ts) and [shared panel](../../../apps/desktop/web/store/peerDevices.test.ts) tests. All passed.
- I6 and I7. A temporary Vite fixture mounted the panel with simulated native responses. Isolated Chrome ran the same sequence in light and dark mode. Open, show invitation, Escape, paste, review, confirm, observe Online, request removal and confirm removal all passed. After Escape and again after approval, the dialog and canvas were absent and the synthetic markers were absent from visible text, local storage and session storage. One resource returned 404 in the temporary harness. No page exception or interaction failed. The shared Playwright instance was busy on the first attempt. The isolated run left it untouched. These checks do not cover WKWebView, browser caches or installed diagnostic archives.

### Check history for this batch

The first expanded effects test failed to compile because the assertion expected a printable pairing ID. The corrected test compares IDs without a debug formatter. The three-device test initially timed out because the fixture did not apply its version flag. It passed after the validator read that flag. Unfiltered offline Cargo metadata failed on an uncached Android-only dependency. Both macOS-filtered manifests passed. No Android build ran.

One feature run failed in the removal test after the remote side closed before a local write. The [fixture](../../../packages/device-link/src/pairing/tests/admission.rs) had required a successful write after confirmed removal. It now requires a committed removal and accepts an immediate Offline result or a queued write with no reply. Both peers must still fail admission and the validator count must stay zero. Sixteen individual repetitions and both root configurations passed afterward. This changes no runtime behavior.

The first frontend check failed formatting. Two static markup tests failed because server rendering read the initial empty store. They now receive the current snapshot. TypeScript then found an old navigation fixture without the capability field. These checks passed after correction. During concurrent notification work, the workspace failed with missing fields in persistence, then two bridge tests failed against an outdated tool list. The default repository check also failed formatting outside the device link files. The unrelated files were left to their author.

### Verification on macOS

| Check | Result |
| --- | --- |
| `cargo test --offline --locked` at the root | 534 passed, including device-link and both bridge snapshots. The wildcard bind was ignored. |
| `cargo test --locked --offline --features device-link/discovery,reverie-core/device-link-loopback -- --test-threads=2` | 572 passed, including 96 crate unit cases, two crate integration tests and seven compile-fail cases. Wildcard binding and live multicast were ignored. |
| Desktop Cargo tests through `node scripts/run-with-zig.mjs` | 175 unit tests and one integration test passed by default. With `--features device-link-loopback`, 190 unit tests and one integration test passed, including all 13 native link cases. Both runs ignored the installed Codex, cached speech and child-only terminal fixtures. |
| Zig-wrapped desktop Cargo check | Passed both by default and with `--features device-link` without the loopback feature. Duplicate framework search path warning in desktop test builds. |
| `npm run test:unit` | 652 passed across 42 files. |
| `npm run build:web`, scoped Biome and Rust formatting, device-link Clippy with all features, targets and warnings denied | Passed. The web build reported its existing chunk size warning. The public camera example compiled. |
| Locked dependency trees | The default core, peer and desktop trees exclude device-link and Iroh. The desktop QR dependency is absent by default. The root includes device-link without Ghostty or the native speech bridge. The feature desktop resolved Iroh 1.7.0 with tls-ring and tls-ring-ml-kem, Noq 1.7.0 with ring, ring-ml-kem, runtime-tokio and rustls, and no portmapper. No network capture ran. |
| `CARGO_NET_OFFLINE=true npm run check` | The full default rerun passed after the concurrent formatting and bridge test changes landed in the working tree. The feature checks above ran separately. |

No measurement changed a design decision. These checks extend I1 through I7 and I9 coverage without closing the full matrix. Only Gate A has passed. Gate B remains open for the combined I2 evidence, the stock discovery cache bound under I9, outstanding matrix cases and incomplete WP2 implementation review. The owner's direction to keep stock discovery does not waive the bound. WP5 is partial. The browser and native tests ran separately. The installed runtime, vault and launch secret, pushed WebView terminal frames, platform events, installed diagnostics and firewall trials remain outstanding. This batch did not run Windows, a real device pair or Gate C. SSH remains in place.

## Pushed desktop terminal and wake

2026-12-13, macOS, Apple Silicon. WP5 progress with disposable keys, temporary stores and synthetic terminal data. SSH stays the default. No installed identity, roster, Keychain or DPAPI access. The direct desktop runtime still starts only in tests. The [independent review](device-links-wp5-canvas-review.md) records four findings and their corrections.

### Application path

- [Desktop sessions](../../../packages/reverie-core/src/peer/link/sessions.rs) project the saved desktop name, connection state, scoped workspace and operation receipt. Navigation and read markers use the pairing ID. Commands still require the offered machine and connection. A new pairing cannot inherit an old selection. Phones do not appear as workspace owners.
- The [native bridge](../../../apps/desktop/src-tauri/src/peers/links/terminal.rs) checks the main window, viewer epoch and current offer before opening the exact run. It allows at most eight local canvases. Each holds one pushed frame until the WebView responds, one ordered action queue and at most one history read. A partial frame read survives an input or renewal. The WebView alone renews the six-second lease. There is no terminal poll. History uses the requested applied generation on a separate stream.
- The [WebView](../../../apps/desktop/web/services/peerTerminal.ts) bounds pending work to 64 actions and 128 KiB of UTF-8 including the active write. Only a painted full grid arms the canvas. A resize disarms input until the new grid paints. Suspension cancels the registry and the viewer epoch, including an attachment submitted before suspension but first polled afterward.
- The [macOS](../../../apps/desktop/src-tauri/src/window_visibility.rs) and [Windows](../../../apps/desktop/src-tauri/src/windows_visibility.rs) resume callbacks notify the node without waiting on it. The [scheduler](../../../packages/device-link/src/pairing/node/reconnect.rs) keeps one pending dial per peer and preserves the retry count. A wake does not revive a route invalidated by a network change. The [pairing dialog](../../../apps/desktop/web/components/settings/links/PairDialog.tsx) shows platform guidance before an invitation is requested.

### Checks and limits

| Scope | Result |
| --- | --- |
| I5, I9 | Five scheduler tests passed, including repeated wake before a dial, wake while it is pending, continued backoff after failure and wake after network invalidation. The fixture's saved revision stayed at 7. |
| I6, I10, I11 | All 12 [core terminal tests](../../../packages/reverie-core/src/peer/link/tests/terminal.rs) passed. The suspension test also checks an unpolled attachment. The owner received no second claim. |
| I6, I9, I10, I11 | All 15 desktop link tests passed with the loopback feature. Two temporary desktops paired over stock Iroh. The [screen fixture](../../../apps/desktop/src-tauri/src/peers/links/tests/sessions/screen.rs) rejected an unoffered run and pre-render input, held an acknowledgement across a paste and history read, resized from 80 to 90 columns, and checked the accepted text exactly. Reclaim, suspension, explicit release and removal all closed the view. A separate test closed an unpolled opening with no queued input. |
| Web | 666 Vitest cases across 43 files passed. TypeScript and scoped Biome passed. The [service tests](../../../apps/desktop/web/terminal/deviceLinkTerminal.test.ts) cover history during ingestion, the resize barrier, queued input after interruption, the UTF-8 cap, a clock gap, close while opening and terminal-only closure. The setting tests check both platform messages before any pairing call. |
| Browser | A temporary Vite fixture mounted the actual remote canvas in headless Chrome with a synthetic channel. The first screen was 104 by 22 with 100 history rows. The viewport changed before delivery. The client acknowledged generation 1, fetched history, resized to 96 by 24, acknowledged generation 2, fetched history and sent a key for generation 2. Graphics context loss before or after painting and a terminal-only end all released the lease. This did not exercise Tauri channel delivery. |
| Default repository | `CARGO_NET_OFFLINE=true npm run check` passed, including 534 root cases, 175 desktop unit cases and one desktop integration case. The wildcard bind, installed Codex, cached speech and child-only tests were skipped. Existing lint, chunk size and duplicate framework search path warnings remained. |
| Feature root | `cargo test --locked --offline --features device-link/discovery,reverie-core/device-link-loopback -- --test-threads=2` passed 572 cases before the wake addition. Wildcard and live multicast were ignored in this run. |
| Feature desktop | Zig-wrapped desktop Cargo tests with `--features device-link-loopback` passed 191 unit cases and one integration case with three skips. Zig-wrapped `cargo check --features device-link` passed without loopback. The final early-close and early-input regressions ran in the subsequent focused desktop suite. |

Failed development checks. The initial core check attempted to iterate a reference to an Arc slice. It passed after switching to the slice iterator. A concurrent change to desktop capabilities left two tests without role and touch. TypeScript passed after that fixture was updated in the workspace. Biome rejected the children prop in the new platform test, then passed with positional children. The first Chrome run and the instrumented rerun timed out waiting for paint after resize. The trace showed a generation 2 history request with no paint. Both the browser and the independent scroll case passed after fixing when the renderer resets.

## Process recovery and network changes

2026-12-13, macOS, Apple Silicon. WP5 remains in progress. These checks used temporary directories and disposable identities. The direct runtime still starts only in tests. [Independent recovery review](device-links-wp5-restart-review.md).

### File recovery

I3, I4 and I7. The [file fixture](../../../apps/desktop/src-tauri/src/peers/links/tests/restart.rs) exits before and immediately after each of the six pairing writes. The stages are host pending, joiner pending, host committed, joiner active, host active with confirmation and joiner confirmation. The writer exits directly, skipping application shutdown. The first 12 cases stop both nodes in the same process. A fresh process opens the actual [file store](../../../apps/desktop/src-tauri/src/peers/links/store.rs) using only the public fixture IDs.

- Empty and incomplete stores come up idle without loading an identity. Restart retires incomplete rows. A durable active row requires its original identity. The fixture source reports Missing exactly once and the grant stays unchanged.
- The [Unix fixture](../../../apps/desktop/src-tauri/src/peers/links/tests/restart/survivor.rs) repeats all 12 boundaries with a separate process for each desktop. An anonymous socket pair carries the invitation and comparison between the simulated users. The surviving process checks its final phase, saved status, confirmation and active grant count. The verifier checks both files, including revisions and matching attempt, pairing and digest where both sides retain rows.
- The first two-fixture run passed in 71.03 seconds. Following review, recovery itself runs in a child under the same 30-second deadline as the writer. The survivor now checks the exact phase. The test limits concurrent desktop pairs to three. This measures process exits around commits. Neither power loss nor interruption inside rename or sync was simulated. The Unix socket fixture did not run on Windows.

### Platform events and transport selection

I3, I5 and I14. The [observer](../../../apps/desktop/src-tauri/src/peers/links/network.rs) subscribes to System Configuration changes on macOS and network status changes on Windows. It holds only a notification handle. The [node](../../../packages/device-link/src/pairing/node/service.rs) handles a pending change through the same path as an explicit network change. It discards the old routes, cancels pairing and resets discovery. A wake alone still preserves retry state.

The Mac registration and removal test passed twice in one process. A [node test](../../../packages/device-link/src/pairing/node/tests.rs) delivered 64 synchronous signals. The old invitation closed, a new attempt stayed open and shutdown completed with the notifier still held. Calling the notifier after shutdown returned normally. No live network switch or OS sleep was forced.

The [desktop](../../../apps/desktop/src-tauri/src/peers.rs) now skips SSH restore and refuses SSH setup and reset if a direct controller is already installed. Without that controller the original path remains available. This selection was checked by source inspection and compilation. No installed controller was started.

### Integration checks

| Scope | Result |
| --- | --- |
| Crate | `cargo test --offline --locked -p device-link --all-features -- --include-ignored --test-threads=2` passed 100 unit cases, two integration cases and seven compile-fail examples. This includes live multicast and wildcard binding. Crate formatting and Clippy with warnings denied across all features and targets passed. |
| Root with features | `cargo test --offline --locked --features device-link/discovery,reverie-core/device-link-loopback -- --test-threads=2` passed 574 cases. The wildcard and live multicast tests ran only in the separate crate suite. |
| Default Rust | `CARGO_NET_OFFLINE=true npm run check:rust` passed 536 root tests, 175 desktop unit tests, one desktop integration test and the desktop check. The wildcard test was ignored in the root. The desktop skipped installed Codex, cached speech and a child-only fixture. |
| Desktop with features | The Zig-wrapped `device-link` check passed without loopback. The initial `device-link-loopback` suite passed 194 unit cases and one integration case before the Unix two-process addition. Desktop linking still warns about a duplicate framework search path. |
| Frontend | TypeScript, web build, scoped Biome and all 666 tests across 43 files passed. Eight [terminal client tests](../../../apps/desktop/web/terminal/deviceLinkTerminal.test.ts) ran with the Tauri JavaScript Channel class and mocked IPC. The synthetic browser and native tests remain separate. |
| Dependencies | Locked default core, peer and desktop trees exclude device-link, Iroh and Noq. The all-feature reusable crate tree excludes Reverie, Tauri and SQLite. The Windows feature tree shows stock Iroh 1.7.0 with tls-ring and tls-ring-ml-kem and Noq 1.7.0 with ring, ring-ml-kem, runtime-tokio and rustls. No portmapper appeared. |
| Windows | The observer module compiled in a temporary Windows-targeted Rust harness using windows 0.62.2. The Mac cross-check of the entire crate for x86_64-pc-windows-msvc failed building ring because the C compiler could not find the Windows SDK header assert.h. No native Windows run in this batch. |

The later `npm run check:frontend` and full `CARGO_NET_OFFLINE=true npm run check` failed during Biome formatting. The first failure was in the mobile configuration. The full run reported four errors. A separate diagnostic pass while the tree was changing listed five files across the mobile configuration, phone layout, viewer browsing, viewer navigation and peer session edits. These unrelated changes were left untouched. The separate passing build and test steps do not turn that run green.

The final Zig-wrapped desktop suite with `--features device-link-loopback -- --test-threads=2` passed 195 unit tests in 83.41 seconds and one integration test in 1.53 seconds. All 18 native device link cases passed, including the 24 process exit scenarios with the tightened phase assertions and separate recovery deadline. The same three desktop skips remained. A final repository lint pass still failed and also listed tablet layout. Scoped formatting and `git diff --check` passed.

### Gate status after this batch

Only Gate A has passed. No new measurement contradicted the design. The [stock discovery cache finding](#wp3-dependency-review-i9) still prevents demonstrating I9 with the named adapter. The owner's choice to keep using it for disposable work has not changed the invariant. Gate B also lacks the combined I2 evidence, remaining matrix cases and a complete WP2 implementation review. The targeted reviews above do not substitute for that review.

WP5 remains partial. The installed startup, identity and launch secret storage, end-to-end WebView delivery and real platform trials are outstanding. No real identity or device list, Keychain or DPAPI was used. Gate C has not run, including installed Mac and Windows pairing, actual network changes, update survival, captures and input latency comparisons. SSH remains the default. No cutover or SSH removal was attempted.

## Owner decision on the mDNS cache

2026-12-13. The owner explicitly approved keeping the stock mDNS library and documenting an exception to [I9](device-links-implementation.md#invariants). This resolves [WP3-2](device-links-wp3-review.md) by acceptance. It supersedes earlier entries that list the cache as a Gate B blocker.

The exception covers only the count of peer records held internally by `iroh-mdns-address-lookup` 0.6.1 and its `swarm-discovery` 0.6.6 dependency before the subscriber receives an event. Those caches can retain unknown devices and consume additional memory on a busy network. The [source finding](#wp3-dependency-review-i9) still applies. The browser restart limits lifetime and supplies no hard count bound. No code or dependency changed to resolve this finding.

The adapter must still filter to active peers before retaining candidates, cap the event queue at 16 and keep at most 16 routes per peer, including the successful route. Unverified hints still expire in 600 seconds. Discovery cannot create a grant or start pairing. All other budgets, admission rules and gate requirements remain in force. This decision does not dispose of the separate interface withdrawal finding.

## Gate B follow-up

2026-12-13, macOS, Apple Silicon. The [independent WP2 implementation review](device-links-wp2-implementation-review.md) is complete. The coordinator selected GPT-6.3 Astra in a fresh session. The reviewer inspected the implementation and tests and reproduced all 24 recovery cases. The older WP2 audit covered documentation alone. Results below come from the coordinator unless marked otherwise. All identities, stores and browser profiles were disposable.

### WP2 findings and corrections

| Case | New result |
| --- | --- |
| I1, I4 | The [registration test](../../../packages/device-link/src/driver/tests/refusal.rs) checks the ordinary link protocol in both directions with one known and one unknown ID. The [admission fixture](../../../packages/device-link/src/pairing/tests/admission.rs) exercised the original host as caller and listener with its pending, committed or removed record. Neither side received a link or called the preface validator. The [24 save cases](../../../packages/device-link/src/pairing/tests/interruptions/recovery.rs) now also check that a participant with no active grant owns no binding and has no queued candidate after restart. The registration test is a local policy check. |
| I1, I2, I5 | The [reconnect fixture](../../../packages/device-link/src/pairing/node/tests/effects.rs) passed for a current grant, stale generation, removal before restart and removal during validation. It checks review availability, attempt revisions, provider reads, enrollments, writes and delivery to both receivers. Only the current grant exchanged the control payload. Only the requested removal wrote during observation. This does not reproduce R5. |
| I3, I4 | Two full dial-only nodes joined the same invitation concurrently. One enrollment reached the receiver, one review and approval pair completed, and only the chosen peer obtained a grant and a link. The other node finished with no saved revision. The [wall clock test](../../../packages/device-link/src/pairing/tests/attempts.rs) held the Tokio clock fixed for 2.05 seconds across a two-second Unix deadline. The attempt expired, dropped its private material and allowed a fresh one. This models suspension without sleeping the OS. |
| I1, I4 | The [desktop validator test](../../../apps/desktop/src-tauri/src/peers/links/tests/enrollment.rs) used a new disposable identity with the local machine UUID, then another with the UUID of a paired desktop. Neither request reached owner review or changed the grant revision. Both existing link handles still reserved work. |
| I3, I7, I13, R6 | The [public invitation](../../../packages/device-link/src/pairing/node/mod.rs) now holds a weak reference to the original attempt. It gives a synchronous display callback a borrowed string and clears the temporary buffer on return. No application code runs under the attempt lock. [The retained-handle test](../../../packages/device-link/src/pairing/node/tests.rs) passed after claim, decline, cancellation, replacement, expiry, network change and shutdown. The [camera example](../../../packages/device-link/examples/camera.rs) paired, exchanged a picture, reconnected, exchanged another and removed both grants. The [wire document](device-links-wire.md#invitation) describes the lifetime. All 46 fixture rows still matched the independent calculation. |

The WP2 reviewer rechecked the invitation API, desktop handoff and new join, clock and UUID tests by inspection. No further correction was requested. The display handle cannot retract a copy a user has already made. A local UI still owns the text and QR returned by its explicit host command. The [panel](../../../apps/desktop/web/components/settings/links/controller.ts) clears those on claim, expiry or close. The [paste form](../../../apps/desktop/web/components/settings/links/PairDialog.tsx) clears the field on submit.

I7. The new [panel regression](../../../apps/desktop/web/store/deviceLink.test.ts) observed no Web Storage writes or IndexedDB opens through display, review, close and recreation. A temporary Playwright WebKit fixture also ran the real settings components with synthetic native replies and the same temporary persistent profile across three launches. It closed first while displaying the invitation, then while comparing a number. On both restarts the storage control value survived and the dialog stayed closed. Display, paste and number markers were absent from the storage snapshots, including IndexedDB, cookies, local and session storage, history state and URL. No installed WKWebView, platform backups or installed diagnostic archive was examined.

### WP3 multicast

I5 and I12. The [live subscription test](../../../packages/device-link/src/driver/discovery/live.rs) used two disposable publisher endpoints on one Mac, each with a private LAN and an overlay IPv4 address. Both subscribers were interested in both publisher IDs. Development and production each observed only the publisher in the matching namespace. Both saw two addresses. The development publisher withdrew the overlay address while production withdrew the LAN address. The subscribers observed the remaining singleton sets and then both addresses again. The focused run passed in 2.32 seconds. This was a change of published addresses. No operating system interface was disabled.

The [WP3-6 review](device-links-wp3-followup.md#address-withdrawal-follow-up) distinguishes the publisher's snapshot from the interface that received it. In a separate [route table test](../../../packages/device-link/src/pairing/tests/attempts.rs), the multicast set went from two addresses to LAN only, then overlay only, then empty. Exactly the supplied addresses survived in the multicast set each time. The verified route and manual hint stayed available. The [live browser test](../../../packages/device-link/src/pairing/node/tests.rs) also passed with no publishing peer. A fresh invitation restored the connection on the original pairing without changing the durable revision. This complements the simulated unavailable browser. No OS firewall rule was changed.

### Follow-up checks

- `cargo test --offline --locked -p device-link --all-features -- --include-ignored --test-threads=2` passed 106 unit tests, two integration tests and eight compile-fail examples. All four normally ignored cases ran here. The later address-set assertions and silent-browser test also passed together. Initial Clippy failed because a test variant repeated its enum name. Renaming it to PreviouslyRemoved fixed that failure. Formatting and all-target, all-feature Clippy with warnings denied passed.
- The Zig-wrapped desktop suite with `device-link-loopback` passed 196 unit cases and one integration case. The installed Codex, cached speech and child-only cases were ignored. The `device-link` check passed without loopback.
- Web tests passed 667 cases in 43 files. Scoped Biome, TypeScript and the web build passed. The repository-wide `CARGO_NET_OFFLINE=true npm run check` failed in Biome with one formatting error. A separate diagnostic run identified the mobile configuration. A subsequent pass also flagged a concurrent change in tablet layout. Neither file was modified for device links.
- `CARGO_NET_OFFLINE=true npm run check:rust` passed 541 default root tests, 175 desktop unit cases, one desktop integration case and the desktop check. The default root skipped the wildcard bind. The default desktop had the same three skips. The feature root run passed 579 cases with `--features device-link/discovery,reverie-core/device-link-loopback`. It started before the additional silent-browser test and skipped three live cases. All of those ran in the separate crate suite.

### Current disposition

The stock cache count exception is accepted. The independent WP2 implementation review is recorded. R6 has a documented display lifetime, retained-handle regression tests and follow-up inspection. No wire bytes changed. Gate B remains open.

- R5 and I2 lack a single combined observation of early data, a queued stream and all application effects for current, stale and removed grants. The production listener withheld a second stream in the prior test. Separate reconnect and delivery checks cannot stand in for that observation.
- WP3-6 remains open against the recorded per-interface requirement. The current stock API reports the advertised set per device. Accepting that granularity would change the design. No such change is included in the cache exception.
- This batch did not run native Windows, a physical sleep and network switch, a full installed diagnostics or backup check, a packet capture or a fuzz campaign. The repository-wide check remains failed. Installed startup and the Gate C trial have not begun. SSH stays the default. No real identity, device list or platform credential store was used.

## Discovery decision and admission evidence

2026-12-13. The owner delegated the choice of discovery granularity. I kept the stock adapter and updated [the discovery rule](device-links.md#finding-a-paired-device) to use each known device's advertised address set in its application and release channel. This resolves WP3-6. It is separate from the [I9 cache exception](#owner-decision-on-the-mdns-cache).

A laptop can withdraw one published address and keep another. A sighting cannot grant access. An independently verified route survives a partial advertisement. A local network change invalidates old candidates and prompts a fresh browse. If advertisements arrive over multiple interfaces, their order can delay rediscovery of an omitted address. The subscriber cannot count which interfaces received them. The [live and table checks](#wp3-multicast) cover the behavior we use. No change to trust, route budgets, transport dependencies or the wire format.

### What remains for I2

The [fresh review](device-links-wp2-implementation-review.md#r5-follow-up) separates the queue model permitted by [R5](device-links-protocol-review.md#r5-medium-early-stream-evidence-does-not-cover-the-required-sequence) from the transport measurement.

- The [pairing test](../../../packages/device-link/src/pairing/tests/admission.rs) now counts identity reads and attempt revisions. The only identity read was at startup. The open attempt stayed unchanged. There was no review, application callback or trust write. The stock listener withheld credit for the second client stream during the 50 ms observation.
- The [reconnect test](../../../packages/device-link/src/pairing/node/tests/effects.rs) queues synthetic records in memory before connecting in both directions. For the current grant, the production opener check processed 101 records in each direction after validation. These were a fixed old opener, each possible partial prefix and each reassembled opener. None reached a handler. Fresh control and projection streams both delivered their payloads. A stale generation, prior removal and removal during validation delivered no link to either receiver. Only the explicit removal wrote to the store. The identity, enrollment and prompt counters stayed unchanged. The model sends no queued bytes over the network.
- Still missing is a transport observation of early control data on a resuming **link** for current, stale and removed grants, with the same effect counters. Pairing and ordinary reconnects passed separately. Neither establishes this result. Gate B stays open. No change to I2, the wire format or the listener's stream limits.

### WP5 desktop commands and shutdown

Two Tauri mock windows in separate apps used the real [command handlers](../../../apps/desktop/src-tauri/src/peers/links/tests/sessions/ipc.rs), temporary SQLite workspaces, temporary grant files and disposable loopback nodes. The test checks SSH selection before controller registration and direct selection afterwards. A secondary window cannot host. The main windows cancel and reopen pairing, compare the number and approve. Both see the other's project. A topic created through peer_command appears with the matching receipt and topic ID. Removal clears the device and the next command fails. Status queries omit invitation and comparison fields.

Two failed runs informed the implementation. The first mock callback had the wrong argument count for Tauri 2.12.7 and failed to compile. The corrected callback passed. The expanded run reached removal and then timed out waiting for window teardown to stop the node. The [shared shutdown method](../../../packages/device-link/src/pairing/node/mod.rs) now keeps the service join handle until it finishes and caches its result. A cancelled waiter leaves the join handle available. The [I14 test](../../../packages/device-link/src/pairing/node/tests.rs) cancels one waiter while a validator is blocked, then checks that both remaining callers get the same result. Explicit shutdown passed in the focused desktop test.

The [independent desktop exit review](device-links-wp5-native-review.md#desktop-exit-follow-up) found that a closed registry could hide a failed session worker. The corrected exit hook requires explicit completion within eight seconds. A timeout or cleanup failure leaves the shutdown marker armed. The test that aborts the service now observes a cleanup error. When one desktop exits with a live workspace, the other sees the device go offline and its workspace disappear. Both tests invoke the shutdown hook directly. They do not run the installed OS exit event or inspect a real marker.

### Verification and next milestone

On macOS with disposable identities and no platform credential access, 2026-12-13.

| Check | Result |
| --- | --- |
| Stock device-link with all features and normally ignored tests included | 116 passed. All-target, all-feature Clippy with warnings denied and crate formatting passed. |
| Default Rust via npm run check:rust | 541 root tests and 176 desktop tests passed. Four skips across both runs. The desktop check passed. |
| Root with discovery and core loopback enabled | 579 passed, four ignored. All four ran in the separate crate suite. |
| Desktop loopback | 198 passed, three ignored before the final session acknowledgement change. After that correction all seven session tests passed, including the three IPC cases. The desktop check with device-link and no loopback passed. The linker still warned about a duplicate framework search path. |
| Wire vectors | All 46 fixture rows verified. |
| Repository-wide npm run check | Failed at Biome. A diagnostic pass identified formatting in apps/mobile/src-tauri/tauri.conf.json and apps/desktop/web/components/viewer/TabletLayout.tsx. Neither file was changed for this work. |

Gate A has passed. Gate B remains open for [I2](#what-remains-for-i2). Neither discovery decision needs further owner input. The independent checks found no new conflict with the design. WP5 is partial. Installed identity and launch secret storage, real device list startup and the installed desktop trial still require Gate B. Gate C has not run. SSH remains the default. WP6 requires explicit approval after Gate C.

### WP5 terminal commands and scrollback

2026-12-13 on macOS. The [desktop terminal IPC test](../../../apps/desktop/src-tauri/src/peers/links/tests/sessions/ipc/terminal.rs) paired two disposable desktops and used the offered run from the workspace snapshot. Tauri decoded the open, action and history requests. Its channel delivered five ordered binary messages to the test interceptor, including the end marker. The owner received input and paste in order. Resize changed the grid from 80 to 90 columns. Only the new generation could read history. Removing the device while a frame awaited display released the host view. Renewal, history and reopening with the old target then failed as expected.

The [independent review](device-links-wp5-canvas-review.md#terminal-ipc-and-scrollback-ordering) identified a race between a display acknowledgement and the first history request on a different stream. The [owner](../../../packages/reverie-core/src/peer/link/terminal.rs) now waits for the matching acknowledgement without retaining the terminal or renewing control. The immediate post-resize read stayed in the IPC test. A deterministic test forces the opposite arrival order and checks that replacement, resize and closure cannot satisfy an old request.

I6, I10 and I11 have additional passing coverage. All 13 focused core tests, eight native desktop session tests and 17 frontend tests passed. The desktop check with device-link and no loopback passed. Targeted Rust formatting and git diff --check passed. Repository Biome still failed on the mobile configuration and tablet layout. The mock windows intercept delivery before JavaScript, and the terminal host is synthetic. No installed WebView, real PTY, Windows run or latency measurement is claimed here. This work does not change SSH selection or the gate determination.

## I2 assessment and Gate B determination

2026-12-13, macOS, Apple Silicon, Rust and Cargo 1.97.1. Stock Iroh and Noq 1.7.0, rustls 0.23.49, Tokio 1.54.2, public APIs only. This is an independent assessment of [I2](device-links-implementation.md#invariants) and [R5](device-links-protocol-review.md#r5-medium-early-stream-evidence-does-not-cover-the-required-sequence) by a fresh agent, Claude Fable 5.2, that took no part in the implementation. Every identity was disposable and every store was in memory. All traffic used loopback. No Keychain, DPAPI or device list was touched. No product code, wire byte, invariant or gate wording changed. SSH remains the default. This entry supersedes [What remains for I2](#what-remains-for-i2).

### Was the earlier evidence enough

No. The earlier record named one gap. Measurement found two more.

1. **No early data on the link protocol.** As already recorded, the only ticket-capable case used the pairing protocol.
2. **The pairing ticket case never delivered early data.** The driver allows each source two first packets a second with a burst of four. The fixture's earlier connections drained that bucket, so the listener ignored the validated first packet of the resumed handshake. The client's probe timeout fired at 1.00 s and the handshake finished at 1.01 s. The client still reported early data accepted. It also counted three lost packets and sent the stream frame again after the handshake. The listener read those bytes as ordinary data on a completed connection. The old assertions held. The claim that early bytes reached the control stream did not. With the bucket full, the same resumption finished before the 50 ms credit check ended, with no lost packet and no later stream frame.
3. **A listener can queue a stream toward the dialer.** R5 allows a model only where native credit prevents the case. Credit prevents a second stream from the dialer. It does not prevent the listener's first. The dialer's own transport grants one, and only the [in-memory model](../../../packages/device-link/src/pairing/streams/queued.rs) had covered that direction.

### What was added

All of it is test code. The crate's only change outside the test modules is a `#[cfg(test)]` method that lets a test peer open its one permitted stream before admission.

- The [ticket-capable peer](../../../packages/device-link/src/driver/early.rs) can now hold a saved device's own key and dial either protocol. It waits 2.2 s for a full burst before resuming. It reports whether the listener accepted early data, the packets it lost, the credit given to a second stream and every byte the listener wrote back. It asks for the second stream in early mode and keeps asking until 50 ms after the handshake.
- The peer counts the stream frames it sent before any handshake bytes arrived from the listener. Until then it holds only early keys. A resumption counts as early delivery only if the listener accepted early data, the client lost no packet and it sent no stream frame after that point. Every ticket test requires this. The pairing test's other assertions are unchanged.
- [Two engine tests](../../../packages/device-link/src/pairing/tests/early.rs) and [one public node test](../../../packages/device-link/src/pairing/node/tests/effects.rs) cover the link protocol. All run the normal listener settings and the real admission path.

### Results

**Early control data on a resumed link.** `i2_ticket_client_early_link_control_has_zero_effects_for_every_grant_state` pairs a dial-only camera with an accept-only receiver, then takes the camera offline. A peer with the camera's key makes one ordinary link connection, receives the listener's challenge and a ticket, and closes. It then resumes in early mode and queues a whole admission conversation before the listener can have issued a challenge: a greeting naming the pairing ID the ticket dates from, an answer, the preface the camera's binding would accept, an acceptance and an admission value. The answer, acceptance and value are arbitrary bytes. The receiver has an open pairing attempt throughout.

| Grant at the receiver | What the receiver did | Bytes written back |
| --- | --- | --- |
| Current | `admit` failed with Authentication at the freshness answer | At most its own new 49-byte challenge. It differed from the first connection's. |
| Same key, newer pairing ID, old ID retired | `admit` failed with Authentication at the greeting | None |
| Removed before the resumption | The driver refused the key after TLS. No candidate reached pairing. | None |
| Removed after the early bytes arrived | `admit` failed with UnknownPeer before reading the stream | None |

In all four cases the early delivery check passed and no second stream was granted. Where the listener held the connection, the request was still waiting 50 ms after the handshake. The receiver's counters matched their baseline exactly: one identity read, taken at bind, no enrollment call, no preface validator call, no trust write other than the one requested removal, and an open attempt with the same revision and no review. No link was produced. In the current case the camera then came back on an ordinary connection. It was admitted, a control stream carried a payload and the preface validator count moved from zero to one.

The newer pairing ID is a list written directly to the store, with the old ID in the retired set. A second ceremony would leave the same list. It would also need the camera online beside a second endpoint that holds its key.

**The same case at the public boundary.** `i2_ticket_client_early_link_control_reaches_no_application_boundary` uses the public node as the listener, so its own service dispatches the connection. It covers a current grant, a greeting that states a different generation and a grant removed before the resumption. The early delivery check passed each time. The waiting link receiver got nothing. Identity reads, enrollments, preface validations, store writes, the attempt revision and review availability all stayed at their baselines. The open attempt was still the one on display. In the current case the relaunched camera then connected through a route refresh and exchanged a control payload, and the preface count rose by one. Removal after the early bytes arrive has no pause point at this level. The engine test covers it.

**A stream queued before the preface.** `i2_i10_stream_queued_before_the_preface_is_refused_when_read_after_acceptance` first records a genuine projection opener and shows those 51 bytes opening a stream on one admitted connection. On the next connection the listener opens a stream before any preface and writes the recorded opener there, complete. Native credit allowed it. Both sides then run normal admission and succeed. The dialer's first `accept` reads that queued stream whole and fails with Authentication. It delivers no channel. The dialer's preface validator ran once, for admission. Its store and identity counters did not move. A fresh projection stream on the same link then opened and carried a payload.

### Would the tests notice a broken defense

Each change below was made in a temporary copy of the crate and never in the working tree.

| Change | Failing test |
| --- | --- |
| Control messages accepted without verification | Both engine ticket tests. The link case was admitted. |
| Freshness answer accepted without verification | Both engine ticket tests |
| Stated pairing ID not compared | Link ticket test, newer ID case |
| Registration not checked after TLS | Link ticket test, removed before resumption |
| Opener value not verified | Queued stream test. The recorded opener was accepted. |
| No wait for the rate limit | Both engine ticket tests, at the early delivery check |
| Frames written 2 ms or 15 ms after entering early mode | Both engine ticket tests, at the early delivery check |

The public node test was added after these runs and was not mutated.

### Second reader

A fresh Claude agent reviewed the new tests without my conclusions. This is not the GPT-6.3 Astra review that the [reporting checklist](device-links-implementation.md#reporting) names. I could not start that reviewer from this session.

It reproduced the three engine tests. In a scratch copy with an instrumented Noq listener it saw the queued stream frame arrive in a 0-RTT packet while the handshake was still in progress, for the pairing case and two link cases. It also found a defect in my first early delivery check. That version sampled the frame count after the handshake, so frames written late and sent as ordinary data still passed. The current check counts only frames sent before any handshake bytes arrive. I confirmed the correction with the delayed write row above. The reader did not see the corrected check or the public node test.

### Checks

| Check | Result |
| --- | --- |
| `cargo test --offline --locked -p device-link --all-features -- --include-ignored --test-threads=2` | 109 unit, two integration and eight compile-fail tests passed. None ignored. The wildcard bind and live multicast cases ran. |
| The four ticket and queued stream tests, repeated | Five of five runs passed on the final code. Earlier versions of the three engine tests passed 18 further runs. |
| `cargo clippy --offline --locked -p device-link --all-features --all-targets -- -D warnings` and `cargo fmt -p device-link -- --check` | Passed |
| `cargo test --offline --locked` at the root | 544 passed. The wildcard bind was ignored. |
| `cargo test --locked --offline --features device-link/discovery,reverie-core/device-link-loopback -- --test-threads=2` | 582 passed, four ignored. All four ran in the crate suite above. |
| `CARGO_NET_OFFLINE=true npm run check:rust` | Passed before the public node test was added: 543 root tests, 175 desktop unit tests, one desktop integration test and the desktop check. Four existing skips. The desktop builds none of the crate's test code. |
| `python3 -I -B spikes/device-link-probe/check_wire_v2.py` | All 46 fixture rows verified |
| `npm run lint` | Failed with two Biome formatting errors, in `apps/mobile/src-tauri/tauri.conf.json` and `apps/desktop/web/components/viewer/TabletLayout.tsx`. Neither belongs to this work and neither was changed. The repository-wide `npm run check` therefore still fails at its first step. |

No test failed during this work. I did not run the feature-enabled desktop suite, a frontend build or anything on Windows.

### Still unproven for I2

- Vault and prompt counts are a counting identity source, review availability and the attempt revision in disposable fixtures. No installed vault or UI ran. Both need Gate B first.
- Early delivery is inferred at the client from the accepted status and its own packet counters. The stock listener exposes no verdict. When the driver refuses a removed key it closes at once, so that case has the shortest observation.
- The queued answer, acceptance and admission value were arbitrary bytes. No test replays a recorded genuine transcript. The exporter differs on every connection, so a recorded answer fails the same comparison. That is source reading.
- No test replays a captured early flight from a host that lacks the key. The driver hands pairing a connection only after the full handshake. That is source reading.
- No early bytes were sent on a second dialer stream, because the stock client honors the listener's stream credit. A client that ignores credit is left to Noq's own limit. If such a stream existed, the first read would still need the current admission value, which the model covers.
- An opener split across native writes is covered by the model and the frame reader's own tests. The transport test queues a complete opener in one direction under a current grant.
- These ran on one Mac. No Windows run, packet capture or fuzz campaign.

### Gate B determination

I2 is satisfied for everything a disposable fixture can observe. R5 is closed by this entry. Early control data reached the stock listener in early packets on both protocols and caused no effect for current, stale and removed grants. A stream queued before the preface was refused when read after acceptance. The public node delivered nothing to its application.

Gate B can close. I found no missing evidence.

| Gate B item | Status | Basis |
| --- | --- | --- |
| WP1 to WP3 green | Met on macOS | The runs above. Native Windows results exist only for the WP1 and WP2 milestones. |
| Wire document and vectors independently reviewed | Met | The [v1 review](device-links-protocol-review.md) and [v2 review](device-links-pairing-v2-review.md). All 46 rows recomputed today. No wire byte changed in this work. |
| Findings closed or accepted in writing | Met | R1 to R4 and R6 were corrected and rechecked in the linked reviews. R5 is closed here. The owner accepted the [I9 cache exception](#owner-decision-on-the-mdns-cache) and delegated the [discovery decision](#discovery-decision-and-admission-evidence). I relied on the record for everything except R5. |
| The evidence file lists what is unproven | Met | The list above and the limits recorded with each earlier entry |

The repository-wide check is not green because of the two formatting errors above. They sit outside WP1 to WP3 and do not bear on this gate.

Closing Gate B permits loading a real identity and writing a real trust list. No such code was enabled or run here. WP5 is still partial and its installed checks remain. Gate C has not run. WP6 has not started and needs the owner's explicit approval after Gate C. SSH remains the default.

### Gate B closed

2026-12-13. The implementation owner records Gate B as passed on the evidence above. The independent verifier supplied the missing I2 measurements, repeat runs and sensitivity checks and closed R5. Those runs supersede the earlier pairing-only measurement and the statements that I2 remained open. I checked the result against the four Gate B criteria and the previous review dispositions. I did not repeat the independent transport experiments. The I9 exception remains limited to the upstream cache. The installed checks, Windows trial and repository formatting failure remain open under WP5 and Gate C. No SSH cutover is authorized.

## WP5 installed desktop trial

2026-12-13. Gate B was closed first. The installed apps used a dedicated development identifier and independent workspaces. Production data and existing SSH credentials were left alone. Both debug builds used bundled web assets, the normal content security policy, the automation bridge and stock Iroh and Noq 1.7.0. The macOS build used an ad hoc signature. The Windows build used an unsigned per-user x64 NSIS package. Both used the same application version. No mobile or sister application was built.

The feature now selects the installed coordinator before looking up credentials. On a fresh installation, a local pairing action provisions separate device identity and launch items. Saved files require the original identity. The private driver derives the public ID. A single file owner controls journal replay and writes. The desktop binds the workspace and terminal services to the paired node. The [independent review and fixes](device-links-wp5-native-review.md#installed-startup-and-recovery) cover startup, shutdown and missing-key recovery.

### Installed results

| Check | Observation |
| --- | --- |
| Pair and remove | One desktop hosted and the other pasted the invitation. Both displayed the same six digits before either approval. Both showed Online without an unfinished warning. Removing the pairing made the other side report Offline. The remaining local record was removed separately. |
| Reverse direction and firewall | Blocking inbound traffic prevented pairing. With traffic allowed, both sides could verify the same number and connect. The trial restored the firewall settings and checked them again after replacement. The macOS prompt remains unverified. |
| Restart and storage | After a normal Quit on the host, the viewer reported Offline. Reopening the same installed app reconnected both sides without pairing again. macOS used Keychain and Windows used DPAPI. No signed Mac upgrade was tested. |
| Terminal in both directions | Each owner ran a native CLI stand-in in a real PTY or ConPTY. The other WebView opened the remote canvas and typed a numbered line. Each child recorded the input. Selecting the session locally closed the viewer, local input worked and switching away allowed explicit remote retry and another acknowledged line. |
| Live removal | Removed the attached viewer on the host. The remote input disappeared and retry could not reopen it. The same child PID acknowledged new local input after removal. |
| Interruption and in-place replacement | With a viewer attached, the trial interrupted the host desktop process and replaced the installed build through NSIS. The installer returned zero. The executable changed. A raw comparison to the build output differed at exactly the three bundle marker bytes, UNK to NSS. A first relaunch failed and left a stale manifest. A new log destination and a new process restored the UI. The viewer reconnected without pairing. The original child acknowledged new input. Input attempted while disconnected never appeared in the child's acknowledgements. This covered a same-version replacement. The signed updater and mixed versions were outside this run. |
| Agent messages | Two fresh stand-ins launched the installed MCP helpers through normal CLI configuration. Each found exactly one paired agent. In both directions send returned pending, the destination inbox was empty before local approval, then exactly one request arrived. The destination replied and the sender received one response. Both trial databases held the first request and response in order. The second trial used new agents and reversed the initiator. |

An extra fixture assertion expected a remote reply to contain the original machine's message ID and failed. The existing paired exchange carries the body and channel. Each side assigns its own local message IDs. The responder marked its own incoming message delivered. Read-only counts in the two trial workspaces confirmed the exact response body and order. The second run checked the body at the receiving helper. No wire change was made.

### Startup failures and checks

- The default Keychain was unavailable in a temporary home (OSStatus -25307). A dedicated app identity allowed an isolated retest with Keychain access. The installed CSP refused the bridge evaluator. The UI trial used visible controls and keyboard input.
- Headless launch failed with an invalid WebView2 window handle. Overriding the user profile also disrupted data path lookup. Interactive launch with an isolated app identifier worked.
- macOS passed the root default and default desktop checks through npm run check:rust. The first feature desktop run passed 205 unit tests and one integration test. After the review fixes the full loopback desktop suite passed 210 unit tests and one integration test, with three ignored fixtures. The crate passed 105 unit, two integration and eight documentation tests with four ignored, plus all-feature Clippy with warnings denied and formatting. An earlier narrow trust filter selected zero tests. It supplies no evidence.
- Windows passed 26 core and six peer link tests with loopback enabled. The initial filter without loopback selected only one core test and zero peer tests. The Windows feature desktop passed 30 focused tests, then 33 link and vault tests with the new IPC case and DPAPI checks. These are focused Windows runs.
- Frontend type checking, bundled web build and 669 tests passed after the recovery message fix. Repository npm run check failed at Biome on the mobile Tauri configuration and tablet layout. Neither file was changed for this work.
- New or strengthened checks exercise I1, I4, I6, I7 and I14 together with the existing desktop suite. Installed terminal trials add I6, I10 and I11 evidence. They do not certify every failure case of those invariants. Gate C remains open. SSH remains the default.

### Installed input to echo under load

Each trial used the same viewer and owner roles, a Windows PTY and the same Rust CLI stand-in. The SSH comparison used the development relay. Both trials used separate disposable credentials.

In a scratch build of each viewer, the remote terminal recorded WebView time on Enter. The child printed a numbered reply only after reading the line. The viewer stopped its timer at the first paint callback for a frame batch containing the matching reply. Looking for the child’s marker excludes local PTY echo. The script polled the sample after the callback. No terminal content was recorded in the samples. The temporary SSH form used an input event for the automated destination entry. The renderer, wire, transport and polling intervals were unchanged. No measurement code shipped.

Each fixture produced four lines of 60 payload characters plus a counter and label every 40 ms after its first input. The run order was SSH, direct, direct, SSH, SSH, direct. Each group sent 55 lines and discarded five warm-ups. The first SSH group ran before the second generator started. Both generated background output for the rest of the comparison. Both children acknowledged all 165 inputs. Nearest rank in milliseconds, first value p50 and second value p95.

| Viewer | Group 1 | Group 2 | Group 3 | Pooled, 150 replies |
| --- | --- | --- | --- | --- |
| Direct | 52 / 161 | 73 / 188 | 97 / 179 | 73 / 179 |
| SSH | 141 / 209 | 148 / 255 | 157 / 300 | 148 / 277 |

This measured the full development app through the renderer callback. It excludes display scanout and hardware keyboard latency. Other compiler jobs ran on the Mac, the route was not captured, and the results do not predict production or WAN latency. Both pairings were removed from both benchmark apps afterward.

### Cutover checklist after the installed trial

- Observed pairing, terminal input and reclaim both ways. Verified interruption, live removal, rejection on retry, destination consent and replies with either machine initiating. The same-version Windows installer replaced the desktop while preserving the pairing and child. The only three changed bytes in the comparison with the unpackaged executable were Tauri’s NSIS bundle type marker.
- A failed pairing with inbound traffic blocked led to a Settings message that suggests changing the invitation direction only after checking both lists. This offers a recovery path without changing the firewall.
- Physical sleep, wake, lock and interface changes remain unverified. No process-scoped packet capture ran. No macOS update prompt or Apple signing continuity test ran. Record the real firewall prompt behavior on fresh installs as well as the policy observations above.
- Both top-level check commands failed at the same two formatting errors. The separate feature-enabled root test run passed 583 tests with four ignored. No cutover decision follows from individual green checks. Gate C is open. WP6 requires the owner's separate approval after Gate C.

### Installed follow-up

2026-12-13. The [independent milestone review](device-links-wp5-native-review.md#installed-milestone-review) found that the first Windows replacement did not change versions. A second trial upgraded a Windows viewer while a remote child stayed live. The Windows scratch copy built a separate 0.8.1 installer from the same source with the application manifests advanced together. The checked-in version stayed at 0.8.0.

1. The original process acknowledged local and remote input. Running the new NSIS installer against the open viewer returned 2. The viewer stayed on 0.8.0 and the same process acknowledged another line. This matches the [Windows policy for in-use files](windows-release.md).
2. After stopping only the trial viewer, the same installer returned zero and Windows reported 0.8.1. The relaunch script initially entered the trial directory twice and failed before starting the app. Running just the launch step succeeded. Both Devices panels showed the different-versions message and retained Remove. No remote input was displayed. This checks the installed version message. The UI cannot prove which native handlers ran.
3. Restoring the 0.8.0 trial installer returned zero. Both sides showed Online without another pairing. The viewer reopened the remote terminal. The same child acknowledged a fresh line and exited on request. The firewall settings were unchanged after both replacements. This covers recovery when versions match again. It does not exercise a coordinated signed upgrade.

The owner waived physical sleep, wake, lock and network switching on both machines for this cutover. None ran. The Mac now also listens for a lock with the display awake. A distributed notification can only release control. A private notification center test checked that lock invokes the callback, unlock does nothing and removing the observer stops delivery. A separate registration and removal on the real distributed center succeeded. Neither proves delivery during a physical lock.

The owner is the default maintainer for upstream notices. The [advisory workflow](../../../.github/workflows/rust-advisories.yml) checks both committed lockfiles against published [RustSec advisories](https://github.com/rustsec/rustsec/blob/main/cargo-audit/README.md) daily, on main pushes and on pull requests. The advisory workflow and [ci.yml](../../../.github/workflows/ci.yml) parsed. A simulated failure on the first lockfile still ran the second check and returned failure. No hosted workflow ran.

After the review fixes, the separate default and direct Rust check scripts passed. The Mac desktop suite with the lock observer passed 211 unit tests and one integration test, with three ignored fixtures. Frontend tests passed 670 cases. The owner authorized formatting just the tablet layout and mobile Tauri configuration. Biome formatted those two files. No mobile build ran.

### Mac update and cleanup

**Failed unattended Keychain access.** A fresh ad hoc signature replaced the trial Mac bundle at the same path with bundle version 0.8.1. The underlying Rust packages stayed at 0.8.0. This measured credential access across a signature change. Windows exercised the protocol version change separately. The Mac scratch build used the normal vault with Keychain interaction disabled in that process and limited the lookup to trial services. A first build failed to resolve the workspace through a temporary symlink. Absolute package paths fixed it. The replacement passed code signature verification.

The lookup returned errSecAuthFailed (-25293) at startup and again on Try again. Settings reported a key access error and offered no reset. The trial neither requested a password nor replaced the identity. Returning the original bundle to the same path restored Online on both computers without pairing. This does not establish what a signed update will do, or which interactive prompt a user would see.

Afterward both trial lists were cleared through Remove device and both trial applications closed. The final check confirmed restoration of the firewall settings. Trial credentials were left in their development namespaces.

The owner moved the traffic capture and fresh firewall dialogs to the [pre-release checklist](device-links-implementation.md#before-release). Neither ran. The final Mac feature tree still matches the [earlier desktop versions](#wp5-installed-desktop-trial) of Iroh and Noq, without portmapper. Default desktop dependencies excluded device-link, Iroh and Noq. The root workspace included the new crate without Swift, FluidAudio, Ghostty or Zig. The reusable crate's all-feature normal tree excluded Reverie, Tauri and SQLite. Dependency checks cannot establish packet destinations.

### WP5 completion and Gate C

2026-12-13. WP5 is complete. Both full checks ran to completion on the Mac after the two approved formatting fixes. The earlier failures stand in the record. The final commands used Cargo offline mode with dependencies already cached.

| Command | Root Rust | Desktop Rust including session host | Result |
| --- | --- | --- | --- |
| `npm run check` | 544 passed, 1 ignored | 176 passed, 3 ignored | Passed |
| `npm run check:device-link` | 583 passed, 4 ignored | 212 passed, 3 ignored | Passed |
| `npm run test:unit` | | | 670 passed in 43 files |

Both full runs included lint, type checking, web build and desktop compilation. Biome reported 73 warnings. The web chunk size and duplicate macOS rpath warnings remain. Both Rust runs contained passing tests named for every invariant from I1 through I14. The [I9 exception](#owner-decision-on-the-mdns-cache) still applies. Test names do not certify every platform observation in the matrix.

Gate C closed for development under the [owner-adjusted scope](device-links-implementation.md#wp5-desktop-integration). All retained items ran. The [installed results](#installed-results) cover both pairing and control directions, reclaim, interruption, replacement, live removal and two-way messaging with approval. The [version trial](#installed-follow-up) verified recovery with the original pairing and child. [Input to echo](#installed-input-to-echo-under-load) measured 73 ms median and 179 ms p95 for direct links, versus 148 ms and 277 ms for SSH. The [independent reviewer](device-links-wp5-native-review.md#installed-milestone-review) rechecked the source changes. The coordinator ran the checks and trials.

The original physical and capture matrix did not run in full. The [Mac ad hoc Keychain check](#mac-update-and-cleanup) failed and remains a release issue. The owner deferred packet capture and first-run firewall dialogs and waived physical transitions for cutover. See the [pre-release checklist](device-links-implementation.md#before-release). This decision does not authorize release or SSH removal. SSH was still the default at the WP5 boundary.

## WP6 desktop cutover

2026-12-14. After Gate C, the owner authorized WP6. The desktop and both runtime crates now use direct links unconditionally. The transport feature, SSH client, Noise channel, local relay endpoint, relay binary, old roster reader, polling commands and SSH pairing form are gone. The test-only loopback feature remains. Existing SSH credentials and saved device files stay untouched. Users of the previous SSH development build must pair again.

The [independent review](device-links-wp6-review.md) covered the native and web contract and the packaging changes. The [manual Mac replacement caveat](../packaging-and-distribution.md#test-two-installed-dev-builds) applies to unreleased builds that required four helpers.

### Installed cutover checks

- Mac staging removed the cached relay. The ad hoc debug app passed the [signature and architecture checks](../../../scripts/verify-macos-bundle.sh) with the desktop and three agent helpers. The archive test accepted the configured payload and rejected each missing helper.
- The first Windows installer exercise used the new NSIS hooks with an earlier scratch desktop binary. A read lock on the previous trial relay caused exit 2 with all six hashes unchanged. With the lock released, setup returned zero, removed the old relay and left the other five files. The second installer used the actual cutover build. Setup returned zero, replaced the desktop and left no relay. All three installed helper hashes matched the build.
- Both desktop builds used bundled web assets, the development trial identifier and debug automation. Neither selected a transport feature. The signing change required a fresh test workspace on macOS. The trial restored the earlier workspace afterward. Windows used the upgraded build.
- Both sides approved matching numbers and connected. Each viewer sent input to a live CLI stand-in. Each owner reclaimed control and verified that the same child accepted fresh input. One fixture initially selected the wrong tab and passed after correction. Both viewers released input on takeover. Both children exited on request, both pairings were removed and both trial desktops closed. The firewall settings remained unchanged.
- Reverse invitation hosting, messaging, interruption and the latency comparison remain [WP5 measurements](#wp5-installed-desktop-trial). No signed release, production installation, physical transitions, network capture or first-run firewall prompt test ran in WP6.

### Checks and corrections

The first native compile caught a missing shared device snapshot type during removal of the old worker. The shared snapshot was restored without its SSH pairing field. The first browser fixture run needed independent storage setup. The first Windows workspace tree check failed offline on uncached zerocopy 0.8.49. It passed after Cargo fetched the locked dependency. An initial runner wrapper had a shell syntax error before the Windows tests started.

The first Mac default run failed in I6 after dropping the store. Reopening immediately returned WouldBlock. A standalone test with a duplicated descriptor reproduced this while close alone retained the lock. The original run did not identify which process held it. The store now unlocks explicitly at the end of ownership. The new I6/I14 Unix test holds a duplicate across takeover and verifies that closing it leaves the new owner's lock intact. All nine focused store and updater tests passed. Windows repeated all 35 focused desktop tests after the change. The installed trials preceded this lock fix.

Mac and Windows locked dependency trees agreed. The desktop and the bridge package containing all three helpers resolved Iroh 1.7.0 with tls-ring and tls-ring-ml-kem, Noq 1.7.0 with ring, ring-ml-kem, runtime-tokio and rustls, and rustls 0.23.49. The desktop adds iroh-mdns-address-lookup 0.6.1 and uses ml-kem 0.3.7. The bridge uses ml-kem 0.3.8 and omits discovery. Neither tree contained snow or portmapper. The reusable crate and viewer dependency boundaries passed. The root tree still excluded Swift, FluidAudio, Ghostty and Zig. A dependency tree cannot establish network destinations.

### Final WP6 results

On the Mac, `npm run check` passed after the lock fix with 546 root tests and 188 desktop tests, four ignored. The frontend checks and build passed with 73 Biome warnings, a chunk size warning and the existing macOS duplicate rpath warning. `npm run test:unit` passed 664 tests across 43 files. The loopback command `npm run test:device-link` passed 574 root tests and 209 desktop tests, seven ignored, before the lock fix. Repeating the entire desktop loopback suite after the fix passed 210 tests including the new regression, three ignored. Root code was unchanged between these runs. Tests covering I1 through I14 passed with the [I9 exception](#owner-decision-on-the-mdns-cache). Ignored cases are outside those counts.

Windows passed 26 focused core, seven peer and 35 desktop tests. These were focused runs, not a full Windows suite. Existing unused import warnings remain. The independent reviewer rechecked the lock fix. The release workflow did not run. The [pre-release checks](device-links-implementation.md#before-release) remain open.

## WP7 Android probe

2026-12-14. [Standalone probe](../../../spikes/device-link-android/) only. No mobile app build, device install or physical test. This package is independent of desktop Gate C.

- The root device-link and reverie-peer libraries passed a locked offline ARM64 Android check with discovery. The viewer's normal dependency tree excluded the desktop core, persistence, PTY, Ghostty, speech, SQLite and Tauri.
- The isolated probe links device-link directly. Its normal ARM64 tree contains Tauri 2.12.7, Iroh 1.7.0 (tls-ring, tls-ring-ml-kem), Noq 1.7.0 (ring, ring-ml-kem, runtime-tokio, rustls), rustls 0.23.49, ml-kem 0.3.8 and iroh-mdns-address-lookup 0.6.1. No Reverie owner crate, storage engine, portmapper or test-loopback. The probe and viewer checks have different roots.
- The Mac host test passed. A disposable dial-only peer could not host. It joined the receiver, compared numbers, exchanged eight-byte counters before and after wake, and repeated after reconnect. This used loopback without discovery. It exercises the shared Rust code and roles, not Android lifecycle or storage.
- The first Gradle build failed to locate the Tauri CLI when called back from the generated project. A local entry point now resolves the repo CLI. The next build failed on a missing default icon. The config now uses the generated Android launcher resource.

### Probe build and review

The ARM64 debug APK built after both fixes and again after the [independent review](device-links-wp7-review.md). Android's signature verifier accepted the final APK. The packaged manifest names the probe development application and launcher, targets API 37 and disables backup. It includes INTERNET, ACCESS_LOCAL_NETWORK and CHANGE_WIFI_MULTICAST_STATE. The APK contains one native library for arm64-v8a. Its exported activity callbacks use the expected package name. The generated Android build emitted deprecation warnings. No optimized APK ran.

The [physical trial instructions](../../../spikes/device-link-android/README.md#physical-trial) cover the Android 17 local network request and the foreground Wi-Fi multicast lock. These are declared permissions. Which grants and multicast behavior the test device actually requires remains unmeasured. The seed is wrapped with an Android Keystore AES-GCM key and stored in the no-backup directory. The probe holds its single grant in memory.

The reviewer found that both displays lacked the peer name and access description. Both now identify the counterpart and echo-only access. The profile checks the exact name, role and enrollment data. The other correction protects Kotlin methods called by name from Rust against renaming. The reviewer checked the corrections. The receiver uses the alternate screen and clears the invitation when the open phase ends.

- Both locked offline Rust tests passed, including the I4 regression that changes each enrollment field separately. Two simulated WebView tests passed, covering review, cancel, transient data clearing and wake without automatic replay. A Mac terminal check confirmed that the receiver rejected redirected output, opened its prompt on an interactive terminal and restored the terminal on Ctrl+C.
- Host and Android ARM64 Clippy passed with warnings denied. Rust formatting and the six targeted Biome checks passed. WP7 does not change the desktop invariant results or add Android evidence for I1 through I14.
- Still open on physical hardware: permission denial and approval, invitation paste and both confirmations, echo, background and foreground, reconnect, mDNS reception, vault reuse and failure handling, backup and transfer exclusion and logs. A browsing indicator does not prove that a multicast advertisement arrived. Repeat with the old route unavailable. No Android installation was made. No measurement from these checks contradicts the design.

### Mobile app on an Android emulator

2026-12-14. The [mobile app](../../mobile-apps.md) (not the probe) on an API 36 arm64 emulator against the dev desktop over the emulator's network. Not a physical device, so the Android 17 local network grant and multicast reception stay unmeasured.

- Paste, both confirmations, Home with the desktop's workspace, a remote launch, terminal input and suspend and resume all ran. The seed is in the Keystore-wrapped file.
- I14 found a Linux-only fault. A dial-only node retires its endpoint whenever an attempt ends, and `factory::retire` proved its ports free by holding an IPv4 wildcard probe and a std (dual-stack) IPv6 wildcard probe at once. Linux refuses that pair, so the wait ran out and returned `Cleanup`, which ends the node. Every expired or declined attempt on Android left the phone refusing all actions until restart. macOS accepts the pair, so neither the desktop nor the Mac host tests saw it, and `i8_i14_dual_stack_collision_falls_back_and_releases_both_ports` is ignored by default. The first correction probed each address alone; after review the probes bind like the endpoint (netwatch sets `IPV6_V6ONLY`) and are held together again. With the first correction on the emulator the same expiry then ended as `Expired` and a second pairing in the same process succeeded and connected. With the final probes the emulator retired its endpoint after two failed attempts and the next pairing in the same process succeeded. The ignored test passes on macOS and now runs on Linux in CI.
- The [independent mobile review](device-links-mobile-review.md) raised nine findings. Its disposition table records each correction and check. Saved routes, the recovery screen, per-channel installations, the Android vault fix and network change reports were exercised on the emulator or the simulators; the retirement probe now binds like netwatch and its ignored test runs on Linux in CI.

## Reconnect and pairing follow-up

2026-12-14, macOS. The [independent review](device-links-reconnect-review.md) covered the working tree. These checks used disposable identities, temporary directories and loopback. They do not establish results on installed phones or a real tailnet.

### Reproductions and corrections

1. Reconnect (I5, I9, I14). The shared adapter and phone startup already had last-route support. The desktop test failed waiting for `link-routes.v1`. Desktop publication now starts its tracker under the binding guard and shutdown joins it. With discovery off, `i5_i14_restart_and_network_change_without_discovery_or_invitation` reopens the dialer, then signals a network change and drops the link. Both reconnects use the original grant with the listener still reachable. Only an observed, admitted outgoing address is saved. Restore uses a fresh target for the current pairing and submits an ordinary hint. No change to D3, D4 or the I9 mDNS cache exception.
2. Versions (I1, I10). `i1_dial_only_peer_sees_exact_version_mismatch_without_admission` timed out before the change and again with just an earlier preface send. Closing immediately could discard the queued reply. Sending before validation also failed the existing policy-refusal test. The listener now replies after validation only on success or explicit version mismatch. On mismatch the write half finishes and the peer has the remainder of the original deadline to read. Both sides report their local version check and deliver zero links. Eight further focused repetitions passed. An older two-grant test required the dialer to miss the warning. The default and feature runs failed that assertion. The revised test requires the warning on both ends, checks that the other grant stays connected and verifies both warnings clear after compatible admission. No change to encoded bytes, digests or wire versions.
3. Removal (I6). Before the fix, a second removal returned `Retired` and failure to prepare the removal journal returned `Unknown`. The writer now allows retry of the exact fenced ID only after definite failure. A journal or list staging failure permits another attempt. Once journal publication begins a lost result still blocks competing writes. File tests cover retry, lost acknowledgement, continued suspension and reopening. Both settings views offer retry only for a definite failure. An unknown outcome still requires checking the list after restart.
4. Multiple routes (I3, I9, I14). A silent first address prevented review within the six-second fixture window. With a 250 ms stagger and up to four native handshakes, review now starts within the four-second assertion. Each side validates enrollment once and sees the same number. Only one candidate runs the pairing protocol. An additional cancellation test waits for two silent sockets to receive work. The initial three-second limit on the whole shutdown failed. The test now separately bounds the cancellation reply to one second and checks native cleanup against the desktop's eight-second budget. No enrollment or save occurs.
5. A phone reset retains the machine ID (I4). The failure message previously lacked recovery guidance. The shared controller now directs a reset viewer to remove the old entry in Settings → Devices on the computer. It does not ask a phone to host. A generic refusal does not establish why the remote computer declined.
6. Service termination (I14). Dropping the link receiver ended the service but the desktop still returned the old status. The desktop has no automatic replacement after publication. It now rejects actions, clears stale devices and asks for restart. Reopening trust automatically could undo a suspension under D23. This test exercises termination, not every possible cause of a service exit.
7. Public boundaries (I13). The new [diagnostic check](../../../packages/device-link/tests/compile_fail.py) failed on the eight unannotated examples. Each now has an expected error code. CI compiles them as external consumers and verifies the actual diagnostic separately from rustdoc.

The reviewer found two more route failures. Repeating an unchanged route after a temporary write error left the file missing. Advancing the test clock by 605 seconds with the host offline made retry return `Route`. Both tests failed before correction. The tracker keeps failed writes pending and offers saved routes again at ten-minute intervals. Discovery hints still expire. The node retains its normal backoff. The reviewer rechecked both changes by inspection.

### Decisions and verification

- Kept the existing final-save rule. If cancellation races a completed joiner save, the unconfirmed entry stays visible and removable. Automatically retiring it would change the agreed save behavior. Kept the shared task pool under T3 and T4. No peer address exchange was added. A changed address without discovery can still require a fresh invitation.
- `npm run check` first failed on formatting in `PairScreen.tsx`, then on the old version assertion above. It passed after both corrections. A concurrent change grouped comparison digits, which initially failed a rendering test. The test now checks the displayed leading zeros in both groups. The final frontend check and all 671 Vitest tests passed.
- `python3 spikes/device-link-probe/check_wire_v2.py` recomputed 46 rows. All eight compiler diagnostics matched. Clippy with warnings denied and rustfmt passed for both link packages. The default device-link run passed 107 unit tests, two integration tests and eight doctests with one ignored unit test.
- `npm run test:device-link` passed on rerun with 594 workspace and 204 desktop tests passing, four workspace and three desktop tests ignored. A separate `cargo test --locked -p device-link --all-features` passed 110 unit tests, two integration tests and eight doctests. Passing tests include each of I1 through I14. The desktop restart test also checked that removal followed immediately by shutdown left an empty saved route list. The staggered cancellation test passed three repetitions with the desktop budget.
- The four ignored link tests cover live multicast, a live browser, address withdrawal and dual-stack binding. No live Windows or phone trial, physical sleep or network switch, or simultaneous restart on a real tailnet ran in this follow-up. The loopback results depend on the saved address still being reachable. No release or gate decision changes.

### Isolated commit checks

The results above include a parallel extraction of the shared app package. To keep that change separate, the commit uses the existing desktop installation and store locations. The viewer controls and controller are included independently of the new viewer screen. The first isolated desktop build exposed one test still using the old journal call. After updating the fixture, all 40 desktop link tests passed with loopback enabled. The isolated crate passed 110 unit tests, two integration tests and eight doctests, with four live tests ignored. All eight compiler diagnostics, 46 wire rows, 13 device settings tests and TypeScript checks passed. The full application suites above were run in the combined working tree.

## Reconnection and delivery audit, 2026-12-14

The [delivery audit](device-links-delivery-audit.md) compares the design, plan and application rules with 2d3a399 and the assembled working tree before this follow-up. Desktop already restored an observed address in that tree. Missing peer reports, single-address storage and disabled discovery on iOS were separate problems. The owner requested that connection direction no longer limit the phone. A mobile device still joins pairing, never hosts workspaces or announces its key, and only runs viewer operations.

The first listener test failed with no return address. It now passes with multicast off and a viewer accepting a desktop dial. The initial attempt to reproduce a slow fallback on an existing endpoint passed because a working route remained available. Restarting the dialer exposed a timeout behind a silent first address. Staggering the native handshakes passed that cold-start test. Saving two addresses originally reopened as one. The shared tracker now saves a replacement set separately from the successful outgoing observation. A withdrawal test caught an early implementation dropping an independent manual hint.

The native Bonjour trial initially timed out after 20 seconds. Adding constant TXT metadata to the stock publisher let Apple resolve the disposable desktop on macOS. The first successful trial completed in 1.49 seconds. The small Apple-only DNS-SD binding keeps FFI outside the unsafe-free transport crate. Both property lists linted and the binding compiled for aarch64-apple-ios. No physical iOS trial or mobile app build. No new release or gate claim.

### Reconnect review and corrections

The [independent review](device-links-reconnect-v2-review.md) inspected source. The checks below were run separately on macOS using disposable identities. The production app, identity stores and actual device lists were left alone.

1. **Route retention (I5, I9).** A full multicast set originally evicted the restored observation. It now has a protected slot without counting as a current success. The first broad run also failed the duplicate hint expiry check. The updated test checks that independent discovery evidence survives while fresh and that withdrawing it at the ten-minute boundary exposes no expired manual hint. The full-set and withdrawal regressions pass. Reported hints, stored observations and invitations all go through address policy. The wrong-key test `i8_direction_unknown_id_wrong_pin_and_closed_pairing_deliver_no_bytes` passed. The peer key, pairing generation and fresh acceptances remain mandatory.
2. **Bonjour (I5, I9, I14).** An individual resolution failure now retries on its own interface after 15 seconds. An unexpected browser exit preserves a 60-second backoff, cleared on network change. The retry test failed before the correction. Follow-up inspection found a missing error check on the address callback. A seeded stale address survived the callback in the failing test. All three native callback tests now pass, including immediate withdrawal on failure. All five ignored device-link tests ran separately and passed, including stock multicast and native Bonjour on macOS.
3. **Lifecycle (I3, I5).** Android now reports loss of the current default network without waiting for its replacement. iOS skips the first path callback and invalidates discovery on subsequent updates even if interface addresses are unchanged. A cost-only update can also cancel an in-progress pairing. The driver records the generation at the first header byte. A loopback frame paused after its header and first payload byte retained the old generation when completed after a change. A separate admitted viewer test added, replaced and withdrew addresses on the same connection and checked generation retirement.
4. **Stopped mobile service.** A stopped service clears the displayed state and returns restart guidance. Commands, retries and terminal access check service status. The shared Rust libraries checked for arm64 iOS and Android. The first Android cross-check failed to locate the compiler and passed with the installed NDK 28 toolchain. The app-specific callbacks, stopped-service UI and actual path transitions still need a device test.
5. **Existing pairings (I4, I10).** V1 stores an approved device kind, not a separate direction flag. A v1 phone binding now maps to a viewer that can reconnect in either direction. Its original digest is historical and stays unchanged. The fixture re-encodes to the same JSON and preserves the key, machine, name and pairing. No new owner or agent permission is granted. Pairing with the new viewer role requires updated builds on both ends. The desktop integration test forced the computer to dial the viewer, then performed an owner action from the viewer with no desktop access to the phone.

### Concurrent reconnect

A broader run timed out in agent registration recovery after a disconnect. The failure recurred in an isolated loop after three successes. A one-second delay for the nonpreferred dial passed ten repetitions of that case, but a simultaneous restore test then observed different initial links on the two ends. The larger public key now waits two seconds on automatic reconnects between listeners. Delivery of a reverse link stops outstanding native dials. The admission gate still resolves candidates already in negotiation. Explicit reconnect is immediate. Both the simultaneous restore test and the agent conversation recovery test passed ten consecutive runs with this change.

The simultaneous restore test clears network state on two running nodes and restores both saved sets. A separate restart test uses a new endpoint. Two simultaneous cold application launches with a pending operation were not exercised. The installed Windows and physical iOS and Android release trials remain open for these changes. If every route changes while offline and no discovery answer can reach either device, a new invitation from the same paired computer is still needed.

### Reconnect check results

- Root default tests passed, 574 passed and one ignored. The final `npm run test:device-link` run passed, 606 workspace tests and 204 desktop tests. Five device-link tests and three desktop cases were ignored by that command. The five transport cases passed separately. Desktop skipped the installed Codex case, real ASR and a child fixture. The linker warned about a duplicate Frameworks rpath.
- The broad suites cover tests under I1 through I14. The last address-callback correction and its third native unit test were checked separately after the workspace run started. The split-frame and live address replacement tests also passed separately. Clippy with warnings denied passed on the four affected libraries. The changed Rust files passed rustfmt. Both iOS plists passed lint. The eight independent compiler diagnostics matched and the Python wire checker recomputed 48 rows including the new address report.
- No full mobile build, installed mobile UX trial, physical network switch or fresh installed Mac and Windows trial ran. The [audit](device-links-delivery-audit.md#evidence-still-needed) lists release checks separately. The test totals describe the assembled working tree, including concurrent work, and do not certify a standalone commit.

## Idle networking with no paired devices, 2026-12-14

On macOS, the [node regression tests](../../../packages/device-link/src/pairing/node/tests/idle.rs) passed with default features and again with all features. Both desktop and viewer roles started with empty trust, processed a wake notification and a network change, and reported no endpoint, discovery browser or connections. Neither read its identity source. The checks ran again against the same stores after loopback pairing, removal on each side and restart. The all-features run enabled local discovery on the empty direct nodes.

A separate loopback test found the invitation's UDP address in use while hosting. After cancellation, it bound that same address while the node was still running. The [driver lifecycle test](../../../packages/device-link/src/driver/tests/lifecycle.rs) also counted zero bind attempts for a closed registration with no peers.

Six focused all-feature transport tests and three desktop tests passed, including first launch with a disposable vault, cancellation and removal. The two default-feature runs of the new cases also passed. The desktop linker warned about a duplicate Frameworks rpath. These checks used disposable fixtures. They did not inventory an installed application, run on Windows or mobile hardware, or exercise physical sleep. The desktop [hook server](../../../packages/reverie-core/src/hook_server.rs) and [terminal ingress](../../../apps/desktop/src-tauri/src/terminal/ingress.rs) use loopback independently of Device Link.

### Isolated commit checks

The commit was assembled separately from the concurrent app refactor, using the existing desktop installation and store modules. The first isolated test build failed because the Bonjour declaration test required the iOS property list. Including the scoped service declarations fixed the build. The plist passed lint. Rustfmt flagged one wrapped condition after moving the route tracker back into the desktop module. Formatting and the whitespace check then passed.

On macOS with locked dependencies, the isolated transport, Bonjour and peer suites passed 152 tests including doctests. Five live tests were ignored. All 42 desktop link tests passed with loopback enabled, including restart, multi-address persistence and reopening a v1 phone grant. The wire checker verified 48 rows. No mobile application or installed hardware trial ran in this checkout.

## Desktop backup policy and direct connection smoke test

2026-12-14. The [storage policy](device-links.md#identity-secrets-and-the-trust-list) separates the desktop link installation from the session recovery registry. The public v0.8.0 release predates these pairings. The first v0.9.0 draft used the previous layout. Its pairings require a fresh invitation with the revised build.

- On macOS, all 17 shared link tests passed with ignored tests included. The Time Machine test ran inside an eligible checkout. `tmutil isexcluded` reported an excluded trust file after two atomic writes and an included neighboring workspace. The test also checked the workspace before setting the exclusion. A separate test rejected a symlink and a shared directory. No actual backup or disk restore ran.
- Six installed-state tests passed with temporary vaults. Restoring the earlier workspace layout left a new installation idle without reading the old identity. Normal reopen, missing-key recovery and corruption checks passed. The desktop test binary with loopback enabled passed 200 tests with one ignored.
- Windows uses the existing owner-only directory check under local app data. This keeps pairing data outside the default Windows backup folders. Custom library selection, full images and third-party tools can include it. No native Windows backup/restore ran. Neither platform imports the old roster, deletes old backups or detects a rollback of a complete installation.
- The [direct transport example](../../../packages/device-link/examples/camera.rs) ran with disposable identities, two local endpoints, discovery off and an in-memory trust store. A temporary harness held each connection open for observation. Pairing, request and reply, reconnect, a second exchange and removal passed. Both connections reported a private or link-local route. In a repeat run the Iroh 1.7.0 transmit trace reported 252 sends to private or link-local IP destinations, six internal dispatch events and no relay sends. Process-filtered `nettop` samples showed UDP only. No raw addresses, credentials or invitation text are included here.
- A follow-up enabled local discovery on both disposable peers. Both reported discovery active during the first connection and reconnect. The same exchange and removal passed. Of the Iroh transmit events, 258 named private or link-local IP destinations, six were internal dispatches and none named a relay. This counts send events, not distinct addresses. Discovery being active does not prove reception of an advertisement.
- Packet capture was unavailable. The observation covers this direct path on one Mac. It cannot rule out short-lived traffic, external lookups or port mapping outside those trace events. Separate hosts, Tailscale, refusal and interface changes remain unmeasured. The [full pre-release checklist](device-links-implementation.md#before-release) stays open.
- The [independent review](device-links-backup-review.md) reproduced the macOS directory and installation tests. The mobile host compile guard and recovery descriptions were corrected. Android arm64 and the iOS arm64 simulator passed locked Cargo checks. An isolated Windows x64 compile check covered the desktop trust path function with the real Windows directory ACL code. It did not build the complete Windows app.
- `npm run check` passed with 755 Rust tests and four ignored. `npm run test:device-link` passed with 811 tests and eight ignored. The separate frontend suite passed 671 tests. The Time Machine check normally stays ignored because an already-excluded checkout cannot serve as the control.

## Live terminal handoff, 2026-12-15

A paired viewer can [take control](connections.md#live-terminal-control) of the same run while the desktop displays it. The [independent review](terminal-handoff-review.md) found a keyboard focus issue after desktop reclaim. The fix passed a browser check for immediate typing and for preserving focus in another field.

- `npm run check:rust` and `npm run test:device-link` passed on macOS. The loopback canvas test exercised refusal followed by explicit takeover. The runtime test covered switching between controllers, rejection of a failed replacement, stale input, a window becoming visible and restoring the local frame stream.
- Chrome at 390 × 844 and 1050 × 810 showed the conflict and opened the terminal after Take control. To repeat, use the browser harness with `?device=phone&terminalInUse` or `?device=tablet&terminalInUse` and select Wire sync retry.
- The phone fixture also accepted a key after losing control, taking it back and resizing. Moving from the phone to tablet layout remounted the viewer and made an ordinary open. A busy desktop can require another tap in this case.
- `npm run check` passed on retry after unrelated frontend changes settled. The unit suite passed 675 tests. The frontend checks and unit suite also passed with the handoff changes applied to a clean copy of the tracked frontend.
- Locked mobile Cargo checks passed for Android arm64 and the iOS arm64 simulator. No installed phone-to-desktop or Windows trial ran for this change.

## Mobile connection status

2026-12-15. The node reports an initial or pending dial separately from the wait after a failed attempt. The viewer reports Connecting until the first workspace arrives. These states are for display only. A disconnected computer contributes no live session counts.

- The restart test observed a saved route move from offline to connecting to connected. The reconnect tests checked that repeated sightings leave the retry deadline intact and that a lost route clears progress. The peer store tests covered the initial installation check and local discovery.
- The browser harness covered discovery, connecting, retry and loading the workspace. The phone screen tests covered unavailable and mixed-device views. An Android emulator exercised native Back with a fixture workspace. The iOS simulator target passed a locked Cargo check. No physical phone reconnect trial ran.
- The [independent review](device-links-viewer-status-review.md) found inconsistent tablet status and stale retry errors. Both are corrected.

## Saved workspace lists

2026-12-15. [Mobile behavior and retention](../mobile-apps.md#saved-workspace-lists) and [independent review](device-links-preview-review.md). Both findings were corrected.

- Native preview tests covered restart, replacement with an empty session list, no saved activity or control fields, cleanup after interrupted writes, isolated removal, reset, a different pairing ID, suspended access, version mismatch, expiry, clock rollback, oversized files and malformed records.
- The loopback phone test paired with a desktop and saved an actual projection. It reopened the cache against that roster with the viewer withheld, checked that the saved list had no control and the live workspace was empty, then checked the updated topic after reconnect and an empty cache after removal.
- Frontend tests covered live and saved devices together, late replies racing removal, read markers, hidden controls, removal warnings and navigation after a topic disappears. Chrome showed saved lists at 320 and 390 px, Retry returning to the same live topic, last removal and a tablet sidebar at 1120 px. The Android debug build and a locked iOS simulator Cargo check passed.
- No physical phone cold start, iOS UI trial or remote wipe test ran. The phone can only act on its own roster. An offline phone has no way to distinguish remote removal from an outage.

## Shared device views

2026-12-15. [Shared cache contract](device-links.md#saved-workspace-lists) and [independent review](device-links-shared-views-review.md). All review findings are closed.

- The desktop command test paired two computers over loopback, created a topic, closed the other computer and read the saved topic without workspace access. A command failed while disconnected. Local removal cleared the file and roster. The phone test uses the same pairing snapshot and removal path, reopening the saved list with the viewer withheld.
- The installation test checks that a changed roster prevents an old reset from clearing replacement data. A fresh confirmation clears it. The link suite and targeted reset, phone and cache tests passed.
- All 692 frontend tests passed. The browser harness showed saved names and Retry on the Windows layout at 1280 px. The Home indicator matched the dashboard with one remote request and with four requests across local and remote work. Resizing a paired window from 1120 to 760 to 390 px and back preserved the saved list. Recent and a topic fit at 360 px.
- An Android debug APK built. Locked Cargo checks passed for the iOS simulator app and the Windows x64 MSVC target of the shared `reverie-link` crate. The latter used Clang and Zig's Windows C headers on macOS. It did not build or run the Windows desktop app. No physical device or cross-machine restart trial ran.

## Desktop connection notices

2026-12-21. The [independent review](device-links-desktop-status-review.md) found one wrapping issue, now fixed. The frontend build and all 697 unit tests passed.

- In Chrome, `?fixture=workingset&paired=incompatible` showed the full update message in a 48 px notice at a 302 px sidebar width. A long device name left Retry accessible at 220, 288 and 560 px. Keyboard retry returned to live work.
- With `paired=saved`, desktop preview rows measured 44 px. Phone and tablet previews kept their 74 px minimum and 44 px Retry target. Expanding a saved topic exposed no session controls. Retry restored the fixture workspace.
- These checks used the browser harness in light and dark themes. They do not establish native connectivity.

## Startup and wake

2026-12-22. [Independent review and correction](device-links-wake-review.md).

- Before the change, the Mac Dev app still reported the paired viewer offline about a minute after a cold launch following 55 seconds away. The old viewer console provided no failure reason. This observation alone cannot identify which limit was hit.
- A loopback test held three outgoing permits in the same drain state as failed native handshakes. An incoming connection from that address failed with `Refused` before the fix. The same test now opens a real connection and exchanges control frames while all three permits remain charged. Pinned outgoing attempts and other handshakes each have a ceiling of 28 globally and three per IP, within the existing combined caps of 32 and four. The 60 second conservative drain remains in force.
- Wake and path changes notify Iroh. A wake during a pending dial now leaves one prompt retry behind it. A paused-clock test checks coalescing, the following backoff and route invalidation. A foreground viewer read supersedes an interrupted poll without repeating a command.
- On macOS the locked library tests passed for device-link with discovery (123), reverie-link (19) and reverie-peer (18). Six ignored tests did not run. All 718 frontend tests passed, including the interrupted read, post-command refresh and remount cases.
- All 24 desktop link tests passed with `device-link-loopback`, including reconnection from the desktop to a viewer, receipt recovery and restart without discovery. The first filter without that feature selected zero tests. The Mac Dev app restarted and the signed iOS Dev archive passed signature verification.
- On the physical iPad, the signed Dev update preserved the existing pairing. After at least 55 seconds away, the Mac first reported that pairing connected 3.46 seconds after the launch command began. It stayed connected for 20 seconds of polling. This was one cold launch. It did not exercise a lock and unlock cycle.
