# Pairing v2 independent review

The coordinator selected GPT-6.3 Astra for this independent review on 2026-12-13.

I recommend closing [R1](device-links-protocol-review.md#r1-critical-the-last-sender-can-influence-the-matching-number) for the [v2 ceremony](device-links-wire.md#pairing). Both enrollments and both commitments are fixed before the first opening. Review requires a verified opening, and both approvals use the resulting digest. I found no mismatch between the revised specification and the implementation in this scope. Gate B remains open.

## Reproduced offline

I wrote the [Python checker](../../../spikes/device-link-probe/check_wire_v2.py) from the wire document and ran it before inspecting Rust or the previous review. It builds the fixture from public inputs and compares each named row within its own section. It uses the documented synthetic exporter outputs. It does not derive them from TLS.

```sh
python3 -I spikes/device-link-probe/check_wire_v2.py
cargo test --locked --offline -p device-link --lib wire::tests::i1_i2_i4_i10_transcripts_match_the_standalone_vectors -- --exact
```

All 46 fixture rows matched, counting the supplied inputs as well as the calculated results. The first comparison block gives `614908`. The Rust vector test passed for both roles, including both approvals, all five save message encodings and the unchanged link v1 example.

## Checked by inspection

Paths below are relative to [the crate source](../../../packages/device-link/src/).

- In `driver/policy.rs` and `wire/invite.rs`, the pairing ALPN uses version 2, the invitation marker is 02 and import checks the exact local pairing ALPN. Links remain at version 1. The shared context and exporter labels retain their specified version 1 strings. The actual ALPN enters the context.
- In `pairing/ceremony.rs`, both roles validate enrollment before comparison. In `wire/transcript.rs`, U includes the authenticated context, connection, method and exact role-ordered enrollments. Each role commits to U with a fresh private nonce and a distinct label. D binds 21 before sending 22. A verifies 22 before sending 23. Each side checks the full peer commitment in constant time before producing T. The consuming transitions leave no second opening or comparison in the exchange.
- The reduction accepts exactly 4,294 complete groups of one million values, with at most 16 blocks. The fixture takes the first block. The public review carries an integer. Six-digit formatting, including leading zeros, still needs verification in the eventual UI.
- In `pairing/attempt.rs`, the current attempt owns a single review. A decision compares the full value, including the private token, connection and T, then consumes it. Network changes invalidate the attempt through `pairing/node/service.rs`. This ties review to the network lifetime by cancellation. In `pairing/exchange.rs`, A waits for D's exact approval before replying. Both paths require local confirmation and check peer approval before entering saving.
- The tests in `wire/tests.rs` cover changed openings in either direction and compare copied and substituted invitation contexts together using synthetic inputs. The tests in `pairing/tests/number.rs`, `attempts.rs` and `mod.rs` cover interruptions at each comparison message, competing claims, changed reviews and reuse. I inspected those cases without running the network fixtures.

## Limits

The copied and substituted examples exercise transcript separation. They do not run two live ceremonies or demonstrate a probability bound. The published number uses neither rejection nor leading-zero padding. A peer may still stop before completing an exchange, and short numbers can coincide. This is a protocol conformance review, with no formal cryptographic proof or numerical security claim. I used no real identities, trust stores, installed apps or network trials. Durable save outcomes and other review findings are outside this revision.
