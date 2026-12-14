# Device link wire, pairing version 2 and link version 1

Draft with separate reviews of [the number and vectors](device-links-pairing-v2-review.md) and [save outcomes](device-links-save-review.md). All vectors use public fixture values. Real keys and trust lists stay disabled until Gate B. This specification covers the direct device link and its pairing ceremony. The application defines its own enrollment, preface and admitted frame bodies.

## Transport and notation

Use one authenticated Iroh connection with Ed25519 endpoint IDs, TLS 1.3 and X25519MLKEM768 only. Both sides check the actual group, ALPN, both roles and the pinned remote key where known. D is the QUIC client and A the server. During pairing D joins and A hosts. Dial-only devices never accept. Do not use 0-RTT APIs or cache tickets. Treat all received data as potentially queued before authentication until it answers a fresh local challenge.

All integers are unsigned and big endian. Juxtaposition means concatenation. `u8`, `u16`, `u32` and `u64` occupy 1, 2, 4 and 8 bytes. `bN` is exactly N bytes. `s8` and `s16` use a u8 or u16 byte count followed by that many bytes. A quoted label is exact ASCII, case sensitive, without a terminator. Tags in tables are hexadecimal u8. Values in prose are decimal. Reject unknown tags, invalid values, trailing bytes, duplicate messages and wrong order. Parse only the next expected type. Verify limits before allocating or copying.

Use `app/channel/2/pair` for pairing and `app/channel/1/link` for links. Reject version 1 invitations before dialing. App is 1 to 48 lowercase ASCII letters, digits, dots or hyphens. Channel is `dev` or `prod`. Purpose is `pair` or `link`. Require exact equality to the local protocol for that channel and purpose. No fallback. A pairing connection cannot carry a link.

D opens the single bidirectional control stream. All stream frames, including application openers, are `u32(payload length) payload`. Length excludes the prefix but includes the tag. Zero, truncation, extra control streams and exceeding a cap are errors. Before admission allow only that stream, 4,096 bytes in each direction including prefixes, 10 seconds from handshake start through admission or proof. After a verified pairing proof, only the original attempt deadline can extend this interval for user review and saving. A partial frame must complete within 10 seconds and within the applicable absolute deadline. A receiver cannot treat a prefix as a command. Reset on abandonment. Never replay an operation.

Use SHA-256 for H and [HMAC-SHA256](https://www.rfc-editor.org/rfc/rfc2104) for M(key, bytes), with all 32 bytes and constant-time tag comparison. Generate fresh IDs, challenges, secrets, review tokens and admission values with the OS random generator. Fail closed on randomness failure. Zero secrets on every exit. Never log raw frames, addresses, credentials, review material or transport errors.

## Invitation

An invitation is at most 512 bytes decoded. For copy and paste use canonical unpadded [base64url](https://www.rfc-editor.org/rfc/rfc4648#section-5), at most 683 characters, without whitespace. QR may carry the same text. Only the local invite display and import path handle it. No event, status snapshot, persisted UI state or backup contains it.

The host display handle refers weakly to its original attempt. Only an open, unexpired attempt can render. Each explicit display call borrows the encoded text for one synchronous callback and clears its temporary buffer when the callback returns. Claim, cancellation, expiry, replacement and shutdown prevent later display calls. The local UI must remove any already rendered text and QR on leaving the open phase or closing the panel. It must clear the paste field when submitting. A copy made by the user cannot be recalled.

```text
"DL" 02 s8(pair ALPN) host_key:b32 attempt:b16 secret:b16
expires_unix_seconds:u64 count:u8 route[count]
route = 04 ipv4:b4 port:u16 | 06 ipv6:b16 port:u16
```

Require 1 to 8 distinct routes in order. Use network byte order and reject zero ports and scoped addresses. Normalize mapped IPv4 before export and require the four-byte form on import. Allow RFC 1918, 100.64.0.0/10 and IPv6 unique local addresses. Loopback is available only to isolated tests. Validate the host key, reject self and require the local pairing ALPN. The host sets expiry to current Unix seconds plus 120. Import requires 1 to 120 seconds left. Enforce the earlier of wall clock expiry and a monotonic deadline, even across waits and sleep. Network generation change cancels an attempt. A trusted host invitation can refresh its route hints only.

The joiner can stagger native handshakes to these addresses within the invitation deadline. Only one connection proceeds to freshness and proof. There is no second claim after a failed exchange.

## Freshness for both purposes

Each side obtains the context ID locally. For pairing it is the attempt ID. For a link it is the pairing ID from an exact active grant to the authenticated key. Never echo an ID in place of consulting local state. Reject a mismatch. Neither a pending nor a committed record can dial or accept a link.

| Order | Sender | Payload | Cap |
| --- | --- | --- | --- |
| 1 | D | `01 id:b16 d:b32` | 49 |
| 2 | A | `02 id:b16 a:b32` | 49 |
| 3 | D | `03 M(E, "fresh/d" C)` | 33 |
| 4 | A | `04 M(E, "fresh/a" C)` | 33 |

Generate d and a independently after the local TLS handshake. Kd and Ka are the authenticated public keys, each b32. C and E use the negotiated purpose. E is 32 bytes from the completed [TLS exporter](https://www.rfc-editor.org/rfc/rfc8446#section-7.5), never the early exporter.

```text
C = H("device-link/1" s8(ALPN) Kd Ka id d a)
E = export("EXPORTER-device-link/1/pair", C, 32)   for pair
E = export("EXPORTER-device-link/1/link", C, 32)   for link
connection = first 16 bytes of M(E, "connection" C)
```

A must verify 03 before sending 04. D must verify 04 before proceeding. Until then there is no proof processing, claim, validator callback, prompt, vault or store access, handler or application write. A malformed or stale answer closes only that connection. A valid answer authenticates the challenge response on this connection. It confers no grant.

## Pairing

Only a local action opens a host or join attempt. Only one exists at a time. Any number of bounded freshness exchanges may race while the host is open. Serialize proof processing against the exact open attempt. The first valid proof claims it. A wrong proof for the current fresh exchange ends it. Erase the invitation secret on proof creation or claim and on all exits. Another claimant cannot replace the winner.

An enrollment B is `role:u8 s8(name) s16(data)`. Roles are 0 for both directions, 1 for dial only, 2 for accept only and 3 for a viewer that may establish links in both directions. A joiner cannot be accept only. Neither a dial-only device nor a viewer can host. The role byte remains part of the approved transcript. Older decoders reject unknown roles. Upgrade both builds before pairing. Name is 1 to 64 bytes of valid UTF-8 with no Unicode control characters. Data is 0 to 256 opaque bytes. Parse exact bytes without normalization. Each side validates the other enrollment against the authenticated context, including allowed role. Reject self and application uniqueness collisions before display and again at the pending write. Store the validated binding and uniqueness key together with the approved entry.

```text
P = M(secret, "invitation/2" E C Bd)
U = H("enrollment/2" C connection 01 Bd Ba)
Qd = M(Nd, "commit/2/d" U)
Qa = M(Na, "commit/2/a" U)
T = H("pair/2" U Nd Na)
number_block(i) = M(E, "compare" T i:u32)
```

Method 01 means invitation. Read the first u32 of each block starting at i = 0. Skip values at or above 4,294,000,000. Take the first remaining value modulo 1,000,000 and display all six decimal digits including leading zeros. Abort after 16 rejected blocks. No guessing probability is assumed.

| Order | Sender | Payload | Cap |
| --- | --- | --- | --- |
| Proof | D | `05 Bd P` | 357 |
| Host enrollment | A | `06 Ba M(E, "host/2" U)` | 357 |
| Joiner commitment | D | `20 Qd:b32` | 33 |
| Host commitment | A | `21 Qa:b32` | 33 |
| Joiner opening | D | `22 Nd:b32` | 33 |
| Host opening | A | `23 Na:b32` | 33 |
| Approval | D then A | `07 M(E, "approve/d" T)` or `07 M(E, "approve/a" T)` by sender | 33 |
| a | A | `08 G T M(E, "pending" G T)` | 81 |
| b | D | `09 G T M(E, "stored" G T)` | 81 |
| c | A | `0a G T M(E, "commit" G T)` | 81 |
| d | D | `0b G T M(E, "receipt" G T)` | 81 |
| e | A | `0c G T M(E, "saved" G T)` | 81 |

The host validates Bd after proof and before 06. The joiner verifies 06 and validates Ba. After validating enrollment each side independently generates its own fresh 32-byte nonce (D generates Nd, A generates Na) from the OS generator. Keep it private until both commitments are fixed. D sends 20 and receives 21 before sending 22. A receives 20 before sending 21. A recomputes Qd from 22 and checks it in constant time against 20 before sending 23. D recomputes Qa from 23 and checks it in constant time against 21. Only after verifying the peer opening can a side use T and enter review. Fail the claimed attempt on any error. Never retry, replace a commitment or display another comparison in that attempt. Clear nonce material on exit.

This adapts [Bluetooth Core 6.2, Vol 2, Part H, sections 7.2.1 and 7.7.1](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/Core-62/out/en/br-edr-controller/security-specification.html) on numeric comparison and nonce-keyed commitments. Here both sides commit, with full HMAC-SHA256 outputs and distinct labels over U. U fixes both exact enrollments and the authenticated context before either nonce is revealed. The exporter and challenges alone are already known at enrollment time. A peer can still withhold an opening. See the [independent review and its limits](device-links-pairing-v2-review.md).

Each local single-use random review token identifies the exact attempt, network generation, connection, T, remote key, name, role, enrollment, validated binding and number shown. Changing any invalidates approval. No decision is implied by importing, waiting or losing a waiter. Both users compare on the intended devices and explicitly approve. On decline, close. Local decisions are independent. D sends 07 after local approval. A sends 07 only after local approval and verification of D’s 07. Both verify the other 07 before saving.

The host creates a fresh random b16 pairing ID G after both approvals. Each participant rejects an ID that is active, incomplete or retired locally. Reserve room for every current grant to retire. Refuse a new pairing at 16 current entries or 65,536 current and retired IDs combined. Never evict a retired ID to make room. All subsequent messages bind G and T. One writer performs revision-checked transactions, verifying the same live attempt, generation, deadline and previous state. Save the local and peer keys, attempt ID, G, T, validated binding, uniqueness key, role, state, evidence of peer confirmation and deadline while incomplete. No route write can update this record. Recheck after every wait and before every transition.

| Last completed local save | Host | Joiner | On interruption |
| --- | --- | --- | --- |
| None | Empty | Empty | Forget both attempts |
| a, before 08 | Pending | Empty | Retire host entry |
| b, before 09 | Pending | Pending | Retire both |
| c, before 0a | Committed | Pending | Retire both |
| d, before 0b | Committed | Active | Retire host entry. Joiner can remove its unreachable device |
| e, before 0c | Active | Active | Both remain paired even if 0c is lost |

Verify each preceding message before saving. The final notification lets the joiner keep the original connection open for the receipt. It grants nothing. On cancellation, expiry, failure, disconnect, network change or restart, fence incomplete records immediately and retire them. Never resume a ceremony. A late approval, duplicate or receipt cannot revive it. Only a new link connection can carry application data.

The storage adapter may stage a replacement that recovery never reads. Recheck the exact attempt, connection, cancellation and expiry under the attempt lock immediately before authorizing the first irreversible action. That action requires a single-use permit. Release the lock before I/O. Interruption before permission prevents activation. Cancellation after permission waits for the writer's result. An uncertain outcome carries the candidate G, preserves any previously confirmed local save and stops competing writes until recovery. Never publish a new active grant on an uncertain result.

Keep local activation distinct from evidence of peer confirmation. A persists confirmation at e after verifying 0b. D activates at d without confirmation and persists confirmation only after verifying 0c on the original connection. Losing 0b, receiving a missing or invalid 0c or failing to record confirmation cannot undo d. The saved device remains visible with a remove action. A may wait up to three seconds within the attempt deadline after sending 0c to allow D to finish. Peer closure supplies no evidence. No additional wire message is required.

## Link admission

After freshness, exchange opaque application prefaces F of 0 to 256 bytes. Each side validates the received bytes against its own exact grant and checks the grant again after the callback. Never repair a grant from a preface. Compare the dialer keys as unsigned byte strings when opposite dials compete. Prefer the smaller dialer key, keep a sole successful dial in either direction, and never let a late close from a loser retire the winner. A refused or lost acceptance never implies removal.

```text
L = H("link" C connection H(s16(Fd) s16(Fa)))
```

| Order | Sender | Payload | Cap |
| --- | --- | --- | --- |
| Preface | D then A | `10 s16(F)` | 259 |
| Acceptance | D then A | `11 M(E, "accept/d" L)` or `11 M(E, "accept/a" L)` by sender | 33 |
| Admission | D then A | `12 receive_value:b32` | 33 |

A validates D's preface and rechecks its grant before replying. It sends its own preface on success or explicit application version mismatch. Other failures get no preface reply. On mismatch the rejecting side finishes its write half and allows the peer to finish reading within the original handshake deadline. It ignores any remaining reply and never sends acceptance. A close alone carries no version information.

D validates before sending acceptance. A verifies D's acceptance before sending its own. Each side verifies the peer's acceptance and rechecks its own grant before generating and releasing a fresh receive value. A sends its value only after receiving D's. Install the winner and deliver the link after both values are exchanged and local authority is checked again. An acceptance describes the sender's decision, without proving continued availability or final delivery.

The first frame of every additional bidirectional stream is exactly 51 bytes.

```text
13 recipient_receive_value:b32 connection:b16 kind:u8 direction:u8
```

Direction is 0 for D opening to A and 1 for A opening to D. No duplicate control stream. Check value in constant time, connection, actual opener, registered kind, role and count before handing a stream to a consumer. Hold transport-queued streams only within native credit until admission and then require the exact opener. Reset early, stale, unregistered, excessive or disallowed streams without invoking any handler. Never retry a mutation to recover a reset.

An early opener is judged by the bytes available to the receiver. Native stream creation time alone is not an admission signal. Buffering a stream or reading a partial frame authorizes nothing. Validate the complete opener against the current admission before passing any stream to a handler. A prefix of a frame must never invoke an application callback.

The v1 link profile fixes the opening roles, direction and counts locally. The codes are 1 control, 2 projection, 3 terminal, 4 history and 5 agents. Allow one control and one projection per viewer direction, eight terminals and four history requests per link, and one agents stream between desktop peers opened by the smaller key. Viewers open control, terminal and history. Owners open projection. Roles 1 and 3 cannot own or exchange agents, even when a viewer accepts the connection. All streams together, including negotiation, fit within 32 concurrent stream tasks. Maximum payload is 8 MiB with 16 MiB per peer and 64 MiB total. Applications may impose smaller caps.

### Optional address reports

After the link wins admission, each side that accepts links sends its listening addresses on the original negotiation stream and sends replacements as its endpoint changes. The report uses the ordinary frame prefix. The payload is

```text
14 recipient_receive_value:b32 connection:b16 count:u8 route[count]
```

Use the invitation route encoding, order and address policy with 0 to 16 distinct addresses. At most 354 payload bytes. Zero withdraws previous reports. Check the tag, fresh value in constant time, connection ID, count and exact payload before use. The receiver accepts updates only for the current link, grant and local network generation. Reports replace earlier peer claims without changing trust. A malformed frame ends report processing. A silent peer is valid. Never wait for a report before delivering an admitted link. Older link implementations leave this stream idle after admission. Pairing, acceptance and application openers keep their existing bytes.

### Removal

Removal is local. Fence the exact generation under its reservation gate immediately. Serialize the durable removal, then finish session cleanup. Report cleanup failure separately from durability. Report committed, definitely failed or unknown. Either failure keeps access suspended until process exit and warns that restart can restore it. Unknown also blocks later writes until inspection and durable recovery. No wire message can reverse this decision.

## Test vectors

Hex bytes, without frame prefixes. The synthetic fixture fixes the TLS exporter output E to isolate application calculations. For the invitation set the clock to 1,799,999,880 Unix seconds. Its sole route is 192.168.1.2 on UDP 54682. A reports that address and fd00::2 on the same port. All role and direction fields refer to D as the dialer. The prefaces are literal ASCII. Recompute tags with the indicated label and the bytes below.

```text
Kd = d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a
Ka = 3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c
attempt = 000102030405060708090a0b0c0d0e0f
secret = 202122232425262728292a2b2c2d2e2f
G = 101112131415161718191a1b1c1d1e1f
d = 000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f
a = 202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f
Bd = 010643616d65726100020001
Ba = 02085265636569766572000102

example/dev/2/pair
E = 404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f
C = 4d8f744297b64bea6bb74a5b87126b26784dd04328d1b48c6ffaf5605e8fc9ac
connection = 0dca7e9e412b05f6fa7d19b303b964af
03 = 03eac7731cfe2a600e1a5cc3e08fd8326a7e4096c3b968cb7e5dda1ec8e8f9fdeb
04 = 04fcfda214b861b79ba525e3fad1227379bc22257cdc8ab2bb12d28642a5edc647
invitation = 444c02126578616d706c652f6465762f322f706169723d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c000102030405060708090a0b0c0d0e0f202122232425262728292a2b2c2d2e2f000000006b49d2000104c0a80102d59a
U = 41ce7483522217de5c21197988a4daed3161e812290a44d936b752a08446ca68
05 = 05010643616d657261000200015be425c54f8f12722e0699e936ca400738851e9d214c94f531a38732ceb12071
06 = 0602085265636569766572000102d0a40db6530fd5bf2c3421f9bdd0cf15826d0e8fbddd909acd4a8575c7c0000d
Nd = a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf
Na = c0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedf
20 = 20dfcf77a78a69de0257a54737101d649bcbb8537c26c3e0dc27c21e821b6f696f
21 = 21bc6603f44a0c6627b9dc717630c83d4b69c2d7bf1a828ce9c3a0220e0200c6d1
22 = 22a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf
23 = 23c0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedf
T = 637f59024175d3da40a1b5208157bc3412aca978ef3d273a39801a7db2c4d876
number_block(0) = 6b256d3c38c4f8ab90547053076d79bf1ccdf3053c89e903961974514a313049
number = 614908
07/d = 072e6e5298923731bf2bfe275e14eec2d78c424a35e327657defe5e8c628891990
07/a = 07f97d6aa12241683e79d1e225d778c70abd8bdee21064797396fa49eb8309ca19
08 = 08101112131415161718191a1b1c1d1e1f637f59024175d3da40a1b5208157bc3412aca978ef3d273a39801a7db2c4d8763d7a198f8759d2f2b39c1554e087736b4dad0da5d838fef01b8af4623a72c04a
09 = 09101112131415161718191a1b1c1d1e1f637f59024175d3da40a1b5208157bc3412aca978ef3d273a39801a7db2c4d8765565071d0736124dcd15f0e416ff66bb958f31a12399a918a5e61f22f7de9ae9
0a = 0a101112131415161718191a1b1c1d1e1f637f59024175d3da40a1b5208157bc3412aca978ef3d273a39801a7db2c4d876b698e20e9372f4fa4e3a8c097ab9478ba8e67461f8c157f9a64199ae38becb9a
0b = 0b101112131415161718191a1b1c1d1e1f637f59024175d3da40a1b5208157bc3412aca978ef3d273a39801a7db2c4d876f0c5227a742daee2606ed5439432ebd70ae9961c56721caf090492cfc4ffffdd
0c = 0c101112131415161718191a1b1c1d1e1f637f59024175d3da40a1b5208157bc3412aca978ef3d273a39801a7db2c4d8764e96ea3140dee9324ca356d988b71d455edfc861c13fe1f3bbae28daee6d260d

example/dev/1/link
E = 606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f
C = 4f0185b510bda434c42a56c01ba3e109ef5249e5733fca402dc0ab21157a609a
connection = a13d2ca844160d58351240f188e57ac4
03 = 03e0c8a073eb3d8a61b7762b5e608947b46efd0dce0ec1ad22e984ca3266f6a850
04 = 0470fb8d2c75ec864e0ae8c7fda42f8a02163f18e976c68d46347b786376507e4d
Fd = cam
Fa = rx
L = 8c0394de79399b8f71e8768e8d0cf2ca3b15c23af81465a68fbc5251824e1034
11/d = 119574306f7554c0b3e9fe25532214882882994bfc8a743fe21242fd68d33f875a
11/a = 1195efb2364ce504e137ef681747a6388f35ed81db2146407b45bbe1a16160b70a
12/d = 12606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f
12/a = 12808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f
13/d = 13808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa13d2ca844160d58351240f188e57ac40100
14/a = 14606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7fa13d2ca844160d58351240f188e57ac40204c0a80102d59a06fd000000000000000000000000000002d59a
```

Negative cases include replacing one byte in either key, ID, challenge, enrollment or preface, swapping D and A, crossing purposes, reusing the wrong receive value, changing the direction byte, appending a byte to any fixed message and using a length one past a cap. A changed input must fail the original authentication or exact decoding. A fresh valid message at the wrong step must not advance state.
