# Device links: Iroh transport, pairing and mobile clients

[Decision record](README.md) · [Remote operations](connections.md) · [Platforms](platforms.md) · [Implementation plan](device-links-implementation.md)

Design of record, 2026-12-13, third revision. The [installed trial](device-links-evidence.md#wp5-installed-desktop-trial) used the temporary `device-link` feature. Following owner approval, the desktop now uses direct links for all device connections. The application operations in [connections.md](connections.md) stay in place.

This revision reconciles the original plan with the [revision 2 architecture proposal](device-links-architecture-proposal.md) and the reviews behind it. Read the documents in this order of authority:

1. This document: what is being built and why.
2. The [implementation plan](device-links-implementation.md): the order of work, gates and tests.
3. The [architecture proposal](device-links-architecture-proposal.md): rationale and source evidence for the admission, pairing, revocation and resource rules adopted here.
4. The reviews: [first audit](device-links-audit.md), [reuse audit and dispositions](device-links-reuse-audit.md), [proposal audit](device-links-proposal-audit.md), [architecture review](device-links-architecture-review.md). They are evidence and history.

Where they differ, the lower number wins. [Audit record](#audit-record) lists what was adopted.

## Summary

1. Replace SSH with [Iroh](https://docs.iroh.computer) (QUIC, TLS 1.3, devices identified by public key) for every device link: desktop to desktop and phone to desktop.
2. Connect directly over the local network or the user's Tailscale network. No Iroh relay servers, no hosted lookup service, no automatic router port opening.
3. Build one application-independent Rust crate, `device-link`. Its public surface is a generic pairing facade. The Iroh driver inside it is private. Discovery is optional.
4. Pair every device the same way: one device shows an invitation (QR code or copyable text), the other imports it, both screens show a matching number, and both users confirm.
5. Rebuild the Reverie device protocol on separate QUIC streams with pushed terminal frames. This removes the polled, single stream exchange that makes remote typing lag.
6. Build phone and tablet clients with Tauri v2 mobile, reusing the React shell and the WebGL2 terminal renderer. Mobile devices view and control sessions. They never run agents.

## Decisions

| # | Decision | Source |
| --- | --- | --- |
| D1 | Tauri v2 mobile is the mobile UI stack. No separate native or React Native client. | Owner |
| D2 | Iroh replaces SSH for all device links. SSH stays the default in development builds until installed Mac and Windows builds pass the cutover gate on the new link, then it is removed. | Owner |
| D3 | First target is direct connections on one LAN or over Tailscale. No Iroh relays. Tailscale may relay inside its own encrypted network. That is the user's network choice. | Owner |
| D4 | mDNS is on for reconnecting to devices that are already paired. It plays no part in pairing. Keep the stock adapter with the [I9 exception for its internal cache](device-links-evidence.md#owner-decision-on-the-mdns-cache). | Owner |
| D5 | A paired device has full session control. No per-device permission levels. | Owner |
| D6 | No biometric or app lock in the mobile client. The device's own lock screen is the protection. | Owner |
| D7 | A paired device can start sessions in dangerous (Bypass) mode and control them. | Owner |
| D8 | A lost or stolen device is handled by removing it from the other device's list. No further layers. See D23 for the limit of that claim. | Owner |
| D9 | Peers must run the exact same app version. Version negotiation is deferred. | Owner |
| D10 | Push notifications are an open gap. Not designed here. | Owner |
| D11 | Android ships first, as an APK attached to GitHub releases. iOS follows. Desktop releases ship independently. | Owner |
| D12 | The Iroh layer is a standalone reusable crate, `device-link`, in `packages/device-link/`. | Owner |
| D13 | Post-quantum hybrid key exchange is required, not only preferred. The negotiated group is checked on every connection. | Verified by probe |
| D14 | No Noise layer. Iroh's TLS handshake authenticates both device keys. | Design |
| D15 | One pairing ceremony for all devices: invitation plus matching number. Pairing by a compared code alone is cut. | Design |
| D16 | The address filter is exposure reduction. The trust list is the security boundary. This design does not promise that traffic stays on private networks. | Design |
| D17 | ML-KEM stays on Iroh's default pure-Rust implementation for the prototype. If ML-KEM loses its mathematical strength, the hybrid keeps classical protection. An implementation defect in that code is a different risk and could affect more. Choose the production backend after testing. | Design, narrowed in review |
| D18 | The Conversation view is a separate feature with its own acceptance gate. The first phone release is a session list and terminal control. | Review |
| D19 | One crate. The driver stays private and pairing is a module, so the transport can be extracted later if a second real consumer proves compatible. No shared repository, package split or migration of the sister application now. | Owner |
| D20 | Stock Iroh. No fork or vendored patch for Reverie. Retained endpoint state is handled with rate limits, counting and endpoint replacement, and by tracking upstream. | Review |
| D21 | Both sides confirm a pairing. Two desktops both confirm the number, as the current build does. A phone confirms the desktop it is joining and the desktop grants. Importing an invitation is not consent by itself. | Proposed, owner may override |
| D22 | An interrupted pairing is finished only on its original connection. Any interruption means pairing again. No completion exchange after a reconnect. | Proposed, owner may override |
| D23 | Removal takes effect in the running app immediately. It survives a restart once the write is confirmed. If the write cannot be confirmed, access stays suspended, the user is told, and the old grant could return after a restart. | Proposed, owner may override |
| D24 | The new transport is built behind a Cargo feature until the cutover gate passes. No runtime dual stack. | Design |

## Why replace the SSH link

The earlier prototype required a separate OS login and working SSH keys. It multiplexed projections, commands, history and frames on one ordered byte stream. A history read could delay the next keystroke. The viewer polled again 30 ms after a completed exchange and the owner ran a 150 ms hub loop. Direct links replace that machinery with invitation pairing and separate streams. See the [installed latency comparison](device-links-evidence.md#installed-input-to-echo-under-load).

## What Iroh provides and what it leaves to the application

Iroh proves which key is on the other end of a connection and encrypts the traffic. It has no concept of pairing, a trusted device list, or revocation. Its documentation states that tickets are optional, reusable address bundles, and it points applications to endpoint hooks plus a dedicated authentication protocol for access control. The pairing lifecycle is the application's job. The crate in this design packages it once.

### Verified facts

Checked against Iroh and Noq 1.7.0. "Source" means read in published source or documentation. "Probe" means a reviewer built and ran it outside this repository. Probes ran on loopback on macOS. None ran on a phone.

| Fact | How |
| --- | --- |
| Each endpoint has an Ed25519 secret key. Its public key is the `EndpointId`. Both sides authenticate with raw public keys. | Source |
| `Endpoint::connect` needs the destination's endpoint ID. A bare address cannot be dialed. | Source |
| With the provider restricted to X25519MLKEM768, two endpoints connect and report that group on both sides. A classical-only peer fails in either direction. The group is readable through `Connection::handshake_data()`. That data does not say whether the handshake was full or resumed. | Probe, source |
| TLS 1.3 exporters cover the transcript through the server's Finished message. They do not cover the client's key. | Source (RFC 8446) |
| A client can send early data on a resumed connection. A server that waits for the handshake and never calls `into_0rtt` still reads those bytes, with the stream's early-data flag false. | Probe (reported, not reproduced here) |
| QUIC orders bytes within one stream only. Streams are not ordered against each other. | Source (RFC 9000) |
| The default ML-KEM implementation (RustCrypto `ml-kem`) reports no independent audit. | Source |
| `Builder::empty()` has no relays and no lookup services. It still binds wildcard IPv4 and IPv6 sockets and installs no crypto provider. | Source |
| Router port opening (UPnP, NAT-PMP, PCP) is on by default. A dependency that requests Iroh's default features turns the feature back on. | Source, probe |
| A connection is registered inside the endpoint before `after_handshake` can reject it. Each fresh remote key adds address map entries that nothing removes, and holds a state actor for at least 60 seconds of idle time. | Source, probe (entry counts only, memory not measured) |
| Noq's listener defaults allow 65,536 pending attempts, 10 MiB per attempt and 100 MiB of buffered data in total. These apply before any per-accept configuration. | Source |
| `IncomingFilter` can accept, retry, reject or ignore an attempt before the handshake. It runs in the router's accept loop only. Version negotiation happens below it. It does not control outbound paths. | Source |
| NAT traversal and multipath are always on. | Source |
| `write_all` can hand off a prefix of a frame before it is cancelled. Dropping a send stream can finish it. | Source |
| A `keylog` option writes TLS secrets to `SSLKEYLOGFILE`. Iroh's tracing logs direct addresses. | Source |
| A fixed port that is busy makes the bind fail. There is no automatic fallback. | Probe |
| `SendStream::set_priority` works. It must be set before writing. | Probe |
| Interface collection can include an up Tailscale IPv4 interface. IPv6 link-local addresses are omitted. | Source |
| `iroh-mdns-address-lookup` (from the Iroh authors) exposes `advertise(false)`, `service_name`, `addr_filter` and `subscribe`. | Source |
| A library using endpoint bind and close links for arm64 Android (API 26) and arm64 iOS. iOS needs a deployment target of 15.0. | Probe (link only) |
| With defaults off, Iroh's Android dependency tree still includes an HTTP server feature and process support. | Probe |
| Upstream tracks the retained mapping growth (issue 4293, pull request 4723) and validation before registration (issue 3535). Neither had shipped at review time. | Source |
| Tauri's barcode scanner plugin supports Android and iOS. Tauri's updater plugin does not support mobile. | Source |

## Architecture

```text
Reverie (or another pairwise app)
  UI, product rules, storage adapters, receipts, terminal leases, agent routes
        |
  device-link (one crate)
    PairedNode   public pairing facade
    pairing      ceremony, trust list, admission, removal
    discovery    optional, untrusted route hints
    driver       private: endpoint, screening, budgets, bounded I/O, the gate
        |
  Iroh and the OS
```

| Owner | Sole responsibility |
| --- | --- |
| Driver (private) | Use of the protected identity, endpoint construction, registered protocol and direction checks, transport budgets, bounded I/O, native shutdown. It provides the reservation gate. It never issues a grant and never chooses which connection wins. |
| Pairing module | The trust list writer, the ceremony, durable decisions, pairing and connection generations, the revoker, resolution of simultaneous dials, and mutual acceptance. |
| Discovery (optional) | Bounded, disposable route candidates tagged by network generation. It never touches trust. |
| Application | Identity and trust storage adapters. Validation of enrollment data and prefaces. What a paired device may do. Consent UI. The reservation at each local handoff. Receipts, terminal leases and agent routes. |

The crate trusts the local process and its adapters. It treats remote messages, names, roles and discovery results as claims.

Dependency rules:

- `device-link` depends on Iroh, an optional mDNS lookup crate and small utility crates. It never depends on a `reverie-*` crate, Tauri, a UI or a storage engine.
- `reverie-peer` keeps the protocol types, stream codecs and viewer state. The SSH client, Noise channel and `snow` dependency were removed at cutover.
- The mobile app uses `reverie-peer` and `device-link` for connections. It can use `reverie-speech` for local dictation. Only the resulting text crosses the link as a terminal paste. It must not compile `reverie-core`, `reverie-persistence`, `portable-pty`, Ghostty or any agent code. Iroh itself brings in an HTTP server feature and process support, so the rule is: no owner, database, PTY or agent dependency, no registered Tauri command outside the viewer set, no application listener, and a review of the OS probes Iroh's network watcher runs on Android.
- Iroh uses Tokio. The crate takes a caller-provided runtime handle. The desktop owns the runtime. Blocking vault, file and SQLite work runs off the async workers behind bounded queues.

### The reusable crate

The crate answers one question for its consumer: which paired installation owns this live, revocable byte stream? The consumer decides what that installation may do.

The only public client is the pairwise facade. There is no public policy trait, raw Iroh builder, exporter, private key getter or unmanaged stream. Before the API is frozen, a small second consumer with no Reverie dependency (a camera that dials and a receiver that accepts) is built against the public API only.

| Interface | Required behavior |
| --- | --- |
| `PairedNode::start` | Takes a tokio handle, namespace, roles, network policy, a protected identity source, an atomic trust store, optional discovery and the application's validators. Returns the node and one bounded link receiver together, so an immediate reconnect cannot be missed. |
| `host`, `join`, `review`, `approve`, `decline`, `cancel` | Only a local action creates an attempt. The host gets bounded invitation bytes. Review returns the peer's name, its validated enrollment data, the matching number and an expiring, single-use token. Retain attempt-specific progress before asking for a decision. A vote does not establish a save. Dropping a waiter neither casts a vote nor undoes a commit. Report local durability and peer confirmation separately. |
| `LinkContext` | Immutable peer ID, pairing ID, connection ID and the approved application binding. A reconnect changes the connection ID. Pairing again always changes the pairing ID. Consumers match by pairing and revalidate on dequeue and on use. |
| `Link` | Typed, bounded stream kinds with role, direction and count checks. No native handle. |
| `try_reserve` | Runs one short synchronous closure only while this exact grant and connection are live. It cannot be saved for later. |
| `remove(pairing_id)` | Rejects stale targets. Reports durable removal, local suspension and incomplete cleanup separately. |
| Status and shutdown | Revisioned snapshots for UI, independent of the link receiver. Closing the receiver releases undelivered links. Shutdown completes only after native work has stopped. |

Identities are four distinct opaque types: `PeerId` (the device key), `PairingId` (changes when the same device pairs again), `ConnectionId` (changes on every reconnect) and `AttemptId` (one pairing attempt).

Keys, storage, discovery and protocol identifiers are scoped to the application and release channel. The identity source distinguishes missing, locked and corrupt. The crate validates the public ID after loading a seed and never provisions a replacement key over surviving grants.

### Endpoint configuration

All of this lives in the driver's private factory. The final application's unified feature tree is tested, because a dependency can turn Iroh defaults back on.

| Setting | Value | Reason |
| --- | --- | --- |
| Builder | `Builder::empty()`, never an N0 preset | No relays, no hosted lookup. Nothing is published outside the local network. |
| Cargo features | No defaults. The ML-KEM TLS feature only. | Removes port mapping and metrics from the build. |
| Port mapping | Also disabled in configuration. | A router port forward would expose the listener to the internet. |
| Crypto provider | Set explicitly, with X25519MLKEM768 as the only group. The negotiated group is read and checked on both sides of every connection. Missing data fails closed. | D13. |
| Early data and resumption | Never call `into_0rtt`. Turn off server early data and session tickets if the public API allows it. Either way, freshness comes from the admission exchange, not from TLS settings. | A peer can send early bytes that the server cannot tell apart. See [Admission](#admission). |
| Datagrams and unused protocols | Off. | Nothing uses them. |
| Key log | Always off. Iroh's tracing is filtered so addresses do not reach diagnostics. | Secrets and addresses must not land on disk. |
| ALPNs | One for pairing and one for links, both carrying the application, channel and wire version. | Dev and production never talk to each other. A pairing connection can never become a link. |
| Sockets | Clear the default transports and bind one address per family on a fixed port per channel. On address-in-use, retry with port zero and advertise the real port. Device Link binds only while a pairing attempt is open or a paired device is active. With neither, it closes its sockets and stops discovery. | Saved routes stay valid. Separate desktop services use loopback for local communication. |
| Idle timeout and keepalive | Proposal: keepalive 5 s, idle timeout 15 s. Measure before fixing. | Detects a dead path. It is not the viewer lease. |
| Mobile role | Either paired device can reconnect. A viewer browses without announcing. | A phone can receive a link from a paired computer without hosting invitations or serving a workspace. |
| iOS | Deployment target 15.0. | The link fails with mixed targets. |

### Identity, secrets and the trust list

Each installation and channel has one Ed25519 key. Iroh needs the seed in process memory, so it cannot be a hardware-only key. The existing Noise key (X25519) is a different key type and is not reused.

| Platform | Storage |
| --- | --- |
| macOS | Login Keychain through the existing [vault](../../../apps/desktop/src-tauri/src/peers/vault.rs), under a new item name. |
| Windows | User-scoped DPAPI through the existing vault. |
| Android | Key file in app-private storage, encrypted with an AES key held in the Android Keystore. Excluded from cloud backup and device transfer. |
| iOS | Keychain, this-device-only, not synced to iCloud. |

A missing key with a non-empty trust list fails closed, as today.

A trust list entry holds the local identity it belongs to, the peer ID, the pairing ID, the approved transcript digest, the application binding and its uniqueness key, the state and a deadline while incomplete. States are pending, committed, active. Only active authorizes anything. Every transition is one revision-checked transaction through a single writer. Routing hints and last-seen times are stored separately, so a late hint write can never recreate a removed entry.

The trust list must stay out of ordinary backups. On macOS and iOS, Reverie sets and checks [the Apple backup exclusion](https://developer.apple.com/documentation/foundation/urlresourcekey/isexcludedfrombackupkey) on the installation directory before opening trust storage. The directory also holds removal records, staged writes and saved routes. On Windows, the per-user trust directory lives under local app data, outside the [default File History folders](https://learn.microsoft.com/en-us/windows/win32/api/fhcfg/nf-fhcfg-ifhconfigmgr-addremoveexcluderule) and [Windows Backup folders](https://support.microsoft.com/en-us/windows/experience/backup-recovery/windows-backup-settings-catalog). A custom backup of local app data or a disk image can still include it. Android disables application backup.

Desktop builds never import trust from the earlier development layout in `session-hosts`. A user who paired with that build needs a fresh invitation. Older files are left alone. A workspace-only restore on a new installation starts unpaired. If the list remains but its key is missing, Reverie offers an explicit reset before re-pairing. If the identity and list disagree, Reverie refuses the list and offers a retry. It cannot detect a rollback of the entire installation, including the original identity.

Two Reverie-specific points sit above the crate:

- **Machine identity.** Reverie keys receipts and stores by a machine UUID. During pairing, Reverie's validator checks both machine UUIDs and device kinds before the user reviews anything, and returns a canonical binding and a uniqueness key. The crate stores them in the same transaction as the grant and rejects self-pairing and collisions with pending or active entries. A reconnect validator cannot repair a mismatched grant.
- **A separate Reverie secret.** Today the pairing private key is also passed to [LaunchGrant](../../../packages/reverie-core/src/peer/launch.rs) for protected digests and revisions. Reverie gets its own random, owner-only secret in the vault, outside the crate. Losing or rotating it invalidates outstanding offers and decisions and never affects trust.

### Finding a paired device

One address policy applies to every source of addresses: invitations, resolved host names, mDNS, saved routes, addresses learned from a peer, and binds. It normalizes IPv4-mapped addresses, validates ports and scopes, removes duplicates, caps the count and expires old entries. Loopback is excluded outside tests.

1. **Saved routes.** Desktop and mobile use the same tracker in `reverie-link`. It saves the observed address of an admitted outgoing link and the latest address set supplied by the paired device. An incoming source port need not accept dials. The private file `link-routes.v1` is keyed by pairing ID, separate from the trust list. Its second format reads the first format as one observed route per grant. On startup, wake, network change and at ten-minute intervals, the tracker offers the saved set as untrusted hints for current grants only. Removal drops the set. Every dial pins the expected public key and requires full fresh admission even when the IP is unchanged.
2. **Hints from the peer.** A listening peer reports up to 16 current policy-allowed addresses after admission and sends a replacement when they change. The report carries the recipient’s fresh receive value and connection ID on the private negotiation stream. An empty set withdraws earlier peer claims. A report cannot change trust or withdraw an independent observation. The active list holds at most 16 candidates per peer. A reconnect tries up to four native handshakes staggered by 250 ms with one candidate proceeding to admission. The first candidate rotates on failure.
3. **mDNS (optional).** A desktop announces only while it has at least one active paired device. A phone browses and never announces. Desktop and Android use stock `iroh-mdns-address-lookup`. Apple viewers use the system Bonjour browser for the same namespaced service. Desktop publishes a constant TXT value so Bonjour can resolve its SRV record. The viewer resolves only paired installation IDs. See the [Apple local network guidance](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy). For each paired device, use the most recent advertised address set in the matching application and release channel. Normalize and deduplicate the addresses, cap the candidates, and withdraw omitted multicast hints. Preserve independently supplied hints and the last successful route. Expire unverified hints after ten minutes. When the OS reports a network change, invalidate the old network generation and restart discovery even if the addresses look the same. The [stock subscriber](device-links-wp3-followup.md#address-withdrawal-follow-up) does not identify the receiving interface.
4. **Route refresh.** A device holding only a stale route on a network without multicast imports a fresh invitation from the same host. If the peer ID is already trusted, this updates routes and never changes the grant.

Discovery supplies candidates for a known peer ID only. It never writes trust, never replaces a saved ID, never starts pairing and never triggers unbounded redials. A false address can only send a dial to the wrong place, where the key check fails. Packets can therefore reach an attacker-supplied address before authentication.

### Admission

No application handler runs and no application data moves until every step has passed. The driver enforces the local checks in step 1. Steps 2 to 6 belong to the pairing module.

1. **Screen and authenticate.** Before accepting: route policy, address validation, and caps on rate, concurrency, time and bytes, per source and overall. Outgoing dials pin the expected key. After TLS completes: check the registered ALPN, the direction, both roles and the negotiated group.
2. **Separate purposes.** The pairing ALPN accepts only its own bounded codec, and only for an attempt this device opened. The link ALPN requires an active, exact grant. There is no exception for pending keys. Each connection has one control stream with exact, state-specific decoding. Extra fields, trailing bytes and duplicate control streams are rejected.
3. **Establish freshness.** The dialer opens the control stream with a bounded greeting. Each receiver issues a fresh random challenge after TLS completes. Nothing that has an effect (a proof, enrollment data, consent, a link decision) is processed until the peer has answered with a value bound to that challenge, this completed connection, the purpose, the direction and both keys. Bytes queued earlier cannot claim an attempt, wake the vault, raise a prompt or authorize work.
4. **Select and validate.** Each side compares its own stored pairing ID with what the peer states. Echoing the peer's value would hide a stale record. A sole successful dial in either direction is kept. Competing opposite dials are resolved by key order. The winner gets a fresh shared connection ID. The application's preface is checked here: for Reverie, the bound machine ID, the device kind from the local record and the exact app version (D9).
5. **Exchange acceptance.** Each side sends an authenticated acceptance of the same canonical transcript: challenges, namespace, protocol, both keys in role order, pairing ID, connection ID and the application preface digest. A side delivers the link only after it has received and verified the peer's acceptance and rechecked its own grant. This proves what the peer stated. It cannot prove the peer received the last message or is still online.
6. **Admit streams.** After step 5 each receiver releases a fresh, direction-specific admission value on the control stream. Every incoming stream must open with it, plus the connection ID, stream kind and direction. Streams that arrive early, are duplicated, or carry an unknown kind are reset. A mutation is never replayed to make up for a reset.

For an exact grant and valid machine binding, the listener returns its own preface even when the app versions differ. Both devices can then report the mismatch from their own version check. Other policy rejections withhold the reply. Neither side sends acceptance on a local mismatch.

Handshake and preface time is limited. Trust is rechecked on every connection. An incompatible wire version fails at the ALPN, before any greeting, so the UI must explain that case without a remote version string. A closed connection by itself says nothing about removal.

The [wire document](device-links-wire.md) contains the vectors. The [Gate B evidence](device-links-evidence.md#gate-b-closed) records the review and the boundaries of its verification.

### Supervision

- Either side can dial an existing pairing, including a desktop reconnecting to a running phone or tablet. This does not wake a suspended app. The owner approved separating connection direction from viewer permissions on 2026-12-14. Late close events from a losing connection are ignored.
- Redial with backoff and jitter. For automatic reconnects between two listeners the larger key gives the smaller key a two-second head start. Either can still dial. An explicit retry skips the delay. A discovery sighting or a wake event triggers one prompt attempt, not a loop.
- A phone that the OS suspends stops answering. The desktop sees the path die at the idle timeout. The agent keeps running.

### Removing a device

Closing the connection is not enough, because work may already be queued.

**One gate per grant.** The driver supplies one private gate for each pairing generation. The pairing module holds its only revoker. Every link handle refers to that gate and carries its own connection ID. A new winning connection invalidates the previous one under the gate. Pairing again creates a new gate. An old handle is never refreshed into a new grant.

1. Wait for capacity outside the gate.
2. Take the gate, check that the exact grant and connection are still live, and perform one bounded, nonblocking step: one native write poll for a limited slice, one stream finish, or one local queue insertion. Release at once, including when the step is pending. Never await, block or run arbitrary code under the gate.
3. Reserve again on every wake, on the next slice and before finish.
4. Revocation takes the same gate. Once it returns, no earlier reservation is executing and none can begin. A handoff that already completed can still take effect.

Abandoned streams are reset explicitly, because a dropped stream can finish and a cancelled write can leave a prefix. Receivers act only on complete, bounded frames. Senders distinguish "definitely unsent" from "possibly sent".

**In Reverie.** Each irreversible step (a terminal command, a one-time tool decision, an agent delivery, a command commit) is accepted at a bounded, ordered local queue. The work is prepared outside the gate. The view, run, attachment and grid are validated under the existing owner locks, and the grant gate is taken last for a nonblocking insertion. The writer performs IPC after all locks are released and revalidates the run before sending. A command accepted before removal may finish. The old transport race was reproduced before cutover. The [direct owner](../../../packages/reverie-core/src/peer/link/terminal.rs) checks authority at insertion. The [ordering tests](../../../packages/reverie-core/src/peer/link/tests/terminal.rs) cover removal on both sides of acceptance.

**Durable removal.**

1. Fence the grant: block new reservations.
2. Commit the removal, serialized with every other trust list writer.
3. Revoke the gate. Cancel pending dials, close links, release terminal control, retire agent routes and clear cached views.
4. Report the result.

The store reports committed, definitely failed or unknown. On either failure, access stays suspended for the life of the process and the UI says removal is unconfirmed. A definite failure permits another removal of that exact pairing ID without reopening its gate. A failure preparing the private temporary journal is definite. Once publication starts, a lost result requires inspection. On an unknown outcome, competing writes stop until the record has been inspected and durability reestablished. A restart with no durable evidence of the request cannot be told apart from a restart before removal (D23). Removal stops further link operations. It cannot undo finished work or recall delivered data. The other device may say "removed by the other device" only after a confirmed refusal.

## Pairing

Pairing is the only path by which an unknown key becomes trusted. There is one ceremony. A desktop hosts. A phone always joins. Discovery never begins pairing.

**The invitation** is versioned and bounded. It holds the namespace, an attempt ID, the host's peer ID, a 128-bit secret, a capped list of policy-validated routes and an absolute deadline of about two minutes. It is shown as a QR code and as copyable text.

1. **Host opens an attempt** from Add a device. One attempt at a time.
2. **Joiner imports the invitation** and dials the host's peer ID on the pairing ALPN. Iroh refuses any device that does not hold that key. The joiner staggers native handshakes by 250 ms, with at most four in flight within the invitation deadline. It cancels and drains the other attempts before starting freshness on a single connection.
3. **Freshness.** Both sides exchange challenges as in [Admission](#admission) step 3.
4. **Joiner proves the secret.** It sends its name, its enrollment data and an HMAC keyed by the secret over a pairing-specific exporter value, both authenticated keys in role order, the namespace, the attempt and the challenges. Proof processing is serialized. The first valid proof claims the attempt and the secret is cleared. A wrong proof for the current challenge ends the attempt.
5. **Enrollment is validated.** Both sides exchange names and bounded application data. Each application validates what it received before any review is shown. Reverie rejects its own machine ID, a collision with an existing entry and an unsupported device kind. A pairing reset preserves the machine ID. The pairing UI explains how to remove a stale entry on the other computer without identifying the cause of a generic remote refusal.
6. **Both screens show a matching number.** Each device commits to fresh randomness bound to the authenticated keys, namespace, attempt, method, roles, connection and exact enrollments. Both commitments must be fixed before either device reveals its randomness. Each device verifies the other’s opening before deriving six digits without bias from the [final transcript](device-links-wire.md#pairing). A failed exchange ends the attempt. Each screen shows the other device's name, what it will be allowed to do, and the number. The review token is bound to exactly what was displayed.
7. **Both users confirm** (D21).
8. **Both save, in order,** on the same connection:

| Step | Host | Joiner |
| --- | --- | --- |
| a | Assigns the pairing ID, saves pending, sends it | |
| b | | Saves pending, acknowledges |
| c | Verifies, saves committed, sends the decision | |
| d | | Saves active, sends a receipt |
| e | Verifies the receipt, saves active | |

9. **Both open a fresh link** and pass admission.

The pairing ID and transcript digest are bound into every save, decision and receipt message. A pending or committed entry authorizes nothing.

### Interrupted pairing

While the original connection is live, each side accepts only the next expected message within the original deadline. Duplicates have no effect. On cancel, expiry, connection loss or restart, any incomplete local entry is fenced and retired (D22).

| Interrupted after | Host | Joiner | Result |
| --- | --- | --- | --- |
| Before any save | Nothing | Nothing | Attempt forgotten. No access. |
| a | Pending | Nothing | Host retires it. No access. |
| b | Pending | Pending | Both retire. No access. |
| c | Committed | Pending | Both retire. No access. |
| d | Committed | Active locally | The host stays closed and retires its entry. The joiner lists a device it can never reach. It says so and offers removal. |
| e | Active | Active | Paired. A lost UI notification changes nothing. |

The writer stages a reversible replacement first. Immediately before the first irreversible storage action it obtains a single-use permit under the same lock that orders cancellation. If an interruption wins, discard the staged activation. If the writer wins, cancellation waits for the actual outcome. The lock is released before disk I/O. Report an active device by its pairing ID and offer removal. An uncertain write blocks further edits pending recovery. A request to cancel must never report a completed activation as cancelled.

The host records evidence of the receipt at step e. After step d the joiner shows an unconfirmed local save until it verifies the host's final notification and records that fact. This metadata write grants no access. A missing or invalid notification leaves the grant visible for removal, including on restart. Neither device resumes an interrupted exchange.

No receipt proves what the other device wrote to disk. A peer whose key was already approved could claim it activated without saving. It gains nothing it was not being given.

Rules:

- A late click, cancel, crash, failed proof, sleep past the deadline or restart never authorizes a later attempt. An attempt is never restored after restart.
- The attempt, cancellation, deadline and network generation are rechecked after every wait and inside every transition.
- The invitation and secret never appear in events, logs, persisted UI state or backups.
- No workspace data, capabilities or agent directory move on the pairing ALPN.

**What the number checks.** An invitation pins the key it contains. If a copy is claimed first, the original invitation cannot produce a second review. A substitute invitation pins a different host. If both copying and substitution happen, each intended device can be in a separate ceremony. Compare all six digits on the two intended screens. Decline if either number is missing or they differ. A peer can abandon an attempt and short numbers can coincide. The [independent v2 review](device-links-pairing-v2-review.md) checked the ordering and vectors. We make no numerical probability claim.

Pairing by a compared code alone, with no invitation, is cut (D15).

## Reverie protocol on streams

One connection per paired relationship. On a desktop pair each side is both owner and viewer. A phone is only a viewer: it gets no owner handlers and no agent directory. Both stream dispatchers enforce kind, direction and count. A kind or capability claimed by a peer never grants rights. The owner decides from its local record.

| Stream | Count | Carries |
| --- | --- | --- |
| Control | One per viewer direction | Commands, operation lookups, receipts |
| Projection | One per viewer direction | Capability snapshot and the allowlisted workspace view, pushed by the owner |
| Terminal | One per attachment | Attach, input, paste, resize, release and lease renewal from the viewer. Frames from the owner. |
| History | One per request, bounded in number | Row range request, row band reply |
| Agents | One per desktop pair, opened by the side with the smaller peer ID | Agent directory and ordered messages |

- **Receipts never queue behind bulk data.** Control and projection are separate streams for that reason.
- **Projection freshness.** Start with coalesced full replacements pushed when something changes. Live runs, approvals, adapter availability and folder eligibility can change without a workspace commit, so cover those sources and reconcile on a timer. Add deltas later, with a base revision and a full resync on any gap.
- **Delivery rules stay.** Keep the [outbox](../../../packages/reverie-peer/src/viewer/outbox.rs) transition to uncertain at transport handoff and the lookup by original operation after reconnect. Never replay a mutation, input or tool decision. Keep the [agent exchange](../../../packages/reverie-core/src/connection_service/paired/exchange.rs) runtime epoch, ordered acknowledgement, destination approval and route retirement.
- **Phone actions.** Under D5 and D7 a phone may send every owner action a desktop viewer can: create topic, launch (including Bypass), resume, edit, archive, stop and tool decisions. It has no agent messaging. The owner enforces this from the device kind it stored at pairing.
- **Version.** Exact app version match stays (D9).

### Terminal

- The owner pushes frames. Input is written to the stream as it is typed. No poll.
- **Control handoff.** The first instruction is `Attach` for an ordinary open or `TakeControl` for an explicit [handoff](connections.md#live-terminal-control). Both carry the same run, grid and fresh attachment ID. If another device controls the terminal, a plain open gets a single byte `0` in place of the first frame and the stream ends. Only an accepted replacement retires the previous controller. The desktop restores its own grid when the viewer releases control.
- **Viewer lease.** A QUIC connection stays alive while the viewer's WebView is frozen, because the transport sends its own keepalives. The viewer renews its attachment from evidence that it is active. The owner expires it on a timer and releases on stream reset, suspension or takeover. The [viewer epoch](../../../apps/desktop/src-tauri/src/peers.rs) stays local. A new connection never replays cached keys.
- **Resize.** Keep the host resize barrier. The viewer reports the generation of the full frame it has applied. The owner refuses input from an older generation.
- **History.** Each request has its own ID plus connection, run, attachment and grid generation. Replies that arrive after a resize or takeover are dropped.
- **Backpressure.** Keep the bounded frame queue (64 frames or 1 MiB) and fall back to a fresh full frame for a slow viewer. Bound outstanding history work, send buffers and pending UI bytes. Set stream priority before writing.
- **Latency.** Separate streams share congestion control and connection credit. One round trip per keystroke is the goal, not a given. See [input-to-echo measurements](device-links-evidence.md#installed-input-to-echo-under-load).

### Bounds

Every limit is enforced before allocation, with checked arithmetic, time limits and per-peer and global budgets.

- Carried over: 8 MiB and 50,000 rows per projection, 8,192-byte prompt, 128 KiB per text request, 3 MiB per binary batch, 1 MiB per history reply, grid bounds of 500 columns, 250 rows and 64,000 cells, 1,024 agent registrations, 64 pending agent events and 32 KiB per agent message.
- New: invitation, greeting, enrollment and preface fields, route lists, stream openers and aggregate in-flight buffers. Starting values are in the [implementation plan](device-links-implementation.md#budgets).
- [Workspace](../../../packages/reverie-peer/src/lib.rs) lacks strict unknown-field rejection. Add it. Some row counts are checked only after deserialization today. Check them before.

## Resource limits

A cap on handshakes in progress does not bound what the endpoint keeps afterward. On stock Iroh each fresh key that completes a handshake leaves map entries for the life of the endpoint and an actor for at least a minute, even when it is rejected. The listener's own queue limits are far larger than this application needs and apply before our code runs.

- Limit rate, concurrency, elapsed time and bytes per source and overall, from first packet through denial. Count connections that are unadmitted or still draining.
- Count rejected fresh keys per endpoint. When the count passes a budget, replace the endpoint: stop admission, invalidate old handles, drain, confirm the socket is released, and rebind with the same identity. Do it when no link is live where possible, and rate-limit it. A known peer must be able to reconnect afterward, including from a new address.
- Keep capacity reserved for outgoing dials to known peers.
- Measure actors, map entries and process memory on the pinned build through refusal, idle expiry, close and endpoint drop, and set the numeric budgets from that.
- Follow upstream issues 4293 and 3535. Credit only changes that are present and measured in the shipping build.

A LAN attacker can still degrade availability (T3). Unbounded retention is not acceptable.

## Saved workspace lists

The shared [pairing controller](../../../packages/reverie-link/src/pairing.rs) owns [device views](../../../packages/reverie-link/src/device_views.rs) on macOS, Windows, Android and iOS. A desktop can host its own workspace while viewing another computer. The current local roster determines which saved lists it can show. The [preview cache](../../../packages/reverie-link/src/previews.rs) stores a file per pairing in the channel's private device link directory, separate from the workspace database.

Each file contains a version, pairing ID, save time, project, topic and session IDs, names, parent relationships and agent labels. Session order preserves recency. Names can contain private text. The cache omits terminal contents, commands, approvals, activity states, launch policies, credentials and drafts. Saved rows stay read only and never supply a live count or command target.

A network drop keeps the list. A fresh workspace replaces it in full, including deletions. Unchanged lists renew at most hourly. The next check discards files over 2 MiB, future dates and lists at least seven days old. Only offline and connecting peers can expose a preview. Suspended and incompatible pairings lose their previews.

Local removal fences access and clears the preview, pending write and read markers. A confirmed reset checks that the installation and roster still match before clearing all saved lists for that channel. Re-pairing starts with a new ID. Removing a peer elsewhere prevents further access there but cannot erase data already delivered to a disconnected device.

## Mobile client

The [mobile apps plan](../mobile-apps.md) covers the apps, platform setup and responsive UI. This design fixes their boundary.

- **App.** `apps/mobile/`, Tauri v2, Android first. Its Rust side links `reverie-peer` and `device-link` and registers only viewer commands.
- **One frontend.** Every device runs the [same workspace shell](../frontend-architecture.md#workspace-shell). The ability to host local work determines available services. The viewport determines how paired navigation fits on screen.
- **First release.** Paired desktops, their sessions by state, and the terminal canvas with direct control. Taking control resizes the terminal to the phone's grid under the existing control rules. Flows are drawn in `Mobile Design.pen`.
- **Conversation view (D18).** Not part of the transport work. It needs an allowlisted paged view, per-adapter reply capability, run binding and uncertain-delivery rules. See the [structured session views](../structured-session-views.md) research.
- **What a phone cannot do.** Run agents, hold a workspace database, exchange agent messages, host a pairing, or serve owner requests.
- **Lifecycle.** The OS suspends a backgrounded app within seconds and the connection dies. On return the app redials, takes a fresh projection and reattaches. No missed-frame replay.
- **Android.** Apps targeting API 37 and later need the local network permission, including for raw UDP. Multicast receive depends on the platform version and on whether discovery runs in Rust or through the system service.
- **iOS, later.** Local network access needs a usage description. Raw multicast needs Apple's multicast entitlement.
- **Distribution.** APK on GitHub releases (D11). Tauri's updater does not cover mobile, so updates are manual. With D9, a desktop that auto-updates stops talking to the phone until the matching APK is installed. Desktop updates can ship before the matching Android download is available (owner decision, 2026-12-14).

Guardrails still apply on mobile: terminal cells are never React DOM, all text goes through Typography, and the app stays local-first with no account.

## Threat model

### What is protected

- The ability to drive agents. With D5 and D7 this equals running code as the desktop user.
- Terminal contents, which can hold source, secrets and prompts.
- Workspace names, titles and status.
- Device identity keys, the Reverie secret and the trust list.

### Trust assumptions

- Paired devices are fully trusted (D5). A compromised paired device controls the other. Once someone controls a desktop account, no isolation between its paired devices can be promised either.
- Software already running as the same OS user can drive agents directly. Defending the link against it adds nothing.
- The device lock screen protects an unattended device (D6). Theft is handled by removal (D8).

### Attackers in scope

A device on the same LAN or tailnet, an attacker on the network path, a remote internet host, another OS user on the same machine, someone who sees, intercepts or substitutes an invitation, a hostile peer including a paired client, agent output that carries hostile content, and a passive recorder of traffic who decrypts later. Crashes and partial writes are assumed.

### Threats and defenses

| ID | Threat | Defense | Left over |
| --- | --- | --- | --- |
| T1 | An unpaired device connects | Mutual key authentication, an active exact grant, freshness, mutual acceptance and stream admission before any handler runs | Pre-authentication code in the QUIC and TLS stack is reachable. A rejected peer can learn this device's direct addresses. See T12. |
| T2 | Connection from outside the local network | Port mapping off, no relay, source filter, and the trust list as the actual gate | The filter is not a boundary (D16). A device with a public or global IPv6 address is reachable at the QUIC layer. |
| T3 | Flooding and retained state | Address validation, per-source and global limits, counting of rejected keys, endpoint replacement | A LAN attacker can degrade availability and force reconnects. |
| T4 | Unwanted pairing attempts | Unknown keys reach only the pairing protocol, only for an open attempt, and only one connection can claim it | An attacker can spoil an attempt. The user starts again. |
| T5 | Impersonating the host of a genuine invitation | The invitation pins the host's key | None known. |
| T6 | Invitation copied, or a different one substituted | Single-use secret, short deadline, exclusive claim, number bound to both keys and the enrollment data, confirmation on both intended devices | A user who confirms without comparing. No probability is claimed before review. |
| T7 | Half-finished or concurrent pairing leaves trust behind | One attempt with atomic claim, entries that authorize nothing until active, the ordered save sequence, retirement on any interruption | A joiner left active against a closed host. It is shown and removable. |
| T8 | Early or replayed bytes cause an effect | Fresh challenge before any effect, acceptance bound to the live connection, admission value on every stream, client ticket cache disabled | Stock listeners may accept resumed connections. The [probe](device-links-evidence.md#1-server-early-data-tickets-and-resumption) could not reliably identify them. [Loopback tests](device-links-evidence.md#i2-assessment-and-gate-b-determination) show early data on both protocols has no effect. |
| T9 | Record now, decrypt later | X25519MLKEM768 required and checked on every connection | Authentication keys are classical Ed25519. The ML-KEM implementation is unaudited (D17). |
| T10 | Agent output attacks the viewer UI and sends input | Text-first rendering, no automatic resource fetches, explicit safe links, strict content security policy, Tauri command allowlist per app, no clipboard writes without a user action | Verify the production policy and IPC permissions in the installed app. |
| T11 | Malformed or oversized messages | Limits before allocation, exact decoding, bounded queues, budgets | Fuzz the codecs and the frame decoder. |
| T12 | Defect in Iroh, its QUIC fork, rustls or ML-KEM | Memory-safe Rust, no socket until devices are enabled, minimal features, one private endpoint factory, locked dependency graph, advisory checks in CI, a named maintainer for upstream advisories | The stack is younger than OpenSSH and we ship and patch it ourselves. This is the main cost of the change. |
| T13 | Identity key copied from a phone | Keystore-wrapped key in app-private storage, excluded from backup and transfer | A rooted or compromised phone. Accepted under the trust assumptions. |
| T14 | One paired device reaches another through a desktop | The protocol never forwards one peer's workspace or agents to another | See the trust assumptions. |
| T15 | A compromised desktop attacks a phone | The phone accepts links only for active pairings, runs no owner handlers and only renders bounded content | Renderer and decoder defects. See T11. |
| T16 | Lost or stolen device | Removal through the gate. Queued work is fenced, connections close, the key is refused. | Access continues until the owner removes it (D8). Delivered data cannot be recalled. An unconfirmed write may not survive restart (D23). |
| T17 | False discovery answers | Candidates only for known peer IDs, the key check, bounded redials, network generation | Packets sent to a false address before authentication. Delay. |
| T18 | Presence leak | mDNS shows that a device with a given public ID exists on the LAN. No relay or lookup service sees anything. | Accepted (D4). |
| T19 | Secrets in logs | No invitations, secrets, keys, terminal contents or raw transport errors in logs. Key log off. Iroh tracing filtered. Debug output redacted. | The [panic hook](../../../apps/desktop/src-tauri/src/crash_log.rs) records panic text. Search diagnostics with synthetic markers after forced failures. |
| T20 | Dev and production builds pairing with each other | Namespace in the ALPNs, mDNS service type, port, storage and key item | None known. |
| T21 | A work item survives removal | One gate per grant, reservation at each irreversible handoff | A handoff accepted before removal may finish. |
| T22 | A frozen viewer keeps terminal control | Viewer lease renewed from activity, owner-side expiry | None known. |
| T23 | Restored or rolled-back trust list | Trust kept out of backups, old trust disabled on a detected restore or identity mismatch | An undetectable rollback. Out of scope. |

### What changes compared with SSH

SSH put an operating system login in front of Reverie. An attacker needed a valid account before reaching any Reverie code, and `sshd` is hardened and patched by the OS vendor. With Iroh, the trust list is the only gate and the listening code is ours to ship. In return, a paired key can reach only Reverie's typed operations, where an SSH credential usually granted a full shell.

## Cutover plan

The [implementation plan](device-links-implementation.md) has the work packages, gates and tests. In outline:

1. Probe the dependency against the rules in this document.
2. Build the crate: driver, pairing, facade, second consumer, optional discovery. Disposable identities only.
3. Gate: the trust-ready review. No real identity or grant before it passes.
4. Port the Reverie protocol to streams behind the Cargo feature (D24).
5. Integrate the desktop: storage adapters, pairing UI, terminal stream.
6. Gate: installed Mac and Windows builds pass both directions.
7. Remove SSH, the relay binary and their packaging.

The Android probe runs beside steps 4 and 5 and feeds the mobile plan. Existing SSH pairings do not migrate. They exist only in development builds, so users pair again.

## Open items

Deferred by decision:

- Iroh relays for use away from home without Tailscale (D3).
- Version negotiation between app versions (D9).
- Push notifications (D10).
- iOS (D11).
- Pairing without an invitation (D15).
- Sharing the driver with a second application (D19). The [proposal](device-links-architecture-proposal.md#when-to-share-code) lists the evidence that decision would need.
- Protection against an undetectable trust list rollback, and a removal guarantee that survives storage failure (D23).

Still to be proven or decided:

- Recheck the [server ticket and early data limits](device-links-evidence.md#1-server-early-data-tickets-and-resumption) when upgrading Iroh. The 1.7.0 probe found no public server switch or reliable resumption verdict.
- Whether the listener's queue limits can be lowered through the public API.
- Measured retained state and working endpoint replacement on the pinned build.
- An independent review of the pairing and admission transcripts.
- The production ML-KEM backend (D17).
- Iroh running inside a Tauri v2 Android app on a device, and the mDNS format there.
- Real LAN and Tailscale packet captures, and firewall prompts on macOS and Windows.
- The fixed ports and the numeric budgets.
- Loss and rotation behavior of the separate Reverie secret.
- A named maintainer for Iroh, Noq, rustls, mDNS and crypto advisories, and rehearsed patch procedures for each supported platform.

## Audit record

**Round 1.** The [first audit](device-links-audit.md) reviewed the original plan. Adopted: invitation before dialing, the Iroh authors' mDNS crate, the corrected network claims, an exclusive pairing attempt, admission before delivery, removal that fences queued work, distinct identities, the viewer lease, a separate Reverie secret, and the Conversation view as its own feature. Not adopted: OS-level path enforcement.

**Round 2.** Two independent reviews examined a proposal to share the transport with a sister application. Their dispositions are in the [reuse audit](device-links-reuse-audit.md#decisions-after-independent-review). Adopted here:

| Finding | Outcome |
| --- | --- |
| A shared layer would be a third implementation | One crate for Reverie, driver private, sharing deferred (D19). |
| Revocation ordering had two owners | One gate per grant, supplied by the driver, revoked only by pairing. |
| Mutual admission needs bytes on the wire | The pairing module owns the greeting, acceptance and dial resolution. The driver guarantees local checks only. |
| Retained endpoint state on stock Iroh | Stock Iroh kept (D20), with counting, replacement and measurement. |
| Waiting for TLS does not identify early bytes | Freshness challenge, acceptance bound to the connection, admission value on every stream. |
| The terminal barrier does not cover removal | Queue acceptance under the gate, with a scheduling test. |
| Consent must bind the application grant | Both sides confirm (D21). Enrollment is validated before review and stored in the grant's transaction. |
| Committed but unconfirmed needs an access rule | The ordered save sequence with a joiner receipt. |
| A completion exchange after reconnect | Declined (D22). Pair again. This also removes the earlier rule that a pending joiner activates on its first link. |
| Discovery cannot certify a route | Discovery is optional, bounded and never an input to trust. |
| Removal across storage failure | Limited claim (D23). |
