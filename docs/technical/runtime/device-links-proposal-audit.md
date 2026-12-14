# Shared transport proposal audit

2026-12-13 · [Proposal under review](device-links-architecture-proposal.md) · [Current plan](device-links.md) · [First audit](device-links-audit.md) · [Reuse audit](device-links-reuse-audit.md)

Revise the proposal. Build the prototype as Reverie's own single crate on stock Iroh. Keep the second implementation on its current backend. Do not create the shared two-package workspace yet.

The proposal's statements about Iroh are accurate. They do not support the packaging decision, and the two transports differ in the places the proposal treats as common. This audit reviewed documents and source. Nothing described in the proposal is built.

## Verdicts

| Question | Verdict |
| --- | --- |
| Prototype | Yes, as `packages/device-link` in Reverie. One crate, stock Iroh 1.7.0, with findings 2, 3 and 5 applied. Not as a shared workspace. |
| Freeze the API | No. |
| Reverie cutover from SSH | Unchanged. The [existing gates](device-links.md#cutover-plan) apply. |
| Second implementation migration | No. Keep it independent. |

## Findings

### 1. The shared layer would be a third implementation

**Severity: high.** Affects the premise in [Why share this much](device-links-architecture-proposal.md#why-share-this-much).

Evidence:

- The second implementation pins a vendored Iroh `=1.4.2` with the aws-lc-rs provider and Iroh's unstable custom transport feature. It runs a manual accept loop and opens a separate QUIC connection per protocol family across six ALPNs. No simultaneous-dial resolution was found in its transport. It has no pairwise device list.
- Its transport directory is about 6,000 lines. No layer in it names only Iroh and runtime types. The configuration fixes the protocol families in one enum, and the gate trait has one method per family.
- Reverie's plan uses stock 1.7.0 with the ring ML-KEM feature, [one connection per paired relationship](device-links.md#reverie-protocol-on-streams) and a dial tie-break.

Consequence: `device-link` cannot be extracted from either codebase. It would be written new and then both products would have to move onto it. The benefit claimed in the options table, one fix with a regression test every consumer runs, only exists after the second implementation migrates. The proposal defers that migration, and its own stop rule may forbid it.

Correction: build `device-link` for Reverie alone. Revisit sharing when the conditions in [What would justify sharing later](#what-would-justify-sharing-later) hold.

Test: none. This is a scope decision.

### 2. Revocation ordering gets two owners

**Severity: high.** Affects the invariant that removal and reservation share one ordering point ([first audit, finding 6](device-links-audit.md#6-removal-must-fence-work-already-handed-to-the-app)).

Evidence:

- Today one type owns it. [`Permit::reserve` and `Network::remove`](../../../packages/reverie-core/src/peer/mod.rs) take the same `Hub.state` mutex.
- The second implementation has no reservation. A comment in its `admission.rs` describes the per-connection binding as a policy view and explicitly not a lease. The write path authorizes, checks, then polls the native write with no lock held.
- The proposal places reservation in the transport and the grant in the authority. It then says the two "need a shared local ordering point" and asks the managed adapter to prove one.

Consequence: the one invariant the first audit called a blocker is split across a trait boundary. The managed side would also need machinery it does not have today.

Correction: `device-link` defines the grant cell. Revoke is synchronous and returns only after no reservation closure is running. The authority holds the revoker and nothing else. It calls revoke before its durable commit and reports removal after it.

One related note. The current `remove` returns on a failed roster save before dropping the peer, so access continues. The plan's suspend-on-failure rule is new behavior and an improvement. Keep it.

Test: race revoke against many reserving threads. Assert no closure starts after revoke returns. Run it under a model checker or a stress loop.

### 3. Mutual admission conflicts with the no-header rule

**Severity: medium.** Affects [admission steps 3 and 4](device-links-architecture-proposal.md#admission-sequence).

Evidence: step 4 says to deliver only after both sides accept and to resolve competing dials. Both need bytes on the wire. The [current plan](device-links.md#admission) puts them in a crate-owned link preface. Step 3 says the transport must never prepend a header to an existing protocol.

Consequence: for a managed protocol the transport can guarantee local admission only. Mutual acceptance becomes whatever that protocol's own preface does. The shared guarantee is smaller than the proposal states.

Correction: state that `device-link` guarantees local admission. Give mutual acceptance and dial resolution to the layer that owns the preface, which is pairing.

Test: two endpoints where one side's validator accepts and the other rejects. Assert the accepting side never delivers a link.

### 4. The decision-changing evidence is true, tracked upstream and not a packaging argument

**Severity: medium.** Affects [Evidence that changes the decision](device-links-architecture-proposal.md#evidence-that-changes-the-decision).

Confirmed in source, on the 1.7.0 release and on `main` at commit `395220b` (2026-12-10):

- [Registration runs before the veto](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint/connection.rs#L346-L363).
- [The address map](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/mapped_addrs.rs#L316-L381) has `get` and `lookup` only. Nothing removes an entry.
- [The hooks](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint/hooks.rs) offer no inbound check before registration.

Not in either earlier audit:

- Upstream tracks the mapping growth in [issue 4293](https://github.com/n0-computer/iroh/issues/4293). A maintainer's [pull request 4723](https://github.com/n0-computer/iroh/pull/4723) is open and was updated on 2026-12-07. It removes an endpoint mapping when that remote's state actor stops. An older alternative is [4447](https://github.com/n0-computer/iroh/pull/4447).
- Validation before registration is [issue 3535](https://github.com/n0-computer/iroh/issues/3535), open since October 2025.
- Each fresh authenticated key also holds a remote state actor for [60 seconds of idle time](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/remote_map/remote_state.rs#L68-L74). That costs more than the mapping entry. A cap on simultaneous handshakes does not bound it.

About the vendor patch:

- It caps mappings at insertion and never evicts. Its README says a host must replace the endpoint to reclaim them. Reverie has to admit unknown keys on the pairing ALPN while an attempt is open, so a full table would block pairing until restart. Upstream's eviction suits Reverie better.
- It renames public error variants, so it is an API fork.
- Cargo applies `[patch.crates-io]` only from the root manifest of the final build. A shared crate cannot carry the patch. Each application would vendor it separately.
- Measured: the patch applies to the 1.7.0 source in a dry run, all eight files, no rejects. It was not compiled.

Consequence: the finding is a reason to count retained state and follow upstream. It is not a reason to share a crate. Sharing would make Reverie ship a forked transport it does not otherwise need. [T3](device-links.md#threats-and-defenses) already accepts loss of availability to a LAN attacker.

Correction: Reverie stays on stock Iroh. Add the actor lifetime to the resource budget. Track 4723 and 3535, and reassess when either lands.

Test: on the shipping build, complete handshakes from many fresh keys against the link ALPN. Record actor count, mapping count and memory through the 60 second idle period. Verify a known peer can still connect during and after.

### 5. The completion-only exchange is more protocol than the failure needs

**Severity: medium.** Affects the pending-grant invariant in [Lost final reply](device-links-architecture-proposal.md#optional-pairwise-protocol).

Evidence: the exchange adds a third admission class that a pending key can reach, plus a durable committed-but-unconfirmed state. It covers one lost reply inside a two minute window.

Consequence: a larger state machine and more surface before activation, for a failure whose worst case is pairing again.

Correction, as a design option that needs the same protocol review:

1. A pending joiner may dial the link ALPN before its deadline.
2. The host answers the pairing ID preface only for an active record, so a matching preface is the commit evidence.
3. The joiner saves activation before the link is delivered.

The invariant holds. A pending grant never authorizes application work, and no new exchange exists. Expiring and pairing again is also acceptable, as the [first audit allowed](device-links-audit.md#4-pairing-needs-an-exclusive-attempt-and-a-recoverable-finish).

Test: drop the host's final reply. Assert the joiner activates only through a matching preface, that no application stream opens before the activation write, and that a host still pending refuses the dial.

### 6. Both-desktop consent: agree

**Severity: medium if left as planned.** Affects consent to grant control.

Evidence: the current implementation has both desktops compare and approve (pairing.rs (former `packages/reverie-core/src/peer/pairing.rs`)). Step 2 of the [plan's ceremony](device-links.md#pairing) made import the joiner's consent, which removed a check that ships today.

Correction: adopt the proposal's recommendation and amend the plan's step 2 for desktops. Decide phone consent separately, as proposed.

Test: import a substituted invitation on a desktop. Assert no grant exists on the joiner until its user confirms.

### 7. `device-pairing` as its own package has one consumer

**Severity: low.** Affects the dependency diagram.

Evidence: the second implementation has its own ceremony and a roster held in its membership layer. It would never use this package. The camera fixture is a test, not a consumer.

Correction: keep one crate, as D12 and the [reuse audit](device-links-reuse-audit.md) say. Make pairing a module behind the facade with the endpoint private. Split it out when a transport-only consumer exists.

## Answers to the audit brief

| # | Answer |
| --- | --- |
| 1 | Not answerable from a design. The proposal closes bootstrap and early data on paper. The completion exchange is the new path worth removing (finding 5). |
| 2 | The second implementation already does this with its own gate and rechecks. It does not need a shared crate to keep doing it. |
| 3 | In Reverie today, the `Hub.state` mutex. In the proposal, unspecified (finding 2). An operation already reserved may finish. |
| 4 | Not with host-only confirmation. See finding 6. A matching number says nothing about where the invitation came from. |
| 5 | Open. The proposal names the unconfirmed-removal case itself. Finding 5 removes one of the surviving record types. |
| 6 | Before rejection on stock 1.7.0: one mapping entry per fresh key for the endpoint's lifetime, and one actor for 60 seconds. Source reading only. No bound was measured. |
| 7 | Yes, and it already happens. The second implementation binds its UDP sockets to physical interfaces, while its mDNS responder runs on every interface except loopback. Cargo feature unification is a second route, as the first audit found. |
| 8 | See findings 1 and 4. Extraction would weaken the second implementation's bounded tables and pre-registration check unless Reverie also ships the fork. |

## What would justify sharing later

- The second implementation moves to stock Iroh at Reverie's version, after upstream closes the registration and mapping gaps.
- A layer with no product types falls out of its transport on its own merits. Extract from there, because that is where the tests are.

Until then, share the regression scenario list between the two projects. The second implementation's local network socket library depends only on OS socket crates. Consider it if Reverie ever wants a physical-LAN profile.

## Evidence and limits

| Class | What |
| --- | --- |
| Source, read directly | Iroh 1.7.0 from the crates.io archive (commit `21eba9a`) and `main`. Upstream issues and pull requests. Reverie's `packages/reverie-core/src/peer/`. The second implementation review covered the vendor patch and its README, write and admission logic, release notes on public hook testing and the mDNS responder. |
| Source, read by a subagent and not rechecked | The second implementation's feature flags, ALPN count, connection topology, line counts, trust ownership and test counts. |
| Measured | The patch dry run against 1.7.0. `cargo search` reported 1.7.0 as the latest release. |
| Not done | No endpoint was run. Nothing was built or compiled. No test suite was executed. |

The proposal's figure of 73 focused tests matches the sum of eight carrier test targets in the second checkout. No named filter produces that number, so treat it as unconfirmed.
