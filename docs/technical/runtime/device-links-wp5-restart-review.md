# WP5 process recovery review

2026-12-13. The coordinator recorded two independent source inspections by GPT-6.3 Astra. The reviewer ran no tests. The coordinator's runs are in the [evidence](device-links-evidence.md#process-recovery-and-network-changes).

The first inspection found the same six writes in the [ceremony](../../../packages/device-link/src/pairing/ceremony.rs) and [file fixture](../../../apps/desktop/src-tauri/src/peers/links/tests/restart.rs). The first fixture exits both nodes at once. The [WP2 tests](../../../packages/device-link/src/pairing/tests/interruptions/recovery.rs) keep the other ceremony running and reopen trust with the same disposable identities in memory.

The follow-up checked the [two-process fixture](../../../apps/desktop/src-tauri/src/peers/links/tests/restart/survivor.rs). The reviewer found no mismatch in writer order, revisions, confirmation flags or exit codes. The selected writer exits with code 82. Its peer must return normally.

| Finding | Change |
| --- | --- |
| Waiting for child output could hang if a writer blocked beyond the runtime deadline. | The parent now polls each child with a 30-second wall clock deadline. A guard terminates and reaps unfinished fixture children on failure. The reviewer checked this change. |
| Reopening the files could still block the parent. | A separate verifier process now reopens each case under the same parent deadline. |
| The surviving side could report the wrong terminal phase while the file was correct. | The survivor now requires Failed before its local activation or Done after activation, plus the saved ID presence, confirmation and grant counts. |

The last two changes followed the second inspection. This review covers the test fixtures. It does not cover sudden power loss, an interrupted filesystem call, installed storage or the rest of WP5.
