# Device links architecture proposal

Revision 2 for design review · 2026-12-13 · [Current plan](device-links.md) · [Disposition of all 15 findings](device-links-reuse-audit.md#decisions-after-independent-review)

> Adopted, 2026-12-13. The admission, pairing, revocation and resource rules below were reconciled into the [design of record](device-links.md), and the work is ordered in the [implementation plan](device-links-implementation.md). Where this proposal and those documents differ, they win. The sections on sharing code with a second application describe a later, separate decision.

## Decision requested

Prototype one reusable Rust crate in Reverie, `packages/device-link`. Its public entry point is a paired node. Keep the Iroh driver private, pairing in its own module and discovery optional. Leave the second implementation on its existing transport and membership system. Share test cases now. Decide whether to share code only after a real protocol works with both drivers.

This replaces the earlier recommendation to start with two shared packages. It is a design proposal. No crate, compatibility experiment, migration or change to [standing decisions](device-links.md#decisions) has been approved by this revision.

| Decision | Recommendation |
| --- | --- |
| Prototype | Proceed with disposable identities on loopback and stock Iroh 1.7.0 as the comparison baseline. Do not infer shipping readiness from that choice. |
| Generic pairing | Keep an application-independent public facade. Exercise it with a camera and receiver that have no Reverie dependencies. |
| Shared repository, separate transport package and API freeze | Defer. Require evidence from a real second consumer and the [extraction decision](#when-to-share-code). |
| Reverie production trust and SSH cutover | Hold until the protocol and storage checks below pass. Keep SSH through the [installed Mac and Windows gates](device-links.md#cutover-plan). |
| Second implementation | Keep independent. Each protocol family needs its own parity evidence and migration decision. |

### Owner decisions still required

- **Consent under D15.** Keep invitation plus comparison. Require approval on both desktops. On a phone require a deliberate confirmation of the intended desktop and an explicit grant on that desktop. This changes the plan's import-as-consent rule. D5 and D7 still grant full session control including Bypass. A phone has no owner or agent handlers.
- **Interrupted pairing.** Replace automatic activation during reconnect with a final receipt on the original pairing connection. A broken exchange may require explicit removal and fresh pairing. Review this availability cost and the asymmetric state in the [crash table](#crash-recovery).
- **D13, D16 and D17.** Keep mandatory hybrid exchange and the limited network claim. Narrow D17. A loss of ML-KEM's mathematical strength and an arbitrary implementation defect have different consequences. The latter could affect classical protection too. Revisit the production backend after testing.
- **Removal under D8.** A failed durable removal suspends access locally. If no durable fence can be written, an old grant may return after restart. A stronger guarantee needs independent durable state or startup reauthorization. Decide this before claiming protection across storage failure.

## Why share this much

Reverie and other pairwise applications can reuse the whole invitation, approval, trust and reconnect flow. A product with an existing membership authority has a different contract. It admits a logical device under an enrollment epoch, can withdraw a single access while that device remains a member, and can carry control and bulk traffic on different connections. Adding a second list of trusted keys would create conflicting answers about access.

The earlier design also assigned mutual acceptance and winner selection to the driver. The second implementation sometimes closes an incoming connection and dials back before negotiation. Its responder can finish locally while the initiator is still validating the reply. A common driver cannot guarantee a stronger exchange without changing that wire. These differences justify a private boundary first. They do not prove sharing is impossible.

| Choice | Benefit | Cost |
| --- | --- | --- |
| Keep both drivers independent today | Preserves working behavior and makes one product responsible for each decision. | Both need to track upstream fixes. Share regression scenarios and compare results. |
| Build two shared packages now | Creates a place for common fixes. | Introduces a third implementation before either product has demonstrated compatibility. Fixes reach consumers only after adoption. |
| Extract a proven driver later | Can centralize endpoint maintenance while retaining the pairing facade. | Requires a second real consumer, separate downstream release tests and ownership of any patch. |

### Evidence that changes the decision

The second implementation pins a patched Iroh 1.4.2 with AWS-LC and custom transports. Its patch adds authenticated screening before remote registration, queue limits and mapping caps. The candidate baseline uses stock 1.7.0 with the ring ML-KEM feature. Neither Reverie lockfile currently resolves Iroh. A newer version alone does not establish equivalent controls.

Stock [registration precedes the veto](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint/connection.rs#L346-L363). [Actor startup](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/remote_map.rs#L371-L381) creates a [mapping with no removal path in this type](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/mapped_addrs.rs#L316-L381). [The actor's idle timer](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/remote_map/remote_state.rs#L242-L270) can reset. Its 60 seconds do not bound the mapping lifetime.

Track [issue 4293](https://github.com/n0-computer/iroh/issues/4293) and [issue 3535](https://github.com/n0-computer/iroh/issues/3535) separately. [PR 4723](https://github.com/n0-computer/iroh/pull/4723) proposes endpoint cleanup after a clean actor stop and separate relay limits. It leaves custom mappings in place. It provides neither a pre-registration veto nor a hard bound on simultaneous actors. Credit only changes present and measured in the shipping build.

## Dependency direction and ownership

```text
Reverie or another pairwise app              Second implementation
  UI, product rules, storage                   Existing enrollment and registry
              |                                             |
  device-link (one Rust crate)                   Existing driver and patch
    PairedNode   public pairing API                         |
    pairing      trust, admission, removal             Its own Iroh build
    discovery    optional untrusted hints
    driver       private endpoint and I/O
              |
          Iroh and OS
```

| Owner | Sole responsibility |
| --- | --- |
| Private driver | Protected identity use, endpoint construction, registered protocol and direction checks, transport budgets, bounded I/O, native shutdown. Provide the local reservation primitive. Never issue a grant or choose an application winner. |
| Pairing module | Own the roster writer, ceremony, durable decisions, pairing and connection generations, revoker, simultaneous dial resolution and mutual acceptance for the new wire. |
| Application | Supply identity and durable storage adapters. Validate enrollment data and prefaces, choose privileges, show consent, reserve the actual local handoff and own receipts, terminal leases and agent routes. |
| Discovery adapter | Produce bounded, disposable candidates tagged by network generation. The driver enforces local route policy independently. |
| Existing membership protocol | Retain its registry, reverse dialing, enrollment, time observations, access epochs, protocol negotiation and logical-device quotas. It makes no pairwise records. |

Trust the local process and its adapters. Treat remote messages, names, roles and discovery as claims. Assume lost devices, copied or substituted invitations, hostile peers including paired clients, passive recording, crashes and partial writes. In Reverie, granting a desktop or phone control can amount to running code as the desktop user. Removal cannot recall delivered data.

## Proposed public contract

These names describe behavior for review. The only proposed public client is the pairwise facade. There is no public general-purpose policy trait, raw Iroh builder, exporter, private key getter or unmanaged stream.

| Interface | Required behavior |
| --- | --- |
| `PairedNode::start` | Take a caller runtime, namespace, roles, network policy, protected identity source, atomic store, optional discovery and application validators. Return the node and one bounded link receiver together. No UI, database, Tauri or Reverie dependency. |
| `host`, `join`, `review`, `approve`, `decline`, `cancel` | Only a local action creates an attempt. Return bounded invitation bytes to the host and an expiring, single-use review token. Dropping a waiter does not implicitly approve or undo a commit. Name the durable outcome. |
| `LinkContext` | Immutable peer key ID, pairing ID, winning connection ID and approved application binding. Reconnect changes the connection ID. Re-pairing always changes the pairing ID. Match a waiter by pairing and purpose. Revalidate on dequeue and use. |
| `Link` and `try_reserve` | Typed, bounded stream kinds with role and count checks. No unrestricted native handles. A reservation covers one synchronous handoff and cannot be saved for later. |
| `remove(pairing_id)`, status and shutdown | Reject stale actions. Separate durable removal, suspension, cleanup and confirmed shutdown. Publish revisioned snapshots independently of the receiver. Closing the receiver releases undelivered links. |

Scope keys, storage, discovery and protocol identifiers to the application and release channel. Validate the expected public ID after loading a protected seed. Distinguish missing, locked and corrupt storage. Never provision a replacement key over surviving grants. Keep the owner's separate digest secret outside this crate.

The private driver gives a registered adapter an authenticated peer, purpose and direction before negotiation. Within a single deadline it can refuse, close and request a reverse dial, or negotiate on one restricted channel. Correlate outbound results with the originating dial. Preserve cancellation, deferral, policy loss and explicit denial separately. A transport close alone says nothing about removal.

## Admission sequence

The driver enforces local checks only. The following protocol belongs to Reverie's pairwise module. Existing wire formats acquire no implicit header or extra acknowledgement.

1. **Screen and authenticate.** Apply route, capacity and address validation before accepting where supported. Pin the expected key for outgoing dials. Complete TLS. Check both roles, the registered ALPN, direction and negotiated X25519MLKEM768 in both directions. Reject missing evidence. Disable unneeded protocols and datagrams. Screen unknown keys before registration if supported. On stock 1.7.0 record the later veto as a limitation.
2. **Separate purposes.** Pairing accepts only its bounded enrollment codec for an open local attempt. Ordinary links require an active exact grant on both sides. No pending-key exception or completion protocol. A pairing or preface handle cannot open application streams. Use one bounded control stream and exact state-specific decoding. Reject extra fields, trailing data and duplicate control streams.
3. **Establish freshness.** The dialer opens the control stream with a bounded greeting. After TLS each receiver issues a new unpredictable challenge. Before processing any proof, enrollment, consent or link decision, require a response bound to that challenge, this completed connection, purpose, direction and both keys. Initial messages may only drive bounded negotiation. Earlier queued bytes cannot claim an attempt, wake the vault, produce a prompt or authorize work. On the pairing protocol continue with [the ceremony](#optional-pairwise-protocol) and close that connection when done. Steps 4 to 6 are for ordinary links only.
4. **Select and validate.** Compare the two independently stored pairing IDs. Keep a sole successful dial in either direction. Resolve competing dials deterministically by key order, serialize same-direction attempts and agree a fresh connection ID. Check machine and role bindings against the local record and enforce D9. No waiter or handler sees a losing connection.
5. **Exchange acceptance.** Each side sends an authenticated acceptance of the same canonical transcript after its checks pass. Include challenges, namespace, protocol, keys in role order, pairing and connection IDs and application preface digest. Each side must actually receive and verify the other's acceptance and recheck its own live generation before local delivery. This establishes what the peer stated. It cannot prove the peer received the last message, persisted data or remains online.
6. **Admit streams.** After step 5 each receiver releases a fresh, direction-specific stream admission value on the control stream. Require it in every incoming opener with connection ID, stream kind and direction. The sender waits for the receiver's value. Check local admission before dispatch and validate every frame against current state. Reset premature or invalid streams. A valid stream can overtake control traffic in the opposite direction, so order decisions by the receiver's state and evidence. Never replay a mutation to compensate for a reset.

### Early data and resumption

[Iroh's TLS configuration](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/tls.rs#L52-L127) separates client ticket storage from server early data. [Noq derives the stream flag when accepting it](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq/src/connection.rs#L1166-L1179). Waiting for TLS, skipping local `into_0rtt` and observing a false flag cannot certify byte freshness. [QUIC does not order different streams](https://www.rfc-editor.org/rfc/rfc9000.html#section-2).

Disable early data on the server when supported. Require demonstrable full handshakes for enrollment before using real identities. The reviewed [handshake data](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/crypto/rustls.rs#L267-L281) exposes the negotiated group without a full-versus-resumed verdict. Prove enforcement on the pinned backend or change the backend or reviewed design. For reconnect, keep resumption off until its credential semantics are reviewed. Always require fresh admission. Limit initial stream credit, windows, buffered bytes and elapsed time even for rejected traffic.

Test a ticket-capable peer, delayed acceptance of buffered streams, a delayed second stream, a lost acceptance, a stale pairing and a revoked key. Assert zero unauthorized handler calls. Separately show that a valid newly opened stream succeeds. Protocol labels, transcript encoding, challenge handling and comparison values require test vectors and independent review.

## Optional pairwise protocol

Pairing is a separate module inside the first crate. The transport stays private. A future transport-only consumer would omit the module. A desktop hosts, a phone always dials and discovery never begins pairing.

### Consent and persistence

Use a versioned invitation with namespace, attempt ID, host key, 128-bit secret, bounded validated routes and an absolute deadline. Serialize proof processing, consume the invitation on the first valid proof and terminate on a failed proof for the current challenge. Clear secrets on exit. Recheck the attempt, network generation, cancellation and deadline after waits and inside each transition. No invitation secret survives restart, enters logs or appears in persistent UI state.

Use separate proof and comparison labels. Bind both authenticated keys explicitly because the [TLS exporter transcript](https://www.rfc-editor.org/rfc/rfc8446.html#section-7.1) ends before client authentication. Bind the confirmation token to the exact canonical enrollment data, method, roles, connection, namespace and attempt. Display privileges and compare the intended screens independently. A substituted invitation pins a substituted key. Do not claim a guessing probability until the full substitution case has been reviewed.

Reverie validates both machine UUIDs and supported device roles before review. Return a bounded canonical binding and uniqueness key. Under one revision-checked roster transaction per transition, enforce uniqueness against pending and active entries, reject self and collisions, and store the binding alongside the local identity, peer key, pairing generation, approved transcript digest, state and deadline. Use one writer. Bind the host-assigned pairing ID and digest into every save, commit and receipt message. Roll back a failed uniqueness check without writing another database. A route refresh never changes a grant.

### Crash recovery

Choose a joiner activation receipt on the original pairing connection only. It gives the host explicit evidence that the joiner acknowledged the host's commit. It adds a last-message loss case. For the first version, accept a possible fresh pairing instead of exposing a resumable completion channel or admitting pending keys on the link protocol.

| Last durable event | Host | Joiner | Effect of interruption |
| --- | --- | --- | --- |
| Before approval and first save | None | None | Forget the attempt. No access. |
| Host saves pending | Pending | None | Retire pending on interruption. No access. |
| Joiner saves pending and sends saved acknowledgement | Pending | Pending | Without a verified acknowledgement the host cannot commit. Neither side can serve. |
| Host records commit and sends decision | Committed, fenced | Pending | A lost reply leaves both closed. The host cannot grant access from this state. |
| Joiner records activation and sends receipt | Committed, fenced | Active locally | A lost receipt leaves the host closed. The joiner has authorized the exact host locally. An honest fenced host cannot complete ordinary admission. |
| Host verifies receipt and persists activation | Active | Active | Both must open a fresh link and pass admission. A lost UI notification cannot undo either decision. |
| Either side retires or replaces a generation | Local retirement wins | Peer may retain old state | Never revive a local grant through a delayed message, reconnect or stale removal. |

While the original connection is live, accept only the next bound message within the original deadline. Duplicates have no effect. On cancellation, expiry, connection loss or restart, fence and retire any incomplete local record. If retirement cannot be persisted, keep it fenced. Surface unfinished relationships and require explicit retirement of conflicting records before pairing again. Active grants survive restart and do not silently expire on a lost reply. A joiner with no successful first link should show that uncertainty and offer removal. No receipt proves remote disk state. A peer controlling an already approved key could claim activation without saving.

Keep trust out of ordinary backups. A revision restored with its own backup cannot detect rollback. On a detected restore, missing identity or mismatch, disable old trust and require a fresh decision. If undetectable rollback is in scope, require a separate monotonic anchor or fresh authorization on restore before promising protection.

## Revocation and delivery

### One local ordering point

The driver supplies one private gate per grant generation. Pairing holds the only revoker. The gate tracks the current winner. Every handle references that same gate and carries its own immutable connection ID. Replacing a winner invalidates the previous selector under the gate. Re-pairing creates a new gate. Never refresh an old handle into a new grant.

1. Wait for capacity and any fresh authorization outside the gate under the original deadline. Policy loss, cancellation and expiry stop the operation.
2. Take the gate, check that the exact grant and winner remain live and perform one bounded nonblocking operation. This is one native write poll for a limited slice, one finish, or one local queue insertion. Release immediately, including on `Pending`. Never await, run arbitrary application code or perform blocking I/O under the gate.
3. Reauthorize and reserve again on wake, on the next slice and before finish. Invalidation uses the same gate. Once revoke returns no earlier reservation is executing and no new one can begin. A completed handoff can still take effect.
4. Explicitly reset abandoned streams. [Noq can finish on drop](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq/src/send_stream.rs#L417-L440) and [a cancelled write can leave a prefix](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq/src/send_stream.rs#L56-L80). Require complete bounded frames before effects. Distinguish definitely unsent from possibly sent. Keep [receipt lookup](../../../packages/reverie-peer/src/viewer/outbox.rs) and operation-specific replay rules above the driver.

For the second implementation a connection gate alone would be insufficient. A future adapter must bind fresh authorization and the final reservation to the same policy instance, local and remote keys, enrollment, network, purpose and access epoch, including replies. Invalidate affected reservations before publishing a changed local decision. Keep the quota owner stable across key changes. A policy watch wakes waiters. It cannot serialize a write. If this integration requires a second authority, stop extraction.

### Existing terminal path to verify

[Command reservation and removal](../../../packages/reverie-core/src/peer/mod.rs#L34-L47) share a hub lock today. The receive loop (former `packages/reverie-core/src/peer/serve.rs#L151-L206`) releases it before terminal dispatch (former `packages/reverie-core/src/peer/terminal.rs#L217-L274`). [The runtime](../../../apps/desktop/src-tauri/src/terminal/runtime/remote.rs#L253-L280) checks the lease and current run. Those checks do not establish that the pairing is still active. This is a possible existing race observed in source, separate from the transport change. No scheduling test has confirmed it.

[Link::begin](../../../apps/desktop/src-tauri/src/terminal/runtime/link.rs#L87-L106) calls a [synchronous socket write and flush](../../../apps/desktop/src-tauri/src/terminal/host/protocol.rs#L40-L49). Wrapping it in a grant lock could block revocation. Instead, define acceptance at a bounded, ordered terminal command queue. Prepare work outside the gate. Validate the view, run, attachment and grid under the existing owner locks, then take the grant gate last for a nonblocking insertion. Release all locks before the writer performs IPC or waits for a reply. Removal must release the gate before owner cleanup. Keep the existing replacement and resize barriers through the writer. Revalidate the run before sending and discard stale work. A command accepted before removal may finish.

Pause after the hub check with the lease and run unchanged. Remove first and require zero accepted commands. Reverse the order and allow exactly the accepted command. Cover attach, input, paste, resize, one-shot decisions and agent delivery. Preserve the [application contract](connections.md) for receipts, terminal ownership and agent epochs.

### Durable removal

Fence first. Serialize removal by exact generation with every roster writer. Cancel pending dials, close links and retire leases, routes and cached views before reporting full success. Today [removal](../../../packages/reverie-core/src/peer/mod.rs#L268-L282) saves before dropping the peer. The roster store (former `apps/desktop/src-tauri/src/peers/storage.rs#L31-L35`) uses [replacement followed by directory sync on Unix](../../../apps/desktop/src-tauri/src/session_files.rs#L43-L58). An error can follow a successful rename.

Distinguish committed, definitely failed and unknown outcomes. For either failure keep access suspended. For an unknown outcome stop competing writes, inspect the authoritative record and reestablish durability before proceeding. Re-reading the file alone cannot prove durable sync. Report unconfirmed removal and incomplete cleanup separately. A restart with no durable evidence of the request cannot distinguish it from a restart before removal.

## Resource and network gates

| Stage | Evidence required before release |
| --- | --- |
| Before accept | [Noq defaults](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/config/mod.rs#L248-L257) are 65,536 pending attempts, 10 MiB per attempt and 100 MiB total buffered data. These are ceilings. [Queue admission](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/endpoint.rs#L433-L459) precedes per-accept configuration. Measure the listener at bind and after ALPN changes. An accept-loop semaphore cannot lower those earlier limits. |
| Handshake through denial | Limit rate, concurrency, elapsed time and bytes per source and globally. Count unadmitted and draining connections. Reserve outbound recovery capacity. Measure actors, mappings and process memory separately across idle expiry, refusal, close and final drop. |
| Full tables | The second driver configures 32 attempts, 4 KiB each, 128 KiB total and 256 entries per mapping table. These are comparison values. Custom and relay paths can allocate before TLS. Bootstrap and some recognized refusals can pass early screening. A free dial slot does not reserve a mapping. |
| Recovery | Prefer reclaiming stale state without dropping healthy links. Where replacement is necessary, stop admission, invalidate old handles, withdraw routes, drain and confirm socket release before rebinding the same identity. Keep outstanding byte charges across replacement. Retain the bind claim on cancellation or unconfirmed shutdown. Reserve recovery capacity for a known peer at a new address before reopening general admission. Rate-limit replacement. If the backend cannot demonstrate bounded recovery, record a failed gate. |
| Network | Reverie allows LAN and Tailscale under D16. Disable Iroh relays, hosted lookup, port mapping and key logging explicitly. Validate resolved routes. Inspect unified features, provider and logs in each shipping app. Never issue physical-presence evidence from this profile. The second implementation keeps its confined custom sockets. |
| Discovery | D4 permits paired reconnect only. Cap producer queues and records, coalesce by interface and instance, expire candidates and cancel stale dials. Invalidate by OS network generation even when addresses match. Test multicast and UDP independently on multiple interfaces, with permission loss and discovery disabled. |

Set numeric budgets from the target hardware before release. T3 accepts degraded availability. It does not justify unchecked retention. Prefer reviewed upstream support. If a fork is required, assign a maintainer and verify the exact diff and locked build for each application. [Cargo reads patches at the workspace root](https://doc.rust-lang.org/cargo/reference/overriding-dependencies.html#the-patch-section). A library dependency cannot impose its root patch on consumers.

## When to share code

1. **Prove the local design.** Use disposable identities. Test invalid and delayed stream openers, partial writes, removal at every reservation, cancellation and provider loss. Interrupt both peers before and after each crash-table transition and drop each acknowledgement. Inject failures before rename and after rename. Test stale consent, role changes, identifier collisions, sleep, backup restore and simultaneous replacement. Verify the public facade with a camera and receiver and discovery disabled. Compile-time tests must keep raw endpoints and ordinary stream operations off restricted handles.
2. **Compare a real session before packaging.** In a private test adapter, run the existing session protocol against its current implementation in both directions. Preserve the ALPN, four-byte length and exact response framing, exporter label and context, negotiated limits and denial codes. Drop a negotiation reply. Exercise reverse dialing with and without a route, competing dials, concurrent session and bulk traffic and a late close from a losing connection. Keep the existing registry in control.
3. **Compare guarantees.** Withdraw one access during a blocked reply while membership remains valid. Rotate a key without resetting quotas. Fill each mapping table separately and prove reconnect at a new address. Include ALPN replacement, held endpoint clones, cancelled binds and payloads surviving shutdown. Compare the same scenarios on the existing backend. Record gaps on either side.
4. **Make a separate extraction decision.** Extract only code both real consumers can use without weaker enforcement, a second trust list, raw handles or duplicated policy. Identical dependency versions alone would prove little. Keep independent drivers if parity fails. A successful session comparison says nothing about other families. Before moving bootstrap, separately test the pinned exchange through evidence and welcome on one connection, including commitment before delivery and any unwired handlers.
5. **Release independently.** Name upstream and patch owners, pin each application graph, run both downstream suites and rehearse upgrade and rollback without restoring retired grants. Physical devices, Android lifecycle, installed desktop interoperability and independent protocol review remain separate gates. The second product's migration is never a prerequisite for Reverie.

## Independent audit brief

Review the [decision record](device-links-reuse-audit.md#decisions-after-independent-review) against [audit A](device-links-proposal-audit.md) and [review B](device-links-architecture-review.md). Challenge any disposition that lacks evidence. Give separate verdicts on prototyping, real grants, API freeze, extraction and each migration. For every unresolved issue name the invariant, source or measurement, consequence and a regression test.

1. Can stale or early bytes claim an attempt, prompt a user or reach a handler on any stream?
2. What has each participant actually observed when it grants access? Can a one-sided refusal or lost receipt yield a usable link?
3. Can a substituted invitation, changed role, stale confirmation or restored roster grant unintended control?
4. Is the same revocation gate held for each irreversible handoff without blocking on IPC? Which already accepted effects can finish?
5. Which states survive each crash, uncertain write or replacement? Can retirement be undone by recovery?
6. What bounds the listener, actors and mappings at each stage? Can a known peer recover at a new address?
7. Can discovery, network replacement or dependency features weaken the selected path policy?
8. Which existing protocol would benefit from sharing, and what evidence would justify retaining separate drivers?

### Evidence map

Read [device links](device-links.md), [connections](connections.md), [the original audit](device-links-audit.md) and [the review dispositions](device-links-reuse-audit.md#decisions-after-independent-review). The latter distinguishes the source recheck, earlier measurements and unrun tests. The independent reviews describe revision 1. Their anchors now point to the revised sections. All examples, state transitions and acceptance criteria above are proposed behavior.
