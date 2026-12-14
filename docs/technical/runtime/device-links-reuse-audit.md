# Device links follow-up audit

2026-12-13 · [Revised plan](device-links.md) · [First audit](device-links-audit.md)

## Decisions after independent review

The [revision 2 proposal](device-links-architecture-proposal.md) supersedes the recommendations below about a public managed endpoint, a shared workspace and automatic pairing recovery. Keep the generic pairing facade in one crate. Keep the transport private until an existing protocol demonstrates a common implementation. These are recommendations for review. No implementation is being accepted here.

### Audit A

[Shared transport proposal audit](device-links-proposal-audit.md) · Findings 1 to 7

| Finding | Disposition and reason |
| --- | --- |
| A1. Third implementation | Accept deferral. Reject the absolute claim that extraction is impossible. The pinned backend, six protocol families and product-specific gates make immediate extraction costly. The real protocol experiment can still show whether a smaller driver survives. Matching Iroh versions alone is neither necessary nor sufficient. |
| A2. Split revocation | Accept a single synchronous gate. Pairing owns its revoker. The driver supplies the primitive and uses it for each bounded poll and finish. A current check before a poll leaves a gap. A connection-wide gate cannot cover an independently revoked resource in the second implementation. See B3. |
| A3. Mutual admission | Accept local checks in the driver. Only a wire with explicit acceptance messages can promise the stronger observation. Apply A3's one-sided rejection test to the pairwise protocol. Applying it to the existing responder would change its contract. |
| A4. Upstream retention | Accept stock Iroh for the prototype and upstream tracking. Reject treating stock as a settled production choice. A patch applying cleanly gives no compatibility evidence. Actor cleanup alone leaves listener limits, custom routes and pre-registration screening unresolved. See the [source comparison](device-links-architecture-proposal.md#evidence-that-changes-the-decision). |
| A5. Completion exchange | Accept removal of a separate exchange. Choose the review's fresh-pairing fallback. Reject allowing a pending joiner onto the ordinary link preface. It blurs the active-only rule and makes a normal hello carry commit semantics. See B7 for the last-message tradeoff. |
| A6. Consent | Accept explicit confirmation on both desktops. The existing pairing loop (former `packages/reverie-core/src/peer/pairing.rs#L181-L264`) waits for both. Recommend deliberate phone confirmation too. Both require owner review against the revised plan. |
| A7. Package count | Accept one crate with pairing as a module. A camera test validates usability. It provides no evidence that a separately released transport package has a consumer. |

### Review B

[Independent review of shared device transport](device-links-architecture-review.md) · Findings 1 to 8

| Finding | Disposition and reason |
| --- | --- |
| B1. Existing wire | Accept. The responder can finish after enqueueing a reply. The registry may close an incoming connection and dial back before negotiation. Leave those decisions with the protocol. Test both directions before packaging. |
| B2. Early bytes | Accept. Client cache settings and a stream flag observed after TLS do not establish freshness. Require a fresh challenge before pairing effects and a receiver-issued value on every ordinary opener. Full-handshake enforcement for enrollment is a gate to prove, separate from negotiated group checks. |
| B3. Scoped effects | Accept. Reselect membership after waits and bind the final reservation to the same authority, purpose and access epoch. Keep accounting stable across key rotation. Defer designing that adapter until the comparison. No permission to replace existing policy with a generic grant. |
| B4. Terminal barrier | Accept a plausible existing race. No deterministic reproduction yet. The current IPC path writes synchronously, so holding a revocation lock through it could stall removal. Specify a short ordered handoff and a scheduling test in [the proposal](device-links-architecture-proposal.md#existing-terminal-path-to-verify). |
| B5. Retained state | Accept. Pre-accept queues, active connections, draining work, actors and mappings need separate measurements. The patch has real limits but allocates custom addresses before TLS and admits some unproven bootstrap peers. Show known-peer recovery at capacity. |
| B6. Enrollment transaction | Accept. Validate machine identity and role before review. Save the canonical binding, uniqueness key and pair generation in one local transaction. A reconnect validator cannot repair a mismatched grant. Keep the [owner secret](device-links.md#identity-secrets-and-the-trust-list) separate. |
| B7. Committed host | Accept the host fence and activation receipt. Decline receipt replay on a new connection for version one. It extends access for incomplete keys and requires durable recovery deadlines. A lost receipt can leave the joiner active locally and host closed. Expose it and allow retirement. See the [crash table](device-links-architecture-proposal.md#crash-recovery). |
| B8. Network evidence | Accept. Discovery cannot certify the interface used. The custom physical path remains separate. The non-loopback responder configuration establishes scope in source. It does not establish an observed disclosure on every platform. Retain independent capture tests. |

### Verification record for revision 2

| Evidence | Scope and limit |
| --- | --- |
| Rechecked in Reverie at `ddd25d6dca85` with local changes | Pairing (former `packages/reverie-core/src/peer/pairing.rs`), [removal](../../../packages/reverie-core/src/peer/mod.rs), dispatch (former `packages/reverie-core/src/peer/serve.rs`), terminal lease (former `packages/reverie-core/src/peer/terminal.rs`), [engine request](../../../apps/desktop/src-tauri/src/terminal/runtime/remote.rs), [IPC write](../../../apps/desktop/src-tauri/src/terminal/host/protocol.rs), [roster replacement](../../../apps/desktop/src-tauri/src/session_files.rs) and both application lockfiles. |
| Second implementation | Rechecked transport, admission, membership, pairing and endpoint selection. The removal responder is marked unused. Also checked the vendor patch and address mapping code. |
| Rechecked dependency sources | Published Iroh and Noq 1.7.0 registration, hooks, TLS, stream acceptance, write and drop behavior, queue defaults, actor timer and mappings. Checked upstream issue and PR descriptions. No assumption that an open change shipped. See [linked sources](device-links-architecture-proposal.md#evidence-that-changes-the-decision). |
| Earlier comparison, local test logs retained | The 73 passes were an aggregate across packages. Mesh tests were `admitted_sessions` 10, `async_admission` 9, `authenticated_transport` 10, `bootstrap_transport` 7 and `not_admitted` 5. Join-code and discovery tests added 9 and 7, digits 8 and core join 8. The core join filter initially selected zero tests. The corrected run enabled `host-peers`. These are existing implementation tests only. |
| Reported by the reviewers, not reproduced here | A reports a patch dry run. B reports accepted early data with a false stream flag, and instrumented forward and reverse counts of 8/8 after eight refusals and close with the endpoint retained. The probes establish neither an unauthorized effect nor retained memory after final drop. B's other test runs are separate. |
| Unverified | No prototype, interoperability, deterministic scheduling, failure injection, cross-interface capture, physical mobile run or independent cryptographic validation in this revision. No shipping guarantees follow from the test counts. |

## Original comparison before independent review

This section preserves the reasoning reviewed by both auditors. Use the decisions above wherever they differ.

Keep one crate. Offer pairwise pairing as the easy entry point and let an application with existing membership rules use the same transport directly through a restricted API. Each application has exactly one authority that can grant and withdraw access.

This changes my earlier API recommendation. The camera example exercises different roles but assumes both products can adopt the crate's trust list. A second consumer with an existing membership system needs to enroll a device, rotate a key and revoke access without ever creating a second trust record. The [current sketch](device-links.md#the-reusable-crate) can't do that. An injected storage backend still has to implement the crate's pairwise trust decisions.

## Changes before step 1

### Account for state retained by the endpoint

T3 caps simultaneous handshakes. It leaves out state that can survive the handshake. In Iroh 1.7.0, [registration completes before the veto](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint/connection.rs#L346-L363). Starting [remote state](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/remote_map.rs#L321-L378) creates an endpoint mapping. The [map implementation](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/mapped_addrs.rs#L316-L381) inserts both directions. I found no eviction or capacity limit there. The [public hooks](https://docs.rs/iroh/1.7.0/iroh/endpoint/trait.EndpointHooks.html) offer no inbound check of the authenticated key before registration. This is a source finding. The memory cost in a running build still needs measurement.

- Budget pending attempts and bytes, authenticated but unadmitted connections, connections still draining, retained mappings and active streams separately. Reserve capacity for outbound recovery. Count work until the underlying resource is released, even if the calling task has stopped waiting.
- Measure these counts on the pinned shipping build through normal turnover, refusals, failed pairing, cancellation and shutdown. Verify a known peer can still reconnect. A hard cap needs a recovery path when full. Prove that a controlled drain and rebind preserves identity, invalidates old handles and refreshes routes before relying on it.
- Before adopting a replacement transport in a consumer that already checks identity before registration, require equivalent guarantees or keep its existing backend. Prefer an upstream fix. A downstream patch needs an owner, a reproducible diff and regression tests on every upgrade.

### Verify the negotiated group at admission

Keep the restricted provider from D13. Also check the actual peer connection's negotiated group in both directions before delivering any protocol, including bootstrap. Fail closed on missing or unexpected handshake data. Exercise this against the exact locked dependencies, including resumption. The [first probe](device-links-audit.md#source-and-build-checks) verified a full handshake with one backend. It doesn't establish every feature combination or resumed session.

Narrow D17. The hybrid design can retain classical protection if the ML-KEM component loses its cryptographic strength while the rest works as designed. It cannot limit the impact of an arbitrary implementation defect. Keep backend selection private to the factory and review the full dependency graph for each shipping application.

### Separate route selection from network guarantees

Keep D3 and D16 for Reverie. A second consumer may require physical LAN only, with sockets tied to the selected interface and checks on both ingress and egress. That policy can exclude Tailscale. Give each network profile its own explicit guarantees and refuse unsupported profiles. No invitation can enable a relay or weaken local policy.

Treat interface, permission and network changes as lifecycle events even if an IP address stays the same. Withdraw announcements, discard stale routes, cancel obsolete dials and refresh invitations. Keep valid candidates from a mixed list after validating each. Let Android supply the current network and its addresses. Test discovery and UDP independently on two interfaces. A socket binding says nothing about where a platform DNS-SD service advertises.

Bound discovery before it reaches the UI. Cap outstanding instances, addresses and record bytes. Coalesce changes by interface and instance, expire entries and expose a stopped browser. Keep D4. A rotating name alone cannot conceal a stable public key elsewhere in the record.

## Public API before step 2

Use one private endpoint factory and two ways to configure it. These are proposed contracts, not implemented Rust APIs.

| Responsibility | Pairwise consumer | Consumer with managed membership |
| --- | --- | --- |
| Authority | `PairedNode` owns pending and active grants in the injected store. | `Endpoint` uses an existing identity and a live policy provider. Only the application's membership transaction decides enrollment. |
| Bootstrap | Invitation, matching number and single-use approval. | Restricted exchange for proof, description, approved intent, evidence and result. The application defines the wire format and commits its decision. |
| Admission | Compare the two stored pairing IDs. Run the application preface before delivery. | Resolve the authenticated endpoint to a device and current enrollment in the selected network. Run that protocol's bounded preface before delivery. |
| Live context | Peer, pairing and connection IDs. One winner per pairing. | Peer, authoritative membership generation, protocol purpose and connection ID. Separate purposes can coexist. |
| Removal | Remove the exact pairing. Suspend on uncertain storage failure. | A policy change fences every affected handle, pending dial and queued write. The crate never writes back a parallel grant. |

Keep these invariants common to both entry points.

1. Configure a bounded set of versioned protocols with allowed roles, directions and limits. Deny unregistered protocols. Scope duplicate resolution to the relationship and purpose. Keep exact app versions and owner actions in Reverie.
2. Use separate types for a bootstrap exchange, a preface and an admitted link. Supply an expiring, connection-bound proof facility with fixed protocol labels. Allow a bounded exchange on the same connection after proof. Bootstrap can never open application streams. Give consumers no raw Iroh handle, private key export or unrestricted exporter.
3. Fill a gap in [admission steps 4 and 5](device-links.md#admission). The app must validate machine identity, version and role before it can receive a link. Register a validator at startup. Give it only the bounded preface and authenticated context. Recheck the generation after it returns. Deliver only after mutual acceptance. The single receiver must dispatch by context. The next link after pairing may belong to a different peer.
4. Subscribe to authority changes before the first check. Distinguish temporary unavailability from denial. Bound fresh authorization by the original deadline, recheck the current binding after waits and stop when the provider disappears. A notification by itself cannot serialize revocation with an effect. The authority must invalidate the local generation at the same ordering point as reservation.
5. Recheck writes when backpressure clears, including writes already queued inside the crate. Distinguish definitely unsent from possibly sent. A successful write says nothing about application commit. Keep [receipts and replay policy](connections.md) above the transport. Confirm shutdown only after native work has stopped.

## Pairing corrections for the revised plan

### Resolve the lost final reply

[Step 6](device-links.md#pairing) lets the joiner activate on its first successful link if the host's reply is lost. [Admission step 2](device-links.md#admission) rejects the pending record on that same joiner. The host may already have committed. The blanket test that every crash leaves no active trust contradicts this outcome.

Add a completion-only exchange for an exact pending grant. The joiner authenticates the pinned host again. The host checks the same peer, namespace, pairing ID and enrollment binding against its committed state. Within the original deadline it can repeat the commit acknowledgement. The joiner saves activation before starting normal admission on a fresh link. Never reopen the original invitation, run a second enrollment or expose application streams during recovery.

Distinguish local commit from confirmed delivery in storage and UI. If the deadline passes, clear the pending side and surface any unconfirmed committed grant on the host for removal or replacement. A timeout proves neither success nor rollback. Test a crash before and after each write, loss of each acknowledgement, restart, expiry, removal during recovery and a new pairing with the same peer key. The invariant is that neither side can use a pending grant for application work.

### Bind approval to the complete decision

Keep the invitation and matching number in D15. Typing a short secret into another device would be a different protocol. Keep displaying, dialing and approving independent so a phone can remain dial-only and a different consumer can have the approver dial.

T5 assumes the invitation itself is authentic. Pinning proves possession of the key in the imported invitation. It cannot tell the importer who supplied that invitation. This matters for two desktops because the joining desktop also grants control and currently treats paste as consent. Have both desktops confirm the matching number on the intended devices before either commits. Keep a separate decision for a viewer-only phone. If import remains consent, document the trusted transfer requirement and the consequence of importing a substituted invitation.

Define the attempt identifier in the invitation format. Currently the proof references an attempt without specifying its encoding. Bind the UI token to the exact authenticated keys in role order, namespace, method, connection, attempt and canonical enrollment data the user approved. Cover both sides' machine and device-kind bindings. Reject a changed description or role. Keep separate proof and comparison labels. The [TLS exporter transcript](https://www.rfc-editor.org/rfc/rfc8446.html#section-7.1) alone doesn't bind client authentication.

Serialize proof processing. Recheck the absolute deadline, cancellation and network generation after each wait and before every commit. Test a stalled proof across sleep and a late approval after an invitation was replaced. Keep a route refresh for an already trusted device separate from creating a new grant.

## Acceptance test for a second consumer

Compile an external fixture against only the public API before freezing it. Give it an existing key, a fake membership authority and no pairwise store. Run two real endpoints.

1. Have the candidate display an invitation and the approver dial. Exchange evidence on the restricted channel. Declining the request must leave no grant. After approval, lose the final reply and verify that retry cannot enroll twice.
2. Admit one control connection and one bulk connection for the same device. Reject a disallowed purpose. Rotate the device key while a preface is waiting. The old result cannot authorize the replacement key.
3. Pause a write, revoke membership, resume and verify no new reservation succeeds. Drop the policy provider. Verify fail-closed behavior, bounded shutdown and no hidden roster on restart.
4. Run the same transport tests with the pairwise entry point, a dial-only phone and two desktop peers. An unrelated reconnect must never satisfy the caller waiting for a specific pairing.

For migration, first compare a single existing protocol in both directions against its current implementation. Preserve its ALPN, framing, exporter context, identity and denial semantics, or explicitly version the change. Keep optional capabilities such as datagrams out of the pairwise API until a consumer needs them. Transport replacement and membership migration are separate decisions.
