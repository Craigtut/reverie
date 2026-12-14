# Device links handoff for the proposal author

Please revise [the architecture proposal](device-links-architecture-proposal.md) before recommending a shared workspace. Keep Reverie and Animus independent for now. The useful next experiment is a private Iroh driver in Reverie and a compatibility test against one real Animus protocol. Defer extracting packages, freezing the API and migrating either product.

The [independent review](device-links-architecture-review.md) has eight findings with source locations, regression tests and a crash recovery table. Treat each finding as a claim to check. If you disagree, record the counterexample or test that changes the conclusion.

## What to change in the proposal

1. **Separate transport from admission policy.** The driver owns endpoint construction, authenticated peer and protocol checks, resource limits, bounded I/O and shutdown. Give the protocol adapter a decision point before negotiation. Animus sometimes closes an incoming connection and dials back. Its responder can finish before the initiator validates the reply. Preserve its registry and existing wire semantics, or propose an explicit version change. Pairing owns Reverie's winner and mutual acceptance rules. Specify what each side has actually observed before it releases a link.

2. **Define when bytes can have effects.** In a stock Iroh 1.7.0 loopback test, the client reported accepted early data. The server waited for TLS completion, used `max_tls_tickets(0)` and read that stream with `is_0rtt() == false`. This establishes API behavior only. Explain how a queued stream will prove it belongs to the current admission. Include bootstrap, completion, resumption and a second stream arriving before the preface finishes.

3. **Name the exact revocation boundary.** Show how invalidation orders against one native write poll, finish or application enqueue. A blocked writer must reserve again on wake. Preserve Animus's ability to withdraw one access while membership remains valid. In Reverie, trace removal through terminal dispatch to the engine enqueue. The current run and lease checks leave a possible race after the hub lock is released. Record this as a separate existing-code issue until a deterministic test confirms or rules it out.

4. **Specify consent and recovery.** Put the approved machine identity, role and pairing generation in one durable transaction. Keep two-desktop confirmation and phone consent explicit as decisions for the owner. Define whether a committed host can grant access after a lost final reply. Evaluate the review's proposed activation receipt and its cost of another lost-message case. Cover expiry, restart, replacement, rollback and a removal write whose outcome is unknown. No pending or retired grant may authorize work.

5. **Make resource limits and network guarantees testable.** An instrumented Iroh 1.7.0 server retained eight entries in each mapping table after rejecting eight identities and awaiting close while still holding the endpoint. Memory after final drop was unmeasured. Explain which limits apply before acceptance, which survive rejection and how a known peer reconnects at a new address when tables fill. Keep Animus's physical LAN evidence separate from Reverie's LAN and Tailscale policy. Discovery supplies expiring hints only.

## What would justify sharing

Move the real compatibility test ahead of the packaging decision. A camera fixture can exercise the pairing API. A fake authority can exercise races. Neither establishes compatibility with Animus.

Compare the current and proposed drivers in both directions for one real session protocol. Preserve framing, channel binding, denial behavior, reverse dialing, simultaneous control and bulk, and resource accounting across key rotation. Exercise revocation during a blocked write and recovery after saturation. If this requires raw Iroh handles, a second trust list or weaker enforcement, keep independent drivers and share tests or upstream fixes.

## What to return

Return a revised proposal with an ownership table, admission sequence, crash recovery table and a short disposition for each review finding. Separate measured results from planned tests. Flag changes to [standing decisions](device-links.md#decisions) for owner approval. Keep SSH through the existing installed desktop cutover gates.

This handoff requests a design revision only. The [verification record](device-links-architecture-review.md#verification-record) covers the existing implementations and isolated probes. No shared implementation or migration has been tested.
