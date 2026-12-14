# WP2 documentation audit

The coordinator selected GPT-6.3 Astra (`gpt-6.3-astra`) in the agent launcher on 2026-12-13. The reviewing session could not independently verify its model designation.

## Verdict

WP2 completion remains unproven. The [plan](device-links-implementation.md#wp2-pairing-module) requires every I1 through I7 and I10 matrix case to pass, including fault injection at every interruption row. The [WP2 entry](device-links-evidence.md#wp2-pairing-and-admission-2026-12-13) fully documents the I10 cases. The other seven rows have open evidence gaps. The full implementation review was interrupted and remains incomplete.

## Scope and limits

This documentation audit compares only the WP2 entry with the plan and the [interruption table](device-links.md#interrupted-pairing). I inspected no source or wire fixtures, ran no tests and reproduced no results. This audit cannot replace the [independent package review](device-links-implementation.md#reporting). The [Gate B protocol review](device-links-protocol-review.md) is separate.

The [recorded checks](device-links-evidence.md#L217-L222) include 48 passing tests on each host and a passing repository check. The root suite ran 47 device-link tests. The wildcard bind ran separately. The entry reports disposable identities and in-memory stores. A suite total cannot establish which matrix cases ran.

## Coverage

Complete means the entry reports every case in that matrix row. Partial means at least one result is missing or narrower than required. Missing evidence alone does not establish a failed test.

| Plan | Coverage | Recorded results | Open evidence gaps |
| --- | --- | --- | --- |
| [I1](device-links-implementation.md#L250) | Partial | [Stale IDs on either side, inactive and removed grants, preface rejection, lost acceptance and opposing dials](device-links-evidence.md#L226) | Unknown keys on the link ALPN in both directions. No delivery on the accepting side when only the other validator rejects. |
| [I2](device-links-implementation.md#L251) | Partial | [Resumed control bytes caused no claim, review, validator call or write](device-links-evidence.md#L227). A [permitted stream succeeded](device-links-evidence.md#L232). | The listener withheld second-stream credit. The [separate runs](device-links-evidence.md#L238) leave the queued stream read after acceptance, stale and revoked repetitions, and explicit zero handler, prompt and vault counts unconfirmed. |
| [I3](device-links-implementation.md#L252) | Partial | [Racing claim, wrong proof, reuse, expiry, cancellation and late approval](device-links-evidence.md#L228) | No open attempt, expiry during sleep, cancellation during review, restart mid-attempt and late approval after replacement. The summary omits these specific conditions. |
| [I4](device-links-implementation.md#L253) | Partial | [Five failed writes, five dropped messages, snapshot reloads, changed review fields, token reuse, self-pairing and duplicate application keys](device-links-evidence.md#L228) | See interruption coverage below. The entry does not identify name, role and enrollment changes separately or identify the duplicate key as a UUID. |
| [I5](device-links-implementation.md#L254) | Partial | [Unknown ID, false address and refresh after removal in memory](device-links-evidence.md#L229) | The entry does not tie the false address to a known ID or distinguish trusted and untrusted route refresh results. |
| [I6](device-links-implementation.md#L255) | Partial | [Three write outcomes, local fencing, competing writes blocked on unknown outcome and durable snapshot reload](device-links-evidence.md#L230) | No concurrent reservation result after revoke, or removal during flow control, after a partial frame or before finish. [Application handoffs and physical renames were excluded](device-links-evidence.md#L238). Neither ordering is documented for commands, tool decisions or agent delivery. Restart evidence covers snapshots only. |
| [I7](device-links-implementation.md#L256) | Partial | [Provider panic output lacked seed and invitation markers. Cancellation cleared the secret](device-links-evidence.md#L231). | No distinct secret marker or failure-path search across logs, events, persisted UI and diagnostics. The [limitations](device-links-evidence.md#L238) explicitly exclude persisted UI and diagnostic archives. |
| [I10](device-links-implementation.md#L259) | Complete | [Absent, stale, wrong-direction and unknown openers, viewer-only agent stream and ninth terminal on either side were rejected](device-links-evidence.md#L232). | None for the listed cases. The entry uses the viewer-only role for the phone case. |

## Interruption coverage

The [recorded faults](device-links-evidence.md#L228) cover each write before commit and each corresponding message after commit. Before any save and across rows a through c, the entry reports retirement of incomplete snapshots in aggregate. It also reports rejection of [pending and committed grants](device-links-evidence.md#L226). Row d records only the joiner active after receipt loss. Row e records both active after [final notification loss](device-links-evidence.md#L234).

The record leaves two [I4 requirements](device-links-implementation.md#L253) open. It does not document stopping either participant before and after each save. It also does not give both stored state and executable access for each interruption point. The [snapshot limitation](device-links-evidence.md#L238) applies throughout.
