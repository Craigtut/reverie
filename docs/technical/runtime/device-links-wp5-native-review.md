# WP5 native session review

2026-12-13. Independent review requested for GPT-6.3 Astra. I inspected the disposable desktop path and the follow-up changes against the [design](device-links.md), [implementation plan](device-links-implementation.md), [remote operations](connections.md) and [recorded evidence](device-links-evidence.md). I ran no builds or tests and reproduced no runtime results. All four initial findings have corrections in source. WP5 and Gates B and C remain open.

## Findings after reinspection

1. **Removal reported completion before desktop cleanup. Addressed in source.** The [desktop command](../../../apps/desktop/src-tauri/src/peers/links/mod.rs#L201) now combines the node result with a bounded wait for the specific pairing to leave the [session registry](../../../packages/reverie-core/src/peer/link/sessions.rs). The registry retains the entry until the worker disconnects the viewer and retires that grant's agent routes. A worker failure closes the service without acknowledging the outstanding entry. The [paused registry fixture](../../../apps/desktop/src-tauri/src/peers/links/tests/sessions.rs) covers committed offline removal and a failed write with a retained session. Both expect immediate fencing, incomplete cleanup during the pause and eventual removal after resumption. The normal connected case checks completion and an empty local workspace at return.

2. **A retained viewer could stay online after cancellation. Addressed in source.** [Serving](../../../packages/reverie-core/src/peer/link/owner.rs#L23) owns the viewer session and disconnects it on drop, including cancellation during dispatch. [Disconnect](../../../packages/reverie-peer/src/viewer/driver.rs#L139) matches the connection before changing viewer state, so late cleanup cannot clear its successor. The retained-session fixture drops both registry receivers, keeps the old session alive, waits for the workspace to clear and checks that the old command is rejected. It checks eventual clearing, without requiring every aborted child to finish by the time the service task returns.

3. **Release panic filtering depended on log directory availability. Addressed in source.** [Startup](../../../apps/desktop/src-tauri/src/main.rs#L183) installs [stderr protection](../../../apps/desktop/src-tauri/src/crash_log.rs#L40) before either file hook. Failure to resolve or create the release directory leaves that protection in place. The [diagnostic subprocess](../../../apps/desktop/src-tauri/src/peers/links/tests.rs#L227) now raises a marked worker panic before installing a file writer. It also exercises command polling across a yield, worker tracing and a provider panic with the file hook active. This covers the no-writer state by construction. It does not induce an actual installed release directory failure.

4. **Agent routes lost the reviewed name. Addressed in source.** [Machine enrollment](../../../packages/reverie-peer/src/link/profile.rs) binds the validated name alongside the machine identity while keeping uniqueness tied to the UUID. [Storage](../../../apps/desktop/src-tauri/src/peers/links/store.rs) reconstructs and checks the approved binding. The registry passes the approved name to the owner. The session fixture checks both names before and after reconnect. A [separate reopen fixture](../../../apps/desktop/src-tauri/src/peers/links/store/tests.rs#L38) checks two records and malformed names. The session fixture supplies no agent bridge, so the displayed source name in a live approval remains unverified.

## Receipt recovery and remaining limits

The revised [session fixture](../../../apps/desktop/src-tauri/src/peers/links/tests/sessions.rs) pauses the owner after SQLite commits a topic and before the reply. It disconnects the viewer, checks pending status, then releases the worker. The assertions require a replacement connection, the same viewer, a matching SQLite receipt, one topic and exactly one mutation followed by a lookup of the same operation at the controller. That closes the original test design gap for a lost reply. It does not count requests answered before the controller or exercise a partial command write.

Cleanup acknowledgement here covers the registry, viewer disconnect and agent-route retirement. The paused cases omit unknown durability, a live agent bridge and terminal lease release. [The outbox](../../../packages/reverie-peer/src/viewer/outbox.rs) preserves operation state on disconnect. A retained viewer can therefore keep receipt data after registry removal. The fixtures establish workspace clearing only. Confirm the lifetime of retained receipts when wiring the WebView.

No installed startup, WebView events, native terminal, real identity or cross-platform behavior was verified. File durability and protocol transcript review are outside this inspection. Execution evidence belongs in the evidence file.

## Desktop exit follow-up

2026-12-13. The coordinator requested a fresh GPT-6.3 Astra inspection of the [shared node shutdown](../../../packages/device-link/src/pairing/node/mod.rs), [exit hook](../../../apps/desktop/src-tauri/src/main.rs) and [IPC fixture](../../../apps/desktop/src-tauri/src/peers/links/tests/sessions/ipc.rs). The reviewer ran no tests.

The first hook treated the registry closing as proof that session workers had stopped. The registry also closes when the service is aborted or a cleanup worker fails. The test joined the service separately after the hook returned. That could hide an incorrect clean exit.

The [session service](../../../packages/reverie-core/src/peer/link/sessions.rs) now acknowledges completion only after draining the workers and checking join results. The [desktop](../../../apps/desktop/src-tauri/src/peers/links/mod.rs) requires that acknowledgement and successful node cleanup before it can clear the clean shutdown marker. The reviewer rechecked the change and marked the finding resolved by inspection. The new tests cover service cancellation and exit with a live workspace. They do not force a child worker panic or execute an installed application's exit event. See the [coordinator's runs](device-links-evidence.md#wp5-desktop-commands-and-shutdown).

## Installed startup and recovery

2026-12-13. An independent GPT-6.3 Astra reviewer inspected the [startup worker](../../../apps/desktop/src-tauri/src/peers/links/startup.rs), [installation](../../../apps/desktop/src-tauri/src/peers/links/installation.rs), [file store](../../../apps/desktop/src-tauri/src/peers/links/store.rs), desktop entry point and Settings integration. This was a source review. The reviewer ran no tests and accessed no credentials.

- Failed observer registration now affects Devices alone and can be retried. A pending restore reports checking and rejects Host or Join immediately.
- Quit fences a blocked restore, serializes with publication and requires successful cleanup even for an unpublished listener.
- Missing-key reset requires a current confirmation, an unchanged machine and unchanged files. Corrupt lists and contradictory removal journals only offer retry. The reviewer caught a crash window between deleting the list and deleting the intent. Reset now finishes the durable removal first and deletes the list last. An interruption after replay leaves a readable list and preserves retirement.
- The [mock IPC test](../../../apps/desktop/src-tauri/src/peers/links/tests/sessions/ipc.rs) now crosses the restore, retry and reset commands. The trial identifier selects separate credential items only in debug automation builds with explicit runtime opt-in.

The reviewer found no remaining blocker in the final native pass. The remaining UI observation was that a generic credential error could hide a network failure after retry. The panel now prefers the current classified diagnostic for direct startup failures without a reset token. A frontend regression test passed. See the [installed trial](device-links-evidence.md#wp5-installed-desktop-trial) for the coordinator’s runs.

## Installed milestone review

2026-12-13. A fresh GPT-6.3 Astra reviewer inspected source, earlier reviews and evidence. The reviewer ran no tests or installed apps. Cargo defaults were empty, the desktop picked one restore path and direct mode refused SSH setup.

The reviewer kept WP5 open because both top-level checks stopped at formatting. Gate C also lacked an advisory check, physical transitions, packet capture, fresh firewall prompts, Mac credential continuity and an actual version change. The review distinguished the earlier Windows replacement from a version upgrade and called out a Mac lock with the display still awake.

The coordinator added the [advisory workflow](../../../.github/workflows/rust-advisories.yml), a viewer release on the [Mac lock notification](../../../apps/desktop/src-tauri/src/window_visibility.rs) and a private notification test. The [installed follow-up](device-links-evidence.md#installed-follow-up) records the version change, owner decisions and subsequent results.

The reviewer rechecked the observer, workflow and version evidence by inspection. No blocking correction remained. The reviewer identified that waiving physical network switches left the interface-change capture open. The owner subsequently moved the capture and fresh firewall dialogs to the [pre-release checklist](device-links-implementation.md#before-release).
