# Independent review of shared device transport

2026-12-13 · [Proposal](device-links-architecture-proposal.md) · [Current decisions](device-links.md) · [Application contract](connections.md)

Revise the boundary. Keep the implementations independent for now. Prototype a private Iroh driver in Reverie under D12. The first candidate for sharing is the work below protocol admission, especially the resource controls and their tests. Both applications need those controls. They disagree about when a connection becomes usable, who chooses a winner and what evidence a write needs.

| Decision | Recommendation |
| --- | --- |
| Prototype | Proceed with disposable identities and loopback first. Test a real existing protocol before designing a common public API. |
| Two shared packages and API freeze | Defer both. Keep a separate pairwise module with one authority. A camera fixture checks usability. It cannot establish demand for a second package or compatibility with membership. |
| Reverie migration | Hold. Keep SSH through the installed Mac and Windows gates. Resolve the admission, removal and recovery findings below before using real grants. |
| Membership migration | Keep the current backend. Require equivalent resource bounds, policy enforcement and bidirectional wire tests for each family proposed for migration. A successful session test authorizes no other family. |

This is a review of the working trees at Reverie `ddd25d6dca85` and a separate implementation. Both had local changes. The proposal was untracked. I checked the [first audit](device-links-audit.md) and [reuse audit](device-links-reuse-audit.md) against the implementations. The shared API does not yet exist. A design gap below means the proposed guarantee is unproven.

## Findings that change the boundary

### 1. High. The proposed admission contract cannot preserve the existing wire

[Admission steps 3 and 4](device-links-architecture-proposal.md#admission-sequence) promise delivery after both accept and compatibility with the existing preface. The other implementation lets the responder enqueue its reply, authorize locally and finish. The initiator must still receive, validate and authorize. Lose that reply and the responder has no evidence the initiator accepted. A generic validator returning success cannot supply that evidence.

Winner selection also has two owners in the proposal. In the other implementation, a higher replica's incoming connection can prompt a reverse dial, or become the carrier if the receiver lacks a route. The registry reserves by replica and family before negotiation. A transport that waits for a preface or discards the competing connection first can stall this sequence. Reverie's current worker (former `packages/reverie-core/src/peer/serve.rs#L29-L69`) instead checks a saved dial direction and one active connection.

Give each protocol adapter the authenticated context and a bounded decision point before negotiation. It can refuse, close and dial back, or negotiate. The driver enforces the registered direction, deadline, capacity and revocation. Pairing owns Reverie's winner. Membership keeps its registry. For Reverie, require explicit authenticated acceptance of the same transcript by each peer before local delivery. Define what each side has observed. No peer can prove the other's internal policy or continued availability. Keep the existing protocol's weaker reply semantics explicit or version a stronger exchange.

**Regression test** Drop the responder's reply and suspend the initiator's policy check. Compare old and new behavior in both directions. Exercise a sole reverse dial, a knock with a known route, concurrent session and bulk, same-purpose collisions and late closure of the loser. A stale queued link must fail on dequeue and on use.

### 2. High. Waiting for TLS does not identify early bytes

I reproduced this on stock Iroh 1.7.0. With the hybrid group mandatory, the server used `max_tls_tickets(0)`, awaited ordinary connection completion and only then accepted a stream. The client warmed its ticket cache, opened a stream using `into_0rtt` on reconnect and wrote before waiting for the handshake. The client reported accepted early data. The server read that payload with `is_0rtt() == false`. This establishes API behavior. I did not capture packet timing or demonstrate an unauthorized operation.

[Iroh configures the client cache and server early data separately](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/tls.rs#L52-L127). [Noq sets the flag at stream acceptance](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq/src/connection.rs#L1166-L1179). The earlier audit's advice to avoid the local early-data API covers only one side. Waiting for TLS still matters. It does not distinguish buffered bytes. [QUIC orders bytes within each stream](https://www.rfc-editor.org/rfc/rfc9000.html#section-2), so racing an accept loop against preface completion cannot prove send order either.

For the new wire, disable server early data if supported by the selected backend. Require fresh post-handshake evidence before effects even then. Bind the preface and every ordinary stream opener to the current admission using a fresh value released by the receiver after its checks. Reject trailing preface bytes, unexpected streams and premature datagrams. Bound initial stream credit and receive windows. Keep negotiation, completion and enrollment incapable of yielding ordinary streams. Require a fresh full handshake for enrollment and recovery unless the security review explicitly accepts resumed credentials. Verify the configured mechanism actually enforces that requirement.

**Regression test** Use a ticket-capable client against an ordinary acceptor. Queue an extra stream before the preface, delay reading it until after acceptance, repeat with a stale pairing and revoked key, and check for zero handler calls. Test a legitimate new stream arriving before the last control message is read. Specify whether to hold it within a bound or reset and reopen. Never retry a mutation.

### 3. High. A connection grant cannot authorize every later handoff

The membership check reselects both members after time observation and checks eligibility. The policy binds access to the policy instance, network, keys, family and access epoch. The admission check rejects two unrelated queued authorizers. A purpose can remain allowed while one resource loses access. A watch signal or a cached generation misses that distinction. Accounting is by logical device across key changes, while a connection must remain tied to its original key and enrollment.

Keep current membership, time checks, access epochs and operation-specific authorization in the existing adapter. Let it attach an opaque, narrowly scoped guard to a write, including replies. The driver must support a bounded wait for fresh authority and a synchronous final reservation against that same binding. A subscription only wakes waiters. Policy publication must invalidate affected reservations before publishing the new local decision. Stop, provider loss and deadline expiry fail closed. Never silently refresh an old handle into a replacement grant. Keep a separate opaque accounting owner stable across rotations.

The other implementation calls a current check, marks possible send, then polls. That sequence alone does not establish exclusion against a concurrent publisher. [Noq write_all](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq/src/send_stream.rs#L56-L80) can hand off a prefix and [drop can finish a stream](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq/src/send_stream.rs#L417-L440). Preserve the sibling's explicit abort and exact frame checks in the framing layer.

Define one reservation as one bounded native write poll or finish under the same local gate as invalidation. Release on return, including Pending. Wait outside the gate and reserve again on wake. Reset abandoned streams. Once a prefix might have escaped, report uncertain delivery. Already accepted bytes may still arrive. Keep [receipt lookup without replay](../../../packages/reverie-peer/src/viewer/outbox.rs#L157-L216).

**Regression test** Pause between authorization and native poll, after a prefix, before finish and while waiting for credit. Revoke one access with membership intact, rotate the key, then stop the provider. Assert no later handoff, no fresh quota from rotation, no accepted partial message and no mutation replay.

### 4. High. Reverie's terminal barrier protects a different invariant

[Permit::reserve](../../../packages/reverie-core/src/peer/mod.rs#L34-L47) orders command acceptance against removal under the hub lock. The receive loop (former `packages/reverie-core/src/peer/serve.rs#L150-L207`) releases that lock before terminal dispatch. Terminal dispatch (former `packages/reverie-core/src/peer/terminal.rs#L217-L274`) passes no permit. [The engine enqueue](../../../apps/desktop/src-tauri/src/terminal/runtime/remote.rs#L253-L280) checks the lease and current run. Removal can fit between the active check and enqueue with both still valid. This is a source-level race window in the current path. I did not reproduce it under scheduling control.

Carry the immutable grant and winning connection to attach, resize and input. Under a documented lock order, check the run, attachment and grid, then reserve the actual enqueue against removal. Release before waiting for the engine. Use the same rule at one-shot approval and agent delivery. Keep owner lifecycle checks, [receipt keys](../../../packages/reverie-persistence/src/peer_operations.rs#L60-L76) and [agent epochs](../../../packages/reverie-core/src/connection_service/paired/exchange.rs#L128-L200) in Reverie. An accepted owner operation can finish under its existing contract. A queued item waiting for its first reservation cannot.

**Regression test** Block immediately after the hub check, remove the pairing while the run and lease stay unchanged, then resume. Assert zero engine enqueues. Reverse the ordering and allow exactly the already accepted command. Repeat for a tool decision and an agent delivery.

### 5. High. Refusal and shutdown leave state outside the proposed counters

Stock 1.7.0 [registers the connection before the veto](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint/connection.rs#L346-L363). [Actor creation](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/remote_map.rs#L371-L381) populates [both tables](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/mapped_addrs.rs#L316-L381). In a temporary copy with read-only count accessors, eight separate loopback identities rejected sequentially by `after_handshake` moved the server's forward and reverse counts from 0/0 to 8/8, one each per refusal. They remained 8/8 after three seconds idle and after awaiting close while retaining the endpoint. This measures entries only. It says nothing about memory after final drop. [Iroh documents the UDP socket's clone lifetime](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint.rs#L1793-L1798).

A separate limit applies before application acceptance. [Noq defaults](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/config/mod.rs#L248-L257) are 65,536 pending attempts, 10 MiB per attempt and 100 MiB total buffered data. These ceilings do not describe actual memory use. [Queue checks](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/endpoint.rs#L433-L459) precede `Incoming::accept_with`. Iroh exposes [per-accept configuration](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint.rs#L1830-L1839), but [endpoint creation and ALPN replacement](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket.rs#L250-L264) construct the listener configuration separately. An accept-loop semaphore cannot set the earlier limits.

The sibling patch adds real controls. Its driver sets 32 attempts, 4 KiB each, 128 KiB total and 256 entries per mapping table. It reserves outgoing connection capacity. It does not reserve every mapping needed for recovery. The route table maps custom and relay routes before TLS. The join handler admits unknown bootstrap keys before proof. The admission policy also passes recognized refusals to a later denial. A pre-registration hook alone cannot bound these paths.

Make the backend demonstrate listener limits, early identity refusal, bounded mapping lifetime and native counts before reuse. Prefer upstream support. If a patch is necessary, assign ownership and verify it against each locked build. Retain a single identity owner across rebinds. Preserve outstanding byte charges and separate endpoint claims. A timed-out drain must keep its claim. A diagnostic reset to zero is a bookkeeping event.

**Regression test** Fill each table separately, change ALPN, and reconnect a known peer at a new address. Repeat with an outstanding payload, cancelled bind and held endpoint clone. Verify refusal, independent outbound capacity, actual socket reuse after drain, new route publication and rejection of old handles. Test bounded recovery without repeatedly disrupting healthy sessions.

### 6. High. Consent must bind the application grant in the same transaction

Current desktop pairing (former `packages/reverie-core/src/peer/pairing.rs#L181-L264`) waits for two approvals, checks duplicate machine IDs and keys, and saves the peer before its final acknowledgement. The plan's paste-as-consent would weaken that check. The proposed `PairedNode::start(..., app_preface)` only shows validation at reconnect. It gives no clear owner for validating the enrollment before consent, persisting the binding and enforcing uniqueness during replacement. A separate machine-to-key database would allow two inconsistent commits.

Reverie should validate the bounded enrollment, reject local or colliding identities and unsupported device roles, and render the exact privileges on each screen. Treat a name, version or device kind as a peer claim. Pinning it does not attest hardware. Require explicit comparison on both desktops. For phones require the desktop's explicit grant and a deliberate choice of the intended host on the phone. A substitute invitation pins a substitute. Specify an independent trusted comparison of the intended screens and review the short-code protocol under substitution before claiming a guessing probability.

Pairing should store the canonical app binding and uniqueness key with the pair generation in one revision-checked transaction. Bind both keys in role order, namespace, attempt, method, connection and enrollment digest to the reviewed transcript. Use independent labels and bind the subsequently assigned pairing ID into each save and commit acknowledgement. [TLS exporter derivation](https://www.rfc-editor.org/rfc/rfc8446.html#section-7.1) alone misses client authentication. Keep the [owner's digest secret](../../../apps/desktop/src-tauri/src/peers.rs#L94-L108) independent of the imported transport seed. Fail closed on missing keys with surviving grants. Never replace a grant during route refresh.

**Regression test** Substitute the invitation, change a role after display, collide on a UUID, race a second claim, replay a UI token after sleep, and restore a roster with a replaced local key. Expect no new authority or prompt from an unrelated key. A stale remove action must target only the exact old generation.

### 7. High. Committed but unconfirmed needs an explicit access rule

The [state table](device-links-architecture-proposal.md#optional-pairwise-protocol) separates commitment from delivery but leaves host admission and the evidence of delivery unspecified. A peer that saved pending already knows the pairing ID. It can claim activation. Disk state on another machine cannot be verified by TLS. The durable security decision must be local.

I recommend this conservative recovery contract. It adds a joiner activation receipt and keeps host access closed until the receipt. Both sides must still pass fresh admission. This changes the proposed wire and needs review.

| Last durable event before interruption | Host | Joiner | Allowed recovery |
| --- | --- | --- | --- |
| Before first save | None | None | Forget attempt. Start fresh. |
| Host saves pending | Pending | None | Expire without access. |
| Joiner saves pending, including lost saved reply | Pending | Pending | No commit evidence. Expire both and require fresh pairing. |
| Host commits, including lost commit reply | Committed, fenced | Pending | Replay only the current decision on the exact completion channel within the original deadline. |
| Joiner activates, including lost activation receipt | Committed, fenced | Active locally | Repeat the receipt on completion. Ordinary host access stays closed. |
| Host records receipt | Active | Active | New mutually admitted link. Duplicate receipts have no effect. |
| Removal or supersession at either end | Local retired generation wins | Other end may still show stale trust | No completion can recreate a local grant. Require a fresh decision to pair again. |

Persist the attempt binding and recovery deadline independently of the invitation secret. Recheck the exact revision, cancellation and deadline inside the commit operation. If time cannot be trusted after restart, stop recovery and require fresh pairing. Surface unresolved commits, fence them and permit explicit retirement. If the final receipt never arrives, show the unresolved relationship on reconnect and require retirement before replacement. Keep old generations retired across replacement and rollback. A revision in the same restored backup cannot detect rollback by itself. Exclude grants from restore or require fresh pairing when restoring trust state. A malicious peer can acknowledge without saving. Consent is what authorizes it.

[Current removal](../../../packages/reverie-core/src/peer/mod.rs#L268-L282) returns early on save failure and leaves the peer in memory. [File replacement](../../../apps/desktop/src-tauri/src/session_files.rs#L43-L58) can report an error after rename during directory sync. Fence first, distinguish committed, definitely failed and unknown outcomes, and reconcile before another writer proceeds. If no durable fence can be written, the old disk image is indistinguishable from a restart before removal. Report that explicitly. A guarantee across that failure needs an independent durable disable mechanism or a startup policy requiring local reauthorization.

**Regression test** Kill either side before and after every row and drop each reply. Inject failure before rename and after rename. Race recovery with re-pairing, delayed UI approval, expiry, removal and restoring an older backup. Verify both the durable state and which operations can actually execute.

### 8. High for physical presence. Discovery cannot certify the route

Reverie's D16 accepts exposure beyond private paths. [Builder address filtering](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint.rs#L649-L660) controls publication. [NAT traversal can precede refusal](https://docs.rs/iroh/1.7.0/iroh/endpoint/trait.EndpointHooks.html#method.after_handshake). [Port mapping defaults to enabled when compiled in](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/portmapper.rs#L34-L52). Explicitly disable it, hosted lookup, relays and key logging. Allow only validated IP routes for this profile, including after resolution. Review the final unified feature graph and select the provider explicitly. The [current hybrid example](https://github.com/n0-computer/iroh/blob/395220b7901c9457534049d3f16dc75652155199/iroh/examples/hybrid-key-exchange-only.rs#L1-L20) explains the impact on relay TLS. Preserve D13 and narrow D17 as proposed.

The other implementation requires a channel from confined sockets. The local network policy removes ordinary IP and relay fallback. The socket layer constrains sockets and checks sends and receives. This is a security input. Only a backend enforcing that profile can issue such evidence. Leave that backend and its custom address format in place. Keep discovery outside the trusted driver. Discovery uses an unbounded sender and the change handler compares bind lists. Neither interface by itself proves bounded delivery or detects a changed Android network with identical binds.

**Regression test** Capture UDP and discovery separately on two interfaces with discovery on and off. Replace the network with the same IP, withdraw permission, import mixed routes and enable dependency defaults transitively. Require bounded callbacks at the producer, invalidation by network generation, no forbidden services and no physical-presence result from a general IP path.

## Smallest useful prototype

1. Keep a private identity owner, fixed protocol registrations and a bounded driver. Separate pre-dial route checks, synchronous authenticated screening before registration, and asynchronous protocol admission. Keep raw handles inside. Bind a single purpose and direction to each negotiated ALPN. Reject duplicate registrations and fallback across trust classes.
2. Give each adapter a restricted inbound handler and correlated outbound result. Preserve caller cancellation, deadlines, original resource charges and typed denial versus unavailability. A bounded paired-link receiver belongs on the pairwise facade. Revalidate buffered results, release undelivered work on receiver closure and keep capacity for management. A generic byte handle cannot enforce the meaning of enrollment messages. A trusted, bounded codec must own that check.
3. Run a real sibling session against the proposed driver in both directions before packaging. Preserve the exact ALPN, four-byte length, response framing, negotiated limits, fixed exporter label and context, denial codes and knock behavior. Separately exercise the pinned bootstrap exchange through ticket, evidence and welcome on the same connection. Membership can commit before welcome. Do not translate that into a pairwise grant. The removal lookup also uses bootstrap, but its responder is unwired. Treat that as an integration gap.
4. Share the regression cases now. Extract the driver only if both real adapters can use the same implementation without losing a guarantee or duplicating policy. Otherwise keep independent drivers and pursue the smallest common upstream resource changes. Keep consent, completion and any release decision separate from this prototype.

### Public API acceptance criteria

| Capability | Who can use it | Required behavior |
| --- | --- | --- |
| Restricted exchange | A single registered handler for the negotiated purpose | Pinned peer where known, direction, attempt lifetime, fixed channel binding, aggregate byte and message budgets. No promotion or generic stream access. |
| Admission | Protocol adapter | Returns validated immutable context or a typed refusal. Preserve temporary deferral, authority loss and confirmed denial separately. A generic close cannot assert remote removal. |
| Paired link | Reverie dispatcher | Carry typed peer, pairing and fresh shared connection IDs plus the validated machine binding. Match a waiter by pairing and purpose. Distinguish cancellation of a wait from cancellation of enrollment. |
| Effect reservation | Driver for I/O, application for local work | Borrow the exact live generation for one nonblocking handoff. No reusable permission token. No await under the gate. |
| Removal and shutdown | Authority for trust, identity owner for drain, application for cleanup | Report durable removal, local suspension and incomplete cleanup separately. Retire terminal leases, cached views and agent routes before reporting full success. |

Keep the two entry points separate at compile time. Test that bootstrap, completion and preface handles have no ordinary open method, that a paired caller cannot access the underlying endpoint, and that the membership build has no pairing store. This protects against misuse by trusted code. It cannot isolate a hostile application process that supplies the key.

## Verification record

- [Latest published Iroh](https://github.com/n0-computer/iroh/releases/tag/v1.7.0) was 1.7.0. I compared the published source at `21eba9a7` with [upstream HEAD](https://github.com/n0-computer/iroh/tree/395220b7901c9457534049d3f16dc75652155199). The endpoint, connection, hooks, TLS, socket, remote map and mapped-address files checked were identical. Neither Reverie lockfile resolved Iroh.
- The temporary macOS probes used Rust 1.97.1, Iroh and Noq 1.7.0, rustls 0.23.49 and ML-KEM 0.3.8, with Iroh defaults off and `tls-ring-ml-kem`. The early-stream test used stock source. Only the mapping probe added instrumentation.
- The sibling's locked mesh graph resolved vendored Iroh 1.4.2, Noq 1.4.0, rustls 0.23.46, AWS-LC and unstable custom transports. A local check verified the recorded diff. The locked transport unit selection passed 29 tests and the carrier probe package passed 17. The locked Reverie worker selection passed five tests. An initial locked run found workspace lockfile drift during concurrent edits. The later in-place locked run passed without a lockfile edit by the reviewer.
- These checks did not exercise a shared implementation, end-to-end membership migration, installed Windows builds, mobile hardware, multihomed captures, crash injection or an independent cryptographic review.
