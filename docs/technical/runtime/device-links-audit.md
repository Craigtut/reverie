# Device links architecture and API audit

2026-12-13 · [Design under review](device-links.md) · [Application contract](connections.md)

> This audit reviewed the first version of the plan. The plan was revised afterward. See its [audit record](device-links.md#audit-record) for what was adopted. The compared-code pairing flow discussed in finding 1 has since been cut.

## Corrections after independent review

Use the [revision 2 proposal](device-links-architecture-proposal.md) and [finding dispositions](device-links-reuse-audit.md#decisions-after-independent-review) for the current recommendation. The rest of this audit records the initial review.

- **Finding 6.** The existing terminal barrier checks the run and lease. I overstated its coverage of removal. The hub lock is released before terminal dispatch. The [source trace and proposed test](device-links-architecture-proposal.md#existing-terminal-path-to-verify) distinguish the possible race from a reproduced failure.
- **Early data.** Avoiding the local early-data API does not exclude peer-sent buffered bytes. Require [fresh evidence](device-links-architecture-proposal.md#early-data-and-resumption) for each admission and stream. The initial loopback checks did not establish that property.
- **Pairing and reuse.** Retain a single generic pairing facade with a private driver. Use the [revised crash table](device-links-architecture-proposal.md#crash-recovery) in place of automatic completion after disconnection. A camera fixture can exercise the facade. Extraction requires a real second protocol.

## Original verdict

Proceed with an isolated Iroh prototype. Hold the public API and SSH cutover. Iroh provides the required authenticated transport and independent streams. The biggest risks are where trust becomes active, what survives removal, and which network paths the transport can use. These are design findings. The proposed crate and mobile app do not exist yet.

## Findings that change the build plan

### 1. Desktop pairing needs a destination key before dial

**Blocker for step 1.** In [code pairing](device-links.md#pairing), step 2 assumes both keys are learned during TLS. [Endpoint::connect](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint.rs#L1127-L1140) takes an address with a mandatory endpoint ID. The [verifier](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/tls/verifier.rs#L31-L84) checks the server against that ID. An IP, hostname or six digits alone cannot start this exchange.

Have the waiting desktop display a copyable, versioned invitation containing its ID and bounded socket addresses. mDNS can supply the same untrusted candidate. Keep the human comparison for both paths. A typed address can override routing for a known ID. Never replace a saved ID with a discovery result. Test two fresh desktops on a multicast-blocked network with no prior address book.

### 2. The proposed discovery adapter cannot deliver the proposed UI

**Blocker for step 1.** [iroh-mdns-peer-lookup 0.1.0](https://docs.rs/crate/iroh-mdns-peer-lookup/0.1.0/source/src/lib.rs) exposes `announce` and resolves an existing ID. It hardcodes `_irohv1._udp.local.`, has no public browse feed or pairing flag, and puts additional socket addresses in TXT records. That breaks the planned device picker, discovery separation by app/channel, and the stated presence disclosure. ALPN still separates connections.

Its [manifest](https://docs.rs/crate/iroh-mdns-peer-lookup/0.1.0/source/Cargo.toml.orig) requests Iroh defaults and flags known issues in Hick 0.2.0. A fresh Cargo feature tree confirmed metrics, portmapper and fast-apple-datapath all return. Explicitly disabling mapping still works. The other [n0 adapter 0.6.0](https://docs.rs/crate/iroh-mdns-address-lookup/0.6.0/source/src/lib.rs) already exposes `advertise(false)`, `service_name`, `addr_filter` and `subscribe`. Its swarm-discovery format needs a separate mobile interoperability check.

Start with invitations. Define one discovery record and expiry rule, then test publish, browse, withdraw and lookup-only on real devices. Prefer a standard DNS-SD adapter if using platform browsers. Check package maintenance and record compatibility before selecting it. Do not let a lookup backend write trust, choose a relay, or trigger unlimited immediate redials.

### 3. A private source filter does not confine Iroh to private paths

**Blocker for D3 and T2 as written.** [IncomingFilter](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/protocol.rs#L568-L604) runs in the router's accept loop. It covers an incoming attempt. It cannot enforce outbound routes or every packet. [Noq handles version negotiation earlier](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/endpoint.rs#L160-L205). A blanket promise of silence from a public address needs a lower-layer filter.

[Iroh explicitly warns](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint/hooks.rs#L85-L105) that even a rejected peer can receive direct addresses before the hook. Multipath and NAT traversal are enabled, and [the builder ignores a zero candidate limit](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint/quic.rs#L531-L550). Filtering discovery publications leaves [transport candidates](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/remote_map/remote_state.rs#L1108-L1142) separate. A false record can cause outbound traffic before authentication. It cannot prove the saved identity.

- Apply one address policy to invitations, resolved hostnames, discovery, saved routes, learned routes and binds. Normalize mapped addresses, validate ports and scopes, deduplicate, cap and expire candidates. Exclude loopback except for explicit local use. Keep the last successful route separate from unverified hints. Avoid sending every interface address in hello.
- Retry proves return reachability. Private addresses can belong to a proxy or another routed network. [100.64.0.0/10 is shared space](https://www.rfc-editor.org/rfc/rfc6598.html). It cannot establish tailnet membership. D3 can guarantee no Iroh relays while [Tailscale itself may relay](https://tailscale.com/docs/reference/connection-types).
- Prove path confinement with captures on a dual-stack, multihomed machine at startup, rejection, reconnect and interface change. Include discovery disabled, refused sources and a route learned after handshake. If strict confinement is required and public APIs cannot enforce it, use interface or OS enforcement, or change the transport. Document any narrower guarantee explicitly.

### 4. Pairing needs an exclusive attempt and a recoverable finish

**Blocker before trusting real keys.** A Boolean pairing window permits multiple handshakes to pass the hook before any one consumes it. The shared pairing ALPN also needs to distinguish a QR host, a code listener and an outbound join. The hook runs on both ends. A phone must be able to complete its own dial without opening an inbound window.

Bind the chosen ceremony, direction, deadline, candidate and connection to one attempt. Atomically claim it before accepting a proof or emitting UI. Check it again on confirmation and persistence. Reuse the current [deadline behavior across sleep](../../../packages/reverie-peer/src/lib.rs) and name and approval checks (former `packages/reverie-core/src/peer/pairing.rs`). A late click, cancellation, crash, failed proof or restart must never authorize a later attempt.

- **Code.** [TLS 1.3 exporters](https://www.rfc-editor.org/rfc/rfc8446.html#section-7.1) cover the transcript through server Finished, before client certificate authentication. Use the completed connection and bind both authenticated IDs explicitly in role order. Specify separate exporter labels for each purpose, canonical encoding, app/channel, version, method, roles, nonces and an unbiased six-digit mapping. Bind the commitment to the session context. Require one commitment, challenge and reveal in that order, with no retries inside an attempt. Commit and reveal is plausible. The claimed probability needs independent protocol review. One simulated mismatch cannot prove it.
- **QR.** With a pinned desktop and both authenticated IDs, the proposed HMAC binds the proof to the connection. A photographed secret plus a self-chosen name still gives a plausible wrong phone full desktop access. Show a short matching value on the joining phone and desktop before accepting, derived from the actual session. Keep ticket material out of events, logs, persistent UI state and backups. Consume it on claim, clear on all exits and never restore a window after restart. Crash safety means an old ticket cannot work again. Memory erasure on abrupt termination cannot be promised.
- **Durability.** Specify which side creates the random pairing ID for both flows. After the required confirmations, persist a pending record. Exchange authenticated saved acknowledgements for the same attempt and pairing ID. Only activate after evidence of the peer's save. Allow a narrowly scoped completion exchange after a lost final reply, or expire incomplete records and require fresh pairing. Pending entries grant no workspace access. No protocol can prove a dishonest peer really wrote its disk.

### 5. A connected event cannot be the authorization boundary

**Blocker for the reusable API.** The first-message check is split between the crate and the application's session stream. [QUIC gives no cross-stream ordering](https://www.rfc-editor.org/rfc/rfc9000.html#section-2). A terminal or agent stream may be ready while hello is incomplete. Desktop peers are both viewers, so “viewer opens first” also leaves the number of session and agent streams ambiguous.

Use one private link preface opened by the dialer. Verify both stored identities, current pairing generation and protocol namespace. Resolve simultaneous dials before handing out a link. Use a separate bounded application preface for compatibility and roles before either application starts handlers or publishes data. Compare both local pairing generations independently. Echoing the grant received in hello would hide a stale record. The authenticated key remains the credential. Exact version equality is Reverie policy. Reject early or duplicate streams, limit handshake and preface time, and deny unknown kinds. A pairing ALPN never yields an application link. Recheck trust on every reconnect, including TLS resumption.

Retain a sole successful dial in either direction. Use ID ordering only to resolve simultaneous opposite dials and serialize same-direction attempts. Assign a fresh shared connection ID for every winner. Ignore late close events from previous winners. A dial-only phone can still receive streams on its outbound connection. Enforce stream direction and cardinality on both endpoints.

### 6. Removal must fence work already handed to the app

**Blocker for D8.** Closing QUIC cannot invalidate queued work. [Permit::reserve](../../../packages/reverie-core/src/peer/mod.rs) currently serializes with removal. [Owner dispatch](../../../apps/desktop/src-tauri/src/peers/control.rs) permits an already reserved operation to finish. Terminal input has a separate [host enqueue barrier](../../../apps/desktop/src-tauri/src/terminal/runtime/remote.rs). A delayed `Removed` event would leave a gap.

Give every link a revocable generation. Use a short synchronous reservation against the same generation at each irreversible enqueue, including input, one-time decisions and agent delivery. On removal, block new reservations, serialize durable removal with every roster writer, invalidate all generations and pending dials, close streams, release control, retire agent routes and clear cached views before reporting success. On a storage error keep access suspended and report that removal is unconfirmed. Never let a delayed address or last-seen save recreate a grant.

Crash after durable removal is safe if startup reads only committed state. Test this with the actual store. Distinguish a confirmed remote refusal from being offline. A lost close packet, timeout or key mismatch alone cannot tell the UI that the other user removed the device. Removal prevents further link operations. It cannot undo work or revoke copies of data already delivered.

## Public API review

Keep the crate generic by making it answer one question for its consumer. Which paired installation owns this live, revocable byte stream? Reverie decides what it can do. The current [API sketch](device-links.md#the-reusable-crate) gives the consumer a peer ID and a stream but omits the pairing and connection identities the consumer needs to enforce that distinction.

| Contract | Recommendation |
| --- | --- |
| Namespace | Validate app, channel and link protocol identifiers. Use canonical, collision-free encoding for ALPN, storage scopes and invitations. Provide a DNS-SD-safe service type and an explicit port policy. Scope the key and roster to the namespace and local identity. Reject corrupt, duplicate, self or mismatched records. |
| Identities | Use distinct opaque types for `PeerId`, `PairingId`, `ConnectionId` and `AttemptId`. A reconnect keeps the first two and changes the third. Re-pairing changes the second even with the same key. Expose all three live IDs together as immutable `LinkContext`. Never export private key material through the public API. |
| Storage | Inject an identity store with atomic create-if-absent and distinct missing, locked and corrupt results. Specify that Iroh needs a software-accessible seed. Provide single-writer, atomic, durable roster commits with revision checks. Separate disposable routing hints from trust. Define explicit reset and shutdown behavior during a vault prompt. |
| Transport role | Configure dial, accept, advertise and browse independently. Allow a headless caller to import an invitation without multicast. Keep a conservative direct-only default. Expose bounded network policy and lifecycle options without exposing an arbitrary Iroh builder. |
| Pairing | Return an attempt handle with a current state, bounded invitation bytes for the host, a typed confirmation and explicit decline/cancel. Consume a confirmation for the displayed attempt exactly once. Define expiry on suspension, drop and shutdown. The UI owns QR scanning and drawing. No implicit pairing on discovery. |
| Delivery | Use one owned receiver for live links, with bounded delivery and defined behavior when the receiver stops. Return it at startup so an immediate reconnect cannot get lost. Provide separate watchable, revisioned snapshots for UI. Include IDs on disconnect and a typed cause. A lagging observer must be able to reconstruct current state. |
| Streams | Expose owned async byte streams with finish, reset, cancellation and optional priority. Let each app define its own protocol tags and codecs. Enforce resource limits and a single accept owner. Never hand the caller a raw connection that bypasses admission or revocation. |
| Lifetime | Use a caller-provided Tokio context for the async API. Put runtime ownership for synchronous apps in a separate adapter. Expose explicit shutdown and a completion result. Run blocking vault, SQLite and process work off async workers with bounded queues. Distinguish retryable loss, incompatible protocol, local removal and storage failure. |

The following pseudocode shows how a consumer could select a specific pairing while a single dispatcher handles all incoming links.

```rust
let (node, links) = Node::start(config, stores, discovery).await?;
let sessions = my_protocol.run_dispatcher(links); // admits each link before routing
let mut status = node.watch_peers();
let attempt = node.pair(PairRequest::Join(invitation)).await?;
let confirmation = attempt.confirmation().await?;
attempt.approve(confirmation.token()).await?; // after local user consent

let paired = attempt.wait_committed().await?;
let ready = sessions.wait_for(paired.id(), deadline).await?;
let context = ready.context(); // peer, pairing, live connection
let stream = ready.open(my_protocol::DATA).await?;
context.try_reserve(|| local_queue.try_send(work))??;
node.remove(context.pairing()).await?; // a stale UI cannot remove a newer pairing
node.shutdown().await?;
```

Reservation and revocation must share one ordering point. A Boolean `is_connected()` checked before an async write leaves a race. Keep the critical section short and never hold it over network I/O. Consumers own the semantics of work already reserved.

### Second consumer walkthrough

Consider a local photo receiver and a camera app. The receiver only accepts, the camera only dials, and the user transfers an invitation without discovery. Different app releases share image protocol v2. Only the receiver may write a file after local approval. The camera opens a data stream and receives a receipt. Reconnect invalidates the unfinished stream. The receiver decides how to resume a partial image. The original sketch lacks invitation export, offline discovery configuration as a distinct choice, a stable pairing handle and a way to distinguish stale events. The revised boundary needs no machine UUID, workspace, exact release check, terminal kind or built-in file permission model. Make this a tiny second example compiled against only the public crate before freezing it. The walkthrough tests the proposed contract on paper. A compiled client needs the crate.

## Reverie integration findings

1. **Keep application identity and secrets independent.** The current worker (former `packages/reverie-core/src/peer/worker.rs`) pins a machine UUID, key and grant. [SQLite](../../../packages/reverie-persistence/src/peer_operations.rs) keys receipts by grant, viewer UUID and operation ID. The proposed roster drops the machine UUID. Bind the authenticated peer and grant to the app's stable machine ID during enrollment and check it before dispatch. Reject collisions and changes. [Desktop setup](../../../apps/desktop/src-tauri/src/peers.rs) also passes the private key to [LaunchGrant](../../../packages/reverie-core/src/peer/launch.rs) for protected digests, policy and approval revisions. Give Reverie a separate persistent, owner-only secret. Specify its loss and rotation behavior. Never substitute a public ID or transient exporter.
2. **Specify one stream topology.** One private admission exchange per connection, one session subscription per permitted viewer direction and one bidirectional agent exchange opened by a deterministic side on desktop pairs. A phone gets no owner handlers or agent directory. Check this at both stream dispatchers. A peer-provided kind or capability cannot grant rights. [Owner actions](../../../packages/reverie-peer/src/control.rs) include create topic, launch, resume, edit including archive, stop and tool decisions. D5 and D7 grant broad control, including Bypass. Record the intended phone action set explicitly. If any actions are excluded, enforce that at the owner using a locally approved role. UI hiding cannot constrain a modified client.
3. **Preserve the independent delivery rules.** Keep the [outbox](../../../packages/reverie-peer/src/viewer/outbox.rs) transition to uncertain at transport handoff. Query by the original operation after reconnect. Never replay mutations, input or a tool decision. Preserve the [agent exchange](../../../packages/reverie-core/src/connection_service/paired/exchange.rs) runtime epoch, registration refresh, ordered acknowledgement and replay of unacknowledged events only within that runtime relationship. Destination approval and route retirement remain mandatory. T14 can guarantee no protocol forwarding. D5 and D7 preclude a general isolation guarantee once someone controls the desktop account.
4. **Define projection freshness.** Today serve.rs (former `packages/reverie-core/src/peer/serve.rs`) periodically rebuilds a full allowlisted snapshot. Live runs, approvals, adapter availability and folder eligibility can change without a workspace commit. Cover those sources and reconcile missed invalidations. Start with coalesced full replacements, then introduce deltas with base revision, removals and full resync on a gap. Preserve receipt delivery independently of bulk projection writes.
5. **Keep a viewer lease.** A live QUIC connection can outlast a frozen WebView or a closed tab. Other streams and keepalives can keep it alive indefinitely. Renew an attachment from evidence that the viewer is active, expire it with an owner timer, and release explicitly on stream reset, suspension or takeover. Keep the [viewer epoch](../../../apps/desktop/src-tauri/src/peers.rs) local. Invalidate unsent work and old stream completions. A new connection never replays cached keys.
6. **Separate ordering from bandwidth.** Terminal requests (former `packages/reverie-core/src/peer/terminal.rs`) currently share one sequence. Independent history needs its own request ID plus connection, run, attachment and grid generation. Drop responses after resize or takeover. Preserve the host resize barrier and require the matching Full before input. The current host arms on drain. A push writer can drain long before the viewer applies a Full. Track the applied generation at the viewer and fence old input at the owner. Bound outstanding history work, host queue time, send buffers and pending UI bytes. QUIC shares congestion and connection credit. Measure p50 and p95 input-to-echo under load against baseline. Neither one RTT nor zero interference follows from separate streams.
7. **Conversation is a separate feature.** The [projection](../../../packages/reverie-core/src/peer/projection.rs) has no conversation items and the action enum has no structured reply. [Prior research](../structured-session-views.md) observed Claude combining an existing draft with injected text. Define an allowlisted paged view, per-adapter reply capability, run binding and uncertain-delivery rules. Use explicit terminal interaction where safe submission cannot be verified. Keep this out of the transport milestone.

## Source and build checks

I checked the published [Iroh 1.7.0 source](https://github.com/n0-computer/iroh/tree/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh) against the crates.io index checksum. This was the current release at review time. I used temporary Rust projects outside Reverie, with Rust 1.97.1, Iroh and Noq 1.7.0. The table covers the plan's [verified facts](device-links.md#verified-facts) and the related open questions.

| Claim | Result |
| --- | --- |
| Ed25519 endpoint IDs, mutual raw public keys, TLS 1.3 | Confirmed for a full handshake in the [TLS configuration](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/tls.rs) and verifier. TLS resumption can use cached session credentials. Recheck the current grant every time. Define whether fresh proof of the long-term key is required. |
| Default hybrid preference and alternate backend | Confirmed in [features](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/Cargo.toml#L149-L165). The ring path uses Noq's hybrid implementation with RustCrypto ML-KEM. Iroh's packaged lock has 0.3.4. The fresh build resolved [0.3.8](https://docs.rs/crate/ml-kem/0.3.8), which explicitly reports no independent audit. Review the exact locked implementation and backend before release. |
| Empty builder, relay and lookup defaults | Confirmed. [Empty](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint.rs#L193-L240) also starts with wildcard IP transports and no mandatory crypto provider installed. Set that provider explicitly. Avoid N0 presets and clear default IP transports when constraining binds. |
| Mapping and key logging | [Mapping](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/portmapper.rs) defaults on with the feature. Explicit Disabled or compiling it out disables it. Key logging is opt-in via the builder and SSLKEYLOGFILE. Check the final application's unified features and tracing configuration. |
| Incoming verdicts and after-handshake veto | Confirmed with the limitations in finding 3. Router filtering is not installed by a manual endpoint accept loop. Apply equivalent checks there. Count pending handshakes through completion, timeout and cancellation. |
| Remote ID, exporter and early data | Confirmed in [connection.rs](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint/connection.rs). Skipping `into_0rtt` avoids early application access. TLS still enables early data. Require a fresh server contribution and a completed admission exchange before accepting effects. Test resumption after removal. |
| mDNS outside core, two formats | Confirmed by both packages. The proposed adapter compiled on macOS. See finding 2 for its limitations. |
| Fixed port fallback | Incorrect as library behavior. A second required [bind](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint.rs#L345-L374) to a busy loopback port failed. Retry explicitly on address-in-use with port zero, or report a collision. Advertise actual socket addresses per family. A phone with only a stale port and no multicast needs a way to refresh routes without resetting trust. |
| Stream priority | Confirmed. [SendStream::set_priority](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq/src/send_stream.rs#L217-L235) succeeded. Set priority before writing. It cannot reorder a large projection already ahead of a receipt on the same stream. |
| Tailscale and link-local coverage | [Interface collection](https://github.com/n0-computer/net-tools/blob/900a2e64d244f21bbf0dfd610506d511fae5a45a/netwatch/src/interfaces/netdev_impl.rs#L181-L247) can include a visible, up Tailscale IPv4 interface. IPv6 link-local is omitted and ULA is a fallback. Verify actual routes on each OS. Do not promise link-local recovery. |
| Tauri barcode and updater support | Confirmed in the [official matrix](https://github.com/tauri-apps/plugins-workspace/tree/v2#plugins-found-here). With D9, put a signed matching APK and a trusted local release URL template in the release gate before desktop auto-update. Handle incompatible ALPN before hello, when no remote app version may be available. |

**Loopback results.** With Iroh defaults off and `tls-ring-ml-kem`, I retained only `NamedGroup::X25519MLKEM768` in the provider and required exactly one group. Two consecutive connections reported that group on both sides, authenticated the expected IDs and produced matching exporter bytes. A classical-only endpoint failed against the restricted one in either direction. Read `Connection::handshake_data()`, downcast to the matching `noq::crypto::rustls::HandshakeData`, and inspect `negotiated_key_exchange_group` in integration tests. Iroh's convenience accessor is crate-private and test-only.

**Mobile results.** A Rust library referencing endpoint bind and close linked for arm64 Android (NDK 28.2, API 26) and arm64 iOS with each backend separately. The default iOS link failed on `___chkstk_darwin` with mixed deployment targets. Both passed with `IPHONEOS_DEPLOYMENT_TARGET=15.0`. This was a build check, with no mobile execution, Tauri shell or mDNS plugin.

**Mobile dependency conflict.** Even with Iroh defaults off, the Android target feature tree includes Hyper's server feature through [iroh-relay](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh-relay/Cargo.toml#L34) and Tokio process support. [Netwatch's Android route lookup](https://github.com/n0-computer/net-tools/blob/900a2e64d244f21bbf0dfd610506d511fae5a45a/netwatch/src/interfaces/linux.rs#L103-L141) attempts to invoke the system IP tool. The literal dependency prohibition fails. Neither feature establishes that an HTTP server runs or that a peer can spawn a process. Choose explicitly between replacing these dependencies and testing a narrower product rule. Under the latter, ban owner, database, PTY and agent dependencies, audit allowed OS probes, inspect registered commands and verify there is no reachable application listener or owner operation. UDP sockets for dialing and discovery still exist.

For Android 17 apps targeting API 37+, account for [local network permission](https://developer.android.com/privacy-and-security/local-network-permission) including raw UDP. [NsdManager](https://developer.android.com/reference/android/net/nsd/NsdManager) multicast management depends on platform version. Test the actual Rust or native path. On iOS, [TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy) requires local network access and a multicast entitlement for raw multicast. Ordinary Bonjour with declared service types has different requirements.

## Answers to the audit checklist

| # | Assessment and remaining evidence |
| --- | --- |
| 1 | Link ALPN can prevent application dispatch to unknown keys. Pair ALPN necessarily exchanges bounded ceremony data with unknown keys. Keep workspace, capabilities, agent directory and all application streams behind mutual admission. Test both directions. |
| 2 | Unproven. Require an active matching attempt for any pairing prompt or persistent trust change. Never persist unknown discovery traffic. Remove the current [lazy inbound setup trigger](../../../apps/desktop/src-tauri/src/peers.rs) with the SSH inbox. Test that unrelated traffic cannot wake the vault. |
| 3 | Conditional. Bind the authenticated client explicitly and specify the complete transcript and one-attempt state machine. See finding 4. |
| 4 | QR connection binding is viable. Destruction, screenshot exposure, failed writes and interrupted enrollment need the lifecycle in finding 4. |
| 5 | Insufficient. Require the reservation barrier and crash recovery in finding 6. Include pending approvals, terminal writes and stale roster saves in race tests. |
| 6 | The initial source check cannot prove the path or peer's network membership. See finding 3. |
| 7 | Defaults can return through dependencies. Restrict construction to one private factory, test final feature trees, resumption and log settings, then capture actual traffic. |
| 8 | No mobile allowlist exists yet. Current owner dispatch grants the broad actions listed above. Verify forbidden stream directions and absence of mobile agent routes independently of mobile UI. |
| 9 | No new decoder exists. Unspecified bounds include invitation and hello fields, route lists, tags, length prefixes, agent batches, deltas, conversation pages and aggregate in-flight buffers. Enforce limits before allocation, checked arithmetic, timeouts, per-peer and global budgets. The old wire (former `packages/reverie-peer/src/wire.rs`) caps bytes but some row counts are checked after deserialization. Keep 1 KiB old hello as a reference, 8 MiB / 50,000 projection rows, 8,192-byte prompt, 128 KiB input, 3 MiB binary batch, 1 MiB history and 64,000 cells. Preserve 1,024 registrations, 64 pending agent events and 32 KiB messages. [Workspace](../../../packages/reverie-peer/src/lib.rs) lacks the blanket strict-field annotation assumed in the plan. |
| 10 | No guarantee. Iroh traces [direct addresses](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/remote_map/remote_state.rs#L1141) and the [app panic hook](../../../apps/desktop/src-tauri/src/crash_log.rs) records panic text. Filter dependency logs, redact Debug and errors, and search dev and release diagnostics with synthetic markers after failures. No live user logs were examined. |
| 11 | Untestable until Conversation exists. Ship text-first rendering, no automatic resource fetches, explicit safe links, no arbitrary command dispatch and negative tests with hostile content. Verify production CSP and IPC permissions in the installed app. |
| 12 | The strict dependency claim fails in the standalone Android tree. Verify the final application separately as described above. |
| 13 | No integration lock or named security owner yet. Lock each shipping graph, review feature changes, run advisory checks in CI and assign a release maintainer to [Iroh advisories](https://github.com/n0-computer/iroh/security), Noq, TLS, mDNS and crypto updates. Verify a coordinated signed mobile and desktop patch before launch. |

## Recommended order

1. Prove private path handling, invitation bootstrap and mobile discovery on hardware. Resolve the dependency policy. Pick ports after collision and firewall trials. Record packet captures and permission-denied behavior.
2. Review the ceremony and durable-state design before implementation. Build the generic crate against two consumer examples. Inject crashes at each persistence and acknowledgement boundary. Race cancel, simultaneous dial, reconnect, re-pair and removal. No application data may escape an incomplete attempt.
3. Port the existing paired runtime tests (former `packages/reverie-core/src/peer/worker/tests.rs`) to the new transport. Add early and duplicate streams, a frozen viewer with healthy transport, history during resize, delayed receipts, runtime restarts and owner takeover. Keep SSH until installed Mac and Windows builds pass both directions.
4. Verify Android QR, keys and backup exclusions, lifecycle, soft keyboard and WebGL2 performance. Treat Conversation and release compatibility as separate acceptance gates. Run the final security review before broad enablement.

The checks above establish source behavior and selected build properties. Real LAN and Tailscale captures, firewall prompts, mobile runtime behavior, cryptographic protocol review, application integration, fuzzing and platform latency measurements remain open.
