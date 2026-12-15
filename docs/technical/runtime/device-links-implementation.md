# Device links implementation plan

[Design of record](device-links.md) · [Remote operations](connections.md) · [Architecture proposal](device-links-architecture-proposal.md)

Execution plan, 2026-12-13. See the [evidence log](device-links-evidence.md) for completed work, checks and owner decisions.

Read [device-links.md](device-links.md) first. It says what is being built and why. This document says in what order, behind which gates, and how the result is proven. Where the two differ, device-links.md wins. The proposal and the reviews are evidence. Their API names and signatures are illustrative. Use your own judgment on structure, and keep the invariants.

## Scope

In scope:

- The `device-link` crate in `packages/device-link/`: private Iroh driver, pairing module, public facade, optional discovery, and a second example consumer.
- Reverie's device protocol on streams: owner side in `reverie-core`, viewer side and codecs in `reverie-peer`, desktop glue, and the web terminal client.
- Desktop pairing UI and storage adapters.
- The cutover gate on installed Mac and Windows builds, then removal of SSH.
- A minimal Android probe that proves the crate runs inside a Tauri v2 Android app.

Out of scope. Do not start these:

- The mobile app itself and the Conversation view. They get their own plans. The mobile app serves the same web build as the desktop (see [mobile-apps.md](../mobile-apps.md#decisions), M2).
- Iroh relays, version negotiation, push notifications, iOS.
- Any work in the sister application: no shared repository, no package split, no migration, no membership or policy adapter, no compatibility harness against its wire.
- Forking or patching Iroh, Noq or rustls.
- Pairing without an invitation.

## Working agreements

- **Repository rules apply.** Follow `CLAUDE.md`: no em dashes, Conventional Commits on a single line, commit only when the owner asks, keep files cohesive and under the size limits, no `utils` or `helpers` dumping grounds. Use the `core` scope for the crate and `reverie-core`, and `desktop`, `web`, `docs` elsewhere.
- **Through WP5, SSH stayed the default.** The owner approved WP6 after [Gate C](device-links-evidence.md#wp5-completion-and-gate-c). Direct links now ship without a transport feature or runtime switch. The loopback feature exists for tests.
- **Root `cargo test` stays Swift-free and Zig-free** and must include the new crate. The crate keeps its own version and is not added to `scripts/set-version.mjs`.
- **No real identity or grant before Gate B.** Until then every test and trial uses disposable keys and temporary directories. Nothing touches the Keychain, DPAPI or a user's device list.
- **One endpoint factory.** Only the driver constructs an Iroh endpoint. Pin Iroh and Noq to exact versions, commit both lockfiles, and record the unified feature tree for each shipping binary.
- **Evidence over assertion.** Each gate adds an entry to `docs/technical/runtime/device-links-evidence.md`: what ran, on which versions and machines, the result, and what it does not cover. Separate measured results from source reading and from assumptions. A failed check is recorded as failed.
- **Checks.** Run focused tests while building. Run `npm run check` and `npm run test:device-link` at each work package boundary. The Windows test runner may be used without asking.
- **Stop and ask the owner** before any of these: an invariant below cannot be met with stock Iroh's public API, a dependency would need a fork or patch, an invariant would have to be weakened, a decision in [device-links.md](device-links.md#decisions) would change, or the root test run would need Zig or Swift.

## Invariants

These are the contract. Every one needs at least one test that would fail if it were broken. Test names should cite the ID.

| ID | Invariant |
| --- | --- |
| I1 | No application handler runs and no application byte is sent for a peer unless this device holds an active, exact grant for it and has verified the peer's acceptance on this connection. |
| I2 | Bytes sent before admission completes cannot cause any effect: no attempt claimed, no vault access, no prompt, no handler call, no write to the trust list. |
| I3 | Only a local user action creates a pairing attempt. One attempt exists at a time. It can be claimed once. Nothing restores it after expiry, cancel, failure or restart. |
| I4 | An entry becomes active only through a completed ceremony with local approval of exactly what was displayed. Pending and committed entries authorize nothing. |
| I5 | Discovery results, peer-reported routes and route refresh never create, change or revive a grant. |
| I6 | After `remove` returns, no reservation for that grant is executing and none can begin. A retired pairing ID never becomes usable again. |
| I7 | The identity seed, invitations and pairing secrets never leave the crate, and never reach logs, events, persisted UI state or backups. |
| I8 | Every endpoint comes from the private factory with the configuration in [device-links.md](device-links.md#endpoint-configuration). The negotiated key exchange group is verified on both sides of every connection. |
| I9 | Every length, count and duration that a remote party influences is bounded before allocation. Per-peer and global budgets hold under load. The [owner-approved exception](device-links-evidence.md#owner-decision-on-the-mdns-cache) covers only the stock mDNS libraries’ internal peer caches before delivery to the subscriber. |
| I10 | Every application stream opens with the current admission value, connection ID, kind and direction. Kind, direction and count are enforced on both ends. |
| I11 | The transport never replays a mutation, terminal input or decision. A sender can tell "definitely unsent" from "possibly sent". |
| I12 | Development and production builds cannot see, pair with or connect to each other. |
| I13 | The crate has no Reverie, Tauri, UI or storage-engine dependency. Consumers get no raw Iroh type, private key or unrestricted stream. Pairing and preface handles cannot open application streams. |
| I14 | Shutdown and endpoint replacement complete only after native work has stopped and the socket is released. |

## Structure

Suggested layout. Adjust it where a cleaner ownership boundary appears, and say why in the evidence file.

```text
packages/device-link/
  src/lib.rs          public facade only: PairedNode, Link, LinkContext, attempts, ids, errors
  src/namespace.rs    validated app, channel and protocol identifiers, ALPN encoding
  src/ids.rs          PeerId, PairingId, ConnectionId, AttemptId
  src/store.rs        identity source and trust store traits, records, write outcomes
  src/driver/         private. Factory, accept and dial, screening, budgets, gate, gated streams, replacement, shutdown
  src/pairing/        invitation, attempt, ceremony, trust list writer, admission, dial resolution, removal
  src/wire/           canonical codecs, transcripts, labels for pairing and admission messages
  src/discovery/      optional feature. Address policy, candidate set, mDNS adapter
  examples/           camera and receiver: the second consumer
  tests/              two-endpoint loopback suites
```

Reverie side, all behind the `device-link` feature:

| Place | Holds |
| --- | --- |
| `packages/reverie-peer/src/link/` | Stream kinds, frame codecs, the application preface. No I/O. |
| `packages/reverie-peer/src/viewer/` | The async viewer driver over a `Link`. Must build without `reverie-core`, because the mobile app uses it. |
| `packages/reverie-peer/src/viewer/phone.rs` | `PhoneSessions`: a phone's viewers, one per desktop grant. Can accept a paired link and never serves owner requests. `viewer/devices.rs` builds the device list both apps return. |
| `packages/reverie-core/src/peer/link/` | Owner-side stream handlers. They call the existing projection, launch, resume and control code. |
| `packages/device-link-bonjour/` | Private Apple DNS-SD binding for viewer discovery. Only names for known keys are resolved. The device-link driver owns the browser lifetime and address policy. |
| `packages/reverie-link/` | Tauri-free glue both apps share: the installation (`KeyStore`, machine ID, recovery), the file trust store, owner-only files, the pairing controller behind `device_link_action`, invitation QR rows, the viewer terminal registry and the saved observations and peer address reports per pairing (`routes.rs`, kept apart from trust and fed back through `hint`). |
| `apps/desktop/src-tauri/src/peers/` | The Keychain and DPAPI key stores, the launch item, startup and quit, the desktop sessions, Tauri commands. |
| `apps/mobile/src-tauri/src/links/`, `vault/` | The phone's startup (one installation per release channel), the same Tauri commands over `PhoneSessions`, network change reports (`network.rs`) and its key store: the Keychain on iOS, a Keystore-wrapped file on Android (`DeviceVault.kt`). |
| `apps/desktop/src-tauri/src/terminal/runtime/remote.rs` | The bounded terminal command queue and lease. |
| `apps/desktop/web/` | Stream-based `peerTerminal.ts`, Add a device dialog, Devices panel states. |

Design notes that are easy to get wrong:

- **Codecs.** Pairing and admission messages use a small hand-written canonical binary encoding: fixed field order, fixed-width integers, length-prefixed byte strings with caps, and an error on trailing bytes. Transcripts are hashed, so the encoding must be deterministic. Do not use a self-describing format here. Reverie's own control messages keep their serde types.
- **Crypto.** HMAC-SHA256 with a distinct label per purpose, constant-time comparison, OS randomness, and zeroing of secrets on every exit path. Use maintained RustCrypto crates. No new constructions beyond what device-links.md specifies.
- **The gate.** A plain mutex-guarded state per grant. No async lock. Test it under `loom` or an equivalent model checker, and under a stress loop.
- **Tokio.** The crate takes a tokio handle from its caller. On desktop, the peer service owns one small dedicated runtime and shuts it down itself. Owner handlers run as tasks and reach the synchronous core through `spawn_blocking` and bounded channels. Never hold the gate or a `WorkspaceService` lock across an await.
- **Terminal frames to the WebView.** Forward pushed frames over the same Tauri `Channel` path local terminals use. Do not add a new polling command.
- **Lazy bind.** No socket exists until there is an active grant or the user opens Add a device. Remove the current behavior where an unpaired install waits on an inbox.

## Work packages

Each package ends with its tests green and an evidence entry. Later packages may start early where noted.

### WP0. Dependency probe

Goal: replace assumptions with facts before the driver's shape is fixed. Throwaway code goes in `spikes/device-link-probe/` and is never depended on.

Answer each question on Iroh and Noq 1.7.0 using only public API, on macOS, and build-check on the Windows runner:

1. Can server early data and session tickets be turned off? Can a full handshake be told from a resumed one?
2. Read the negotiated group on both sides. Confirm a classical-only peer fails both ways.
3. Without the router, how is the pre-handshake filter applied in a manual accept loop, and what does each verdict put on the wire?
4. Can the listener's pending-attempt and buffer limits be lowered?
5. Complete handshakes from many fresh keys and reject them. Record map entry growth if observable, actor lifetime and process memory through idle expiry, close and endpoint drop.
6. Replace an endpoint with the same key and port. Confirm the socket is released and a peer reconnects.
7. Wrap a send stream so each write poll takes a lock first. Confirm reset-on-abandon works and that no partial frame is acted on by a strict receiver.
8. Record the unified feature tree with `iroh-mdns-address-lookup` added. Confirm port mapping is absent.
9. Bind one socket per family on a fixed port, with the port-zero fallback. Check which interface addresses Iroh reports on a machine with Tailscale up.

Done when the evidence file answers all nine and proposes the fixed ports and the first numeric budgets.

**Gate A.** Proceed if the invariants are reachable on stock Iroh. If early data cannot be turned off, proceed: the freshness exchange is mandatory either way. If listener limits cannot be lowered, proceed and record the limit against T3. If endpoint replacement does not work, or a paired peer cannot reconnect after it, stop and ask.

### WP1. Driver

Goal: a private module that owns everything touching Iroh.

- The factory, with the fixed configuration and an explicit crypto provider.
- Identity use: load the seed from the caller's source, check it against the expected public ID, keep it out of every public type.
- Registered protocols: each ALPN has one purpose and one allowed direction per role. Unregistered ALPNs are refused.
- Screening before accept (source policy, address validation, rate, concurrency, time, bytes) and after the handshake (ALPN, direction, negotiated group).
- Dialing with a pinned key, a deadline, and a result correlated to the request. Cancellation, deferral and explicit refusal are distinct outcomes.
- Budgets and counters: unadmitted, draining, rejected fresh keys, bytes buffered. Reserved capacity for outgoing dials to known peers.
- The gate, and gated send and receive streams that deal only in complete bounded frames.
- Endpoint replacement and shutdown that confirm the socket is released.

Done when: loopback tests cover every refusal path with zero bytes delivered upward, the gate passes its model and stress tests, a flood of fresh keys stays inside the budgets and a known peer still connects, and replacement preserves identity while invalidating old handles.

### WP2. Pairing module

Goal: the ceremony, the trust list and admission, on top of the driver.

Write `docs/technical/runtime/device-links-wire.md` first. It specifies every message, field, cap, label, transcript and state transition for pairing and admission, with test vectors. It is the artifact for the independent review, so it must stand on its own.

- Invitation encode and decode, with the address policy applied on both export and import.
- The attempt state machine: open, claimed, reviewing, approved, saving, done, and every exit.
- The ceremony in [device-links.md](device-links.md#pairing), including the ordered save sequence and the interruption table.
- The trust list writer: one writer, revision-checked transitions, uniqueness enforcement on the application's key, routing hints stored apart.
- Admission steps 2 to 6, dial resolution and link delivery.
- Removal as specified, with the three write outcomes.
- Revisioned status snapshots.

The module calls two application validators: one for enrollment data during pairing, one for the preface during admission. Each receives only bounded bytes and the authenticated context. The grant is rechecked after a validator returns.

Done when the tests in [Test matrix](#test-matrix) for I1 to I7 and I10 pass, including fault injection at every row of the interruption table.

### WP3. Facade, second consumer, discovery

Goal: prove the public API is usable without Reverie, and add the optional discovery.

- The facade as described in [device-links.md](device-links.md#the-reusable-crate).
- `examples/`: a camera that dials and a receiver that accepts, pairing by pasted invitation with discovery off, using in-memory stores. It may depend only on the public API.
- Compile-fail tests showing that pairing and preface handles have no way to open application streams and that no public path reaches an Iroh type.
- The discovery feature: candidate set with caps and expiry, network generation invalidation, the mDNS adapter with a namespaced service name, announce only with an active grant.

Done when the example pairs, reconnects and removes in both roles, and the discovery tests pass with multicast on, off and blocked.

**Gate B. Trust-ready.** All of WP1 to WP3 is green. The wire document and test vectors have been independently reviewed and the findings are closed or accepted in writing by the owner. The evidence file lists what is still unproven. Only after this gate may code load a real identity or write a real trust list.

### WP4. Reverie protocol on streams

May start once WP2 can deliver a link between two loopback endpoints. Uses disposable identities until Gate B.

- Stream kinds, openers and codecs in `reverie-peer`. Add strict unknown-field rejection to `Workspace` and move row-count checks ahead of deserialization.
- The application preface: exact app version, machine ID, device kind.
- Owner handlers: control with receipts, projection push with coalesced full replacements, terminal, history, agents.
- The viewer driver, keeping the outbox rules for uncertain delivery.
- Terminal: pushed frames, the viewer lease, generation fencing on resize, per-request history identity, the bounded command queue with acceptance under the gate.
- A reservation at every irreversible handoff: terminal command, one-time decision, agent delivery, command commit.
- A phone role: no owner handlers, no agent stream, the full owner action set otherwise.

First write the scheduling test for the suspected race between removal and terminal enqueue in the current code. Record whether it reproduces. Then make the new path pass it.

Done when the [paired runtime tests](../../../packages/reverie-core/src/peer/link/tests/mod.rs) pass on the new link and the I6, I10 and I11 terminal cases pass.

### WP5. Desktop integration

The owner authorized parallel work on the disposable WP5 path on 2026-12-13. Gate B remains mandatory for enabling installed identities, real trust lists or platform credential access. Test-only startup uses disposable identities, temporary directories and loopback. A partial integration does not pass WP5.

- Identity source over the existing vault under a new item name. Trust store over a file with committed, failed and unknown outcomes, and a write-ahead removal record so a crash between intent and rewrite still removes.
- The separate Reverie secret for launch digests.
- The enrollment validator: machine UUID and device kind, rejecting self and collisions.
- Tauri commands for host, join, review, approve, decline, cancel, remove and status. The WebView never receives a key, a secret or an invitation it did not ask to display.
- Add a device: show the invitation as QR and text, or paste one. Show the peer's name, what it will be allowed to do, and the number. Confirm on both sides.
- Devices panel states: active, unfinished pairing with a remove action, suspended with unconfirmed removal, offline, version mismatch.
- The web terminal client on pushed frames.
- Log filtering for Iroh's tracing, and a check of diagnostics with planted markers.
- Firewall prompt wording for macOS and Windows.

Done when two development builds with the feature on pair and work on one machine pair, and `npm run check` passes with the feature both off and on.

**Gate C. Installed cutover.** Installed Mac and Windows development builds with the feature on, real CLI stand-ins as in the [earlier trial](implementation.md#installed-desktop-pairing):

- Pair in each direction. Control a terminal in each direction. Reclaim locally.
- Interrupt the link mid-session.
- Update one side in place with a live session. Pairing and the session survive.
- Remove a device with a live view open. The view closes, the agent survives, the removed side cannot reconnect.
- Agent messaging in both directions, with destination approval.
- Input-to-echo p50 and p95 under load, compared with the SSH build.
- Record firewall policy and Keychain behavior after an update, including failures.

**Owner decisions, 2026-12-13.** The owner waived physical sleep, wake, lock and network switching for this cutover and moved packet capture and first-run firewall dialogs to pre-release verification. See [installed follow-up](device-links-evidence.md#installed-follow-up). The I8 requirement remains unchanged. These decisions do not authorize WP6.

#### Before release

Use the same Mac and Windows PC during a test window. Keep trial identifiers and credentials separate from production.

- [ ] On a dual-stack computer with multiple interfaces, check traffic attributable to the trial at startup, refusal, reconnect and interface change. Verify no relay, external lookup or port mapping. Record LAN and Tailscale results. Keep unrelated traffic out of the capture.
- [ ] Record first-run local network and firewall dialogs on both platforms with fresh development app identities. Check both refusal and approval on a trusted network. Restore any test rule.
- [ ] Repeat a Mac upgrade with the same signing identity across builds. Check the saved pairing, identity and launch item without resetting the installation. The ad hoc update [failed to reopen the key](device-links-evidence.md#mac-update-and-cleanup).
- [ ] Exercise sleep, wake, lock with the display awake and network switching in each direction. Check that viewers release control, agents survive and old input never replays.

### WP6. Cutover

Requires Gate C and the owner's go-ahead, because it deletes working code.

- Make the feature the default, then remove it.
- Delete `ssh.rs`, the Noise channel, `peer_endpoint.rs`, the relay binary and its packaging on both platforms, and the SSH route in saved devices. The [code map](#code-map) has the list.
- Update `connections.md`, `README.md`, `implementation.md`, `packaging-and-distribution.md`, `tech-stack.md` and the changelog.

### WP7. Android probe

May run beside WP4 and WP5. Does not block Gate C. Disposable identities only.

A minimal Tauri v2 Android shell that links the crate: bind as a dial-only node, import an invitation by paste, pair with the desktop example, open a stream, survive background and foreground, browse mDNS, and keep its seed in a Keystore-wrapped file excluded from backup. Record what worked on a physical device, the permissions required, and the dependency tree against the mobile rule.

## Budgets

Starting values. WP0 and WP1 replace them with measured ones. Each is a named constant with a test at its boundary.

| Budget | Start |
| --- | --- |
| Paired devices | 16 |
| Handshakes in progress | 32 overall, 4 per source address |
| Handshake plus admission time | 10 s |
| Pairing attempt deadline | 120 s |
| Rejected fresh keys before endpoint replacement | Set from WP0 measurements |
| Endpoint replacements | At most one per 10 minutes unless idle |
| Invitation | 512 bytes, 8 routes |
| Greeting, challenge, acceptance messages | 256 bytes each |
| Device name | 64 bytes of UTF-8, no control characters |
| Enrollment data and application preface | 256 bytes each |
| Route candidates per peer | 16, expiring after 10 minutes unverified |
| Address reports | 354 bytes, 16 addresses, one reader and coalescing writer per admitted connection |
| Reconnect | 4 staggered native attempts per batch, one admission, existing driver caps |
| Streams per link | 1 control, 1 projection and 1 agents per direction as specified, 8 terminal, 4 history in flight |
| Bytes buffered for a connection before admission | 4 KiB |

## Test matrix

Required at minimum. Add more where a design choice creates a new edge.

| Invariant | Tests |
| --- | --- |
| I1 | Unknown key on the link ALPN, both directions. One side's validator accepts and the other rejects: the accepting side delivers nothing. A lost acceptance message. A stale pairing ID on either side. A pending or committed entry dialing the link ALPN. |
| I2 | A ticket-capable client sends early bytes on the control stream and on a second stream. A stream queued before the preface and read after acceptance. Repeat with a stale pairing and a revoked key. Assert zero handler calls, zero prompts, zero vault calls. Separately, a valid stream opened after admission succeeds. |
| I3 | No open attempt. Two joiners race for one invitation. A wrong proof. A reused invitation. Expiry during sleep. Cancel during review. Restart mid-attempt. A late approve after a newer attempt replaced it. |
| I4 | Kill either side before and after each save step and drop each message, for every row of the interruption table. Check both the stored state and what can actually execute. A changed name, role or enrollment field after display. A replayed review token. A UUID collision. Self-pairing. |
| I5 | A discovery record for an unknown ID. A discovery record claiming a known ID at a false address. Route refresh with a trusted ID and with an untrusted one. A hint write that lands after removal. |
| I6 | Revoke racing many reserving threads: no closure starts after revoke returns. Removal while a write is blocked on flow control, after a partial frame, and before finish. Removal with the lease and run unchanged, paused after the hub check: zero accepted commands. The reverse order: exactly the accepted command runs. The same for a tool decision and an agent delivery. Write failure before rename and after rename. Restart after a confirmed removal. |
| I7 | Plant markers in the seed, invitation and secret. Force failures and panics. Search logs, events, persisted UI state and diagnostics. |
| I8 | A classical-only peer in both directions. Missing handshake data fails closed. The feature tree of each shipping binary has no port mapping, relay or lookup. A packet capture shows none of that traffic. |
| I9 | Oversized and truncated forms of every message. Trailing bytes. A flood of fresh keys. A slow peer that never reads. Fuzz the invitation parser, both prefaces, the stream openers and the frame decoder. |
| I10 | A stream with no admission value, a stale one, the wrong direction, an unknown kind, and one more than the allowed count. A phone opening an agent stream. |
| I11 | A reset mid-command: the viewer reports uncertain and looks up the operation. No replay after reconnect. |
| I12 | A development build and a production build on one network neither discover nor connect. |
| I13 | Compile-fail tests for restricted handles. `cargo tree` for the crate shows no `reverie-*` or Tauri dependency. The example builds against the public API only. |
| I14 | Shutdown with a write in flight, a held clone, and a cancelled bind. Rebind succeeds on the same port afterward. |

Reverie-specific: a frozen viewer with a healthy transport loses its lease, history during a resize is dropped, a delayed receipt does not block behind a large projection, an owner takeover fences old input, and a runtime restart invalidates agent routes.

## Code map

| Remove in WP6 | Replace or rewrite | Keep |
| --- | --- | --- |
| `packages/reverie-peer/src/ssh.rs` | `reverie-core/src/peer/pairing.rs` (ceremony moves to the crate, UI states and name checks stay) | `reverie-peer`: `control.rs`, `terminal.rs` actions, `agents.rs`, `policy.rs`, `viewer/outbox.rs` |
| Noise `Channel` and `Pipe` in `reverie-peer/src/wire.rs`, the `snow` dependency | `reverie-core/src/peer/worker.rs` and `serve.rs` (stream handlers in place of the exchange loop) | `reverie-core/src/peer/projection.rs`, `launch.rs`, `resume.rs` |
| `packages/reverie-core/src/peer_endpoint.rs` and the inbox bind in `src-tauri/src/peers.rs` | `reverie-core/src/peer/terminal.rs` and `terminal/runtime/remote.rs` (push, lease, generation fencing, queue acceptance) | `src-tauri/src/peers/control.rs`, `approvals.rs`, `control/edits.rs` |
| `apps/reverie-bridge/src/peer.rs` and the `reverie-peer` relay binary in bundles and installers | `src-tauri/src/peers.rs` commands, `peers/vault.rs` items, `peers/storage.rs` format and outcomes | Operation receipts in `reverie-persistence` |
| The SSH route in saved devices | `web/services/peerTerminal.ts`, `AddDeviceDialog.tsx`, `DevicesPanel.tsx` | Web stores: `peerDevices`, `peerViews`, `peerNavigation`, `peerSessionEdits` |

## Reporting

At the end of every work package, have a fresh GPT-6.3 Astra agent independently review that package against the design, invariants and completion criteria. Give the reviewer the source and evidence without the implementer's conversation. Ask which results they reproduced, which conclusions rely on inspection and which tests are missing. Keep the independent Gate B review of the wire document and vectors separate.

Save the review in this directory and link it from [the evidence file](device-links-evidence.md). Track each finding through correction and verification or written owner acceptance. Mark unresolved findings open. A package review does not replace any gate check or owner decision.

At each work package boundary, report to the owner:

- What was built and which invariants now have passing tests.
- What the evidence file gained, and anything measured that contradicts device-links.md.
- What was not verified.
- The independent review, its findings and their current disposition.
- Any stop-and-ask item.

Do not claim a gate has passed unless every item in it ran. If a check could not be run (no hardware, no reviewer), say so and leave the gate open.

## Decisions waiting on the owner

The plan proceeds on the defaults below. None blocks WP0 to WP4.

| Decision | Default in effect | Needed by |
| --- | --- | --- |
| Phone consent (D21) | The phone user confirms the desktop and number, and the desktop grants. Two taps. | WP5 |
| Interrupted pairing (D22) | Pair again. No completion after a reconnect. | WP2 |
| Removal when the write cannot be confirmed (D23) | Suspend for the life of the process, tell the user, accept that a restart could restore the grant. | WP2 |
| Who performs the independent protocol review | An independent agent review of the wire document, with the owner accepting the findings. A human cryptographer if the owner wants a stronger gate. | Gate B |
| Who watches upstream security advisories | The owner, with an advisory check in CI. | Gate C |
| Production ML-KEM backend (D17) | Iroh's default for development builds. Revisit before a production release. | After Gate C |
