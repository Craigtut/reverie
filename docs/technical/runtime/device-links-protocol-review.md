# Independent review of device link wire version 1

Keep Gate B open. The published bytes agree with an independent calculation. Two findings block real trust. A peer can still influence the number after it knows the inputs to the comparison. A successful cancellation can leave a usable grant, including on restart. Keep identities and stores disposable.

Reviewed and signed by GPT-6.3 Astra (`gpt-6.3-astra`), independent review agent, 2026-12-13. This is a model review. It does not certify the cryptography or record owner acceptance. This report is historical. Its scripts and line numbers refer to the original v1 snapshot. See the [v2 review](device-links-pairing-v2-review.md), [save review](device-links-save-review.md) and [current evidence](device-links-evidence.md#review-corrections-and-disposable-wp5-work) before using the original reproduction instructions.

I read the [design](device-links.md), [plan](device-links-implementation.md), [application rules](connections.md) and [wire draft](device-links-wire.md) in that order. I wrote and ran the calculation before reading the Rust implementation, its tests or the evidence log. I then checked the state transitions, driver boundaries and test coverage. Source locations below are relative to `packages/device-link/src/` unless given in full. The reviewed tree contained uncommitted work on top of `b7b7f20`.

## Findings in severity order

### R1. Critical. The last sender can influence the matching number

The design uses comparison on the intended screens to catch an invitation that was copied and replaced (T6, design lines 292, 375–387). Pinning the host authenticates the key in the invitation. It does not establish that the invitation came from the intended host.

The joiner sends its entire enrollment in 05. When the host chooses the enrollment in 06, it already knows both challenges, the exporter and the joiner's enrollment. Nothing on the wire commits the host to its enrollment before that point. Different valid enrollment bytes yield different candidate numbers with no further participation from the joiner. A participant in two separate ceremonies can influence whether the intended screens agree. A correct, unbiased reduction to six digits does not prevent that choice. Preconfiguring the honest host's profile does not constrain a different implementation. See wire lines 40–49, 55–76, `wire/transcript.rs:111–144`, `pairing/ceremony.rs:104–146` and `packages/reverie-peer/src/link/profile.rs:83–97`.

Fix before use. Adopt an independently reviewed short authentication string protocol. Require both parties to be bound to their contributions before either can predict the result, including any selectable enrollment fields. Verify the commitments before display, bind the result to the existing authenticated context, and allow one comparison per attempt. Test both roles, changed openings and aborted or concurrent attempts, including copied and substituted invitations together. Reissue the vectors and review the revised ceremony. I make no numeric attack probability claim and did not run an attack.

### R2. High. A cancelled activation can become durable

The writer checks `guard.saving()` before calling the blocking store. Once that check returns, cancellation and the store's irreversible step have no shared ordering. The writer publishes a successful activation without consulting the guard again. Meanwhile cancellation can return success and permanently set the attempt status to `Cancelled`. Startup publishes every valid active row. See wire lines 78–89, design lines 270–289, `pairing/trust.rs:171–189,193–204,232–253,276–281`, `pairing/attempt.rs:150–162,204–217,284–293` and `pairing/ceremony.rs:83–94,227–262`.

Six regression assertions failed in a disposable copy of the crate. I paused the store inside the final activation call, before changing the stored list. I issued each interruption, checked the prior row was still incomplete, then let the store commit. The test simulated the ceremony's final status update and reopened the resulting list through the actual trust writer.

| Interruption during activation | Host from committed | Joiner from pending | Attempt status after success |
| --- | --- | --- | --- |
| Cancel returned success | Active now and on reopen | Active now and on reopen | Cancelled |
| Network change | Active now and on reopen | Active now and on reopen | Cancelled |
| Connection cancellation token fired | Active now and on reopen | Active now and on reopen | Done |

Each test approved the local review and started the save sequence in one role. The fixture exercises the actual guard and writer in isolation. It does not exercise the peer's approval message, a live remote session or a physical disk crash.

Fix before use. Order the decision to activate against cancellation, deadline, network change and loss of the original connection. Define the irreversible point in the store contract. Before it, an interruption must leave no active row, including on restart. Once activation wins, a late cancel must report the actual or uncertain durable result and offer removal. A check only after writing would leave a crash window. Repeat the paused-store tests on both sides of that point, including expiry, process loss and unknown writes.

### R3. High. The caller can lose the durable pairing outcome

At step d the joiner is already active. A lost receipt, missing final message or invalid 0c all return the same successful ID. The UI cannot distinguish an acknowledged pairing from one whose host may never activate. If 0c is lost after e, both sides may already be active. A different ambiguity occurs if the store writes an active row and returns `Unknown`. The writer stops further edits but the ceremony labels the attempt failed. Reopen can publish the active row. The public snapshot has aggregate counts and one optional saved ID. It lacks a per-grant completion outcome. `approve` only acknowledges the local vote. See design lines 135–140, 274–283, wire lines 86–89, `pairing/ceremony.rs:85–94,208–216,244–262`, `pairing/trust.rs:193–205,285–300,418–424`, `pairing/node/mod.rs:91–101,229–239` and `pairing/node/service.rs:305–313,386–398`.

Expose local durability and evidence of peer confirmation separately, keyed by attempt and grant. Preserve an actionable unconfirmed state for the joiner, including after restart. Surface uncertain writes for inspection before reporting success or failure. Never infer removal from silence or resume an incomplete ceremony. Add cases for invalid 0c and unknown outcomes before and after each write. The existing loss tests check local activity, and the unknown-write tests cover removal (`pairing/tests/interruptions.rs:3–74,93–135`).

### R4. Medium. Removal can race the final admission replies

On the accepting side, checking the grant before `exchange` or `values` leaves a wait for the dialer's message before sending the local reply. The control stream uses endpoint authority until the grant lease is selected. A removal during the wait can therefore leave an acceptance or receive value sent after revocation. Reconfiguration can leave the endpoint up for another peer. The later grant checks prevent this side from installing the retired link. They cannot withdraw the response sent to the other side. This is a source finding about stale protocol decisions. I did not observe a local application handoff after removal.

See wire lines 93–105,117, `pairing/link.rs:83–114,162–177`, `pairing/exchange.rs:101–111`, `driver/session.rs:41–54,158–179`, `driver/supervisor.rs:293–306` and `pairing/trust.rs:444–465`. Couple negotiations to the grant's revocation and fence each decision sent after a wait. Test pauses before each reply while an unrelated grant keeps the endpoint up. Also test a competing preferred dial that fails late. The current winner is selected after the values have moved (`pairing/link.rs:103–117`), while design lines 205–207 put selection before acceptance. The existing test checks convergence after all candidates finish (`pairing/tests/admission.rs:223–257`).

### R5. Medium. Early-stream evidence does not cover the required sequence

The ticket fixture uses the pairing ALPN. It sends an invalid freshness response and observes no credit for a second client stream over 50 ms. The stale and revoked grant cases use separate connections. The invalid opener tests begin after successful admission. These are useful checks, but none observes a stream queued before a link preface and then consumed after success. The test also lacks an identity-source call counter. See plan lines 250–251, `driver/early.rs:25–59`, `pairing/tests/admission.rs:27–85,175–221` and the existing limitation in [evidence](device-links-evidence.md) lines 226–238.

Document whether “early” means a complete opener queued too soon or any native stream that existed earlier. The receiver validates bytes when read and has no creation-time check (`pairing/streams.rs:194–215`). A stream limit of one in each direction does not show that server-initiated streams are absent while the client owns the control stream. Exercise both directions with queued, fragmented and stale openers, a valid opener on a fresh stream, and rejected stale or revoked grants. Count prompts, vault calls, writes and deliveries. If native credit prevents one case, record the refusal and model the queued case independently. Keep I2 open until that evidence exists.

### R6. Medium. The wire draft leaves implementation choices unstated

| Area | Observation | Recommended disposition |
| --- | --- | --- |
| Approval | Wire lines 69,76 say both independently. The code waits for D's 07 before A sends. Two peers that both wait would stall. | Specify independent local decisions and the required send order. See `pairing/ceremony.rs:156–175` and `pairing/exchange.rs:101–111`. |
| Generations | Wire lines 78,117 require freshness and irreversible retirement. The receiver cannot infer freshness from a host-supplied ID. Rust persists retired IDs and refuses growth past 65,536 total entries and retired IDs. | Require rejection of active, incomplete and retired IDs, describe capacity exhaustion and add reuse tests across restart. See `pairing/trust.rs:11,48–55,153–183,218–228,255–273`. |
| Removal | Wire line 117 places revocation before storage. Design lines 234–241 separate fencing, commit and cleanup. Rust removes the grant and revokes the gate before queueing the edit. | Preserve immediate fencing. Specify which cleanup must finish and how a failed cleanup differs from unknown durability. See `pairing/trust.rs:444–465` and `pairing/node/service.rs:259–271`. |
| Secret lifetime | Wire lines 19,53 require erasure. Clearing the attempt does not clear an outstanding display handle. A caller retains readable invitation text until it drops the handle. | Define the explicit display exception to I7 and its lifetime. Test retained displays after claim, cancellation and expiry. See `pairing/node/mod.rs:65–77`, `pairing/node/service.rs:180–193` and `pairing/attempt.rs:204–213,241–269`. |
| Stream policy | Wire line 115 says applications register their stream policy. Rust defines five fixed kinds, maps transport roles to permissions and hardcodes counts. | Specify the actual v1 profile or a registration contract with local policy checks. See `pairing/streams.rs:19–49,135–170`. |

## Independent vector results

Run `python3 -I -B spikes/device-link-probe/check_wire_v1.py` from the repository root. The [script](../../../spikes/device-link-probe/check_wire_v1.py) uses Python's standard library. It constructs its inputs and computes expected outputs before opening the document for comparison. It checks the exact field set in each section. On macOS arm64 with Python 3.14.6 it exited 0. All 13 explicitly supplied input fields agreed, along with the two ALPN strings.

| Wire lines | Compared rows | Result |
| --- | --- | --- |
| 134–140 | Pair C, connection, 03, 04 and binary invitation | 5 of 5 matched |
| 141–147 | T, 05, 06, number block 0, decimal number and both 07 messages | 7 of 7 matched |
| 148–152 | 08, 09, 0a, 0b, 0c | 5 of 5 matched |
| 154–164 | Link C, connection, 03, 04, L and both 11 messages | 7 of 7 matched |
| 165–166 | 12/a and 13/d | 2 of 2 encodings matched using the disclosed receive bytes and kind |

The invitation uses 1,799,999,880 + 120 seconds and port 54,682. The first big-endian comparison word is 3,623,106,091. It is below 4,294,000,000, which is an exact multiple of 1,000,000. Its remainder gives `106091`. This checks the first accepted block only.

The exporter outputs are fixed inputs. There is no TLS handshake fixture from which to reproduce them. The receive value `80…9f` and kind 1 appear only inside the encoded examples. I could check their encoding and reuse, but could not independently derive the random value or the choice of kind. No published result disagreed.

Add vectors for 01 and 02 in both purposes, both 10 messages, 12/d, 13/a, full length prefixes, invitation text, the comparison rejection boundary, a retry, leading zeros and exhaustion. Add explicit invalid bytes and expected rejection states for wire line 169. The Rust fixture test flips each output byte against an equality function (`wire/tests.rs:33–43`). That does not exercise each changed input through the transcript calculation and state machine. Include a fixed TLS exporter fixture to test the exact label, completed exporter and context.

## Code checks and limits

The Rust context includes both authenticated keys in dialer order, the exact ALPN, local ID and both challenges. It uses purpose-specific exporter labels and direction-specific responses. The proof covers the joiner's enrollment, T covers both enrollments, and every save authenticates G and T. The review checks the stored profile, binding, number, connection, digest and single-use token. See `wire/transcript.rs:34–57,88–181`, `pairing/exchange.rs:24–81`, `driver/session.rs:310–320` and `pairing/attempt.rs:52–68,176–191,295–333`.

The link digest includes both length-delimited prefaces. The application validator compares the bound machine, kind and exact version (`packages/reverie-peer/src/link/profile.rs:59–109`). The driver verifies the group, direction, ALPN and peer against registration (`driver/screen.rs:285–324`). The opener checks value, connection, kind and actual direction before release. Active I/O reserves each write poll and finish through the winner's slot (`driver/frame.rs:147–164,187–195`, `driver/gate.rs:87–91,117–128`, `driver/gate/slot.rs:28–41`). Route updates consult the current pairing and network generation separately from trust (`pairing/routes.rs:45–65,92–126`).

I ran the following offline checks with Rust 1.97.1. Seven selected unit tests and one loom model passed. The separate activation fixture failed all six assertions with exit 101. No socket, real identity, user device list or platform credential store was used.

```sh
cargo test --locked --offline --quiet -p device-link --lib -- \
  'wire::tests::' 'driver::gate::tests::' \
  'pairing::tests::attempts::i3_claim_' 'pairing::tests::attempts::i3_expiry_'
cargo test --locked --offline --quiet -p device-link --test reservation_model
```

To repeat R2, run the [activation fixture](../../../spikes/device-link-probe/review_activation.rs) in a temporary copy. The final command is expected to fail on the reviewed source. Only the temporary crate gains a test module.

```sh
(
set -eu
work=$(mktemp -d)
mkdir -p "$work/packages" "$work/docs/technical/runtime"
cp Cargo.lock "$work/"
cp -R packages/device-link "$work/packages/"
cp docs/technical/runtime/device-links-wire.md "$work/docs/technical/runtime/"
printf '%s\n' '[workspace]' 'members = ["packages/device-link"]' 'resolver = "2"' \
  '[workspace.package]' 'edition = "2024"' 'rust-version = "1.93"' 'license = "MIT"' > "$work/Cargo.toml"
pairing="$work/packages/device-link/src/pairing"
cp spikes/device-link-probe/review_activation.rs "$pairing/review.rs"
printf '\n#[cfg(test)]\nmod review;\n' >> "$pairing/mod.rs"
cargo test --offline --manifest-path "$work/Cargo.toml" --lib -- 'pairing::review::' --test-threads=1
)
```

Wire SHA-256 was `f6aef00e58a60397a8d51e18ff9f21eef240956d9bd7ef736ceeb62108090876`. The Rust source list digest was `90e38c5bd4faa43e65ab45689134978a3f12239772dc231ad8df7fc8943f11d7`, computed from the repository root with `find packages/device-link/src -type f -name '*.rs' | LC_ALL=C sort | xargs shasum -a 256 | shasum -a 256`.

I did not rerun transport, multicast, platform, fuzz or installed-app tests. This review does not close the separately documented upstream discovery cache limit in I9 ([evidence](device-links-evidence.md) lines 240–254). Gate B requires WP1 through WP3 evidence plus closure or written owner disposition of findings ([plan](device-links-implementation.md) lines 165,286). The review establishes vector consistency and identifies open findings. It grants no approval to load real credentials or persist real grants.
