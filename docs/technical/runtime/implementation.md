# Implementation sequence and handoffs

[Decision record](README.md) · [Repository checks](../implementation-queue.md#checks-to-keep-green)

## Current status

The desktop connects directly using [device links](device-links.md). See [installed Mac and Windows results](device-links-evidence.md#wp5-installed-desktop-trial) and [remaining release checks](device-links-implementation.md#before-release). The SSH trials below describe earlier development builds.

Remote desktop parity is incomplete. Use the [desktop workflow review](#desktop-workflow-review) for the remaining work. A successful protocol trial covers only the actions actually exercised.

The development builds cover local session continuity, Windows hosting and two-way device access. On both systems, the same terminal child and MCP helper answered requests after the desktop update. The installed Mac and Windows desktops also ran paired sessions in the main workspace. Remaining checks cover Mac pairing after a Developer ID update, interactive agent accounts and physical lock and wake. The existing Mac release workflow owns signing and notarization. Both platforms use Tauri-signed updates. Windows requires no Authenticode certificate. See the [pre-release review](#pre-release-security-review) for the remaining checks by risk.

An offline [release feed](../../../scripts/release-feed.mjs) rehearsal staged an ad hoc Mac trial archive with a test version overlay and a normal Windows x64 installer. A disposable key signed both. An independent check verified both platform aliases, URLs, signatures and trusted comments, then rejected a modified byte in each payload. The trial used no production keys or hosted release assets. The Windows installer's SHA-256 matched after transfer from the native build machine.

The later batches describe the original plan. This table tracks the implementation.

| Area | Implemented | Still open |
| --- | --- | --- |
| Launch and supervision | [Host](../../../apps/desktop/src-tauri/src/terminal/host/mod.rs) runs the same executable in a private mode. One lock protects the workspace owner and one protects each session. The [launch helper](../../../apps/desktop/src-tauri/src/terminal/host/launch.rs) holds the real command until the host saves the process identity. | A group with no identifiable leader stays protected until it exits. A descendant that starts a separate OS session can escape process group cleanup. |
| Shared runtime | [Session supervision](../../../packages/reverie-core/src/session_supervision.rs) owns recovery decisions and workspace transitions. [Idle policy](../../../packages/reverie-core/src/idle_policy.rs) requires positive, matching activity and resume evidence. | The desktop still wires host IPC and activity watches and owns the lifecycle lock shared by local and remote commands. |
| Windows development build | [Native qualification](platforms.md#native-windows-development-build) covers a single x64 installer, ConPTY, Job Object cleanup, private named pipes, and reconnect through the real desktop executable. Device capabilities hide unsupported voice and power controls. | The [signed update rehearsal](windows-release.md) verified relaunch and install on Quit without Authenticode. It preserved the same ConPTY process and MCP helper, verified the replacement hook and blocked incompatible downgrade and uninstall. After stop, rollback restored all six original files. WebView2, close and reopen passed. Tray Quit passed with two working sessions. Verify real CLI workflows with the normal installation. Verify the combined feed on a release candidate. |
| Device access | [Persistent pairing](connections.md#device-pairing-in-the-development-build) checks both installations and exact versions. The sidebar mixes active work in Now and groups Projects by computer. A direct device link carries create, resume, stop, one-time decisions, [live terminals](connections.md#live-terminal-control) and [agent messages](connections.md#cross-device-mcp-messaging) both ways. | Installed development builds passed [two-way terminal control](#installed-desktop-pairing). Repeat with a Mac release build, the normal Windows installer, credential recovery and real CLI accounts. |
| Reconnection | [Startup](../../../apps/desktop/src-tauri/src/workspace_startup.rs) protects recorded rows during normalization. The [audit](../../../apps/desktop/src-tauri/src/terminal/runtime/audit.rs) isolates damaged records and retries delayed hosts. A separate launch record protects session identity. Healthy hosts stay usable. [The viewer](../../../apps/desktop/web/hooks/useTerminalRecovery.ts) binds by terminal ID and waits for a full frame. | The tray shows recovery details and offers retry. Missing or conflicting identity evidence can require restoring the original record. |
| Agent integration | [Ingress](../../../apps/desktop/src-tauri/src/terminal/ingress.rs) keeps hook and bridge addresses alive. While detached, a host holds up to 64 lifecycle messages and eight permission requests with their original timeouts. | The queue is in memory. A host exit can lose pending messages and a lost acknowledgement can cause redelivery. Bridge mutations in flight are never retried automatically. Verify real CLIs and pending decisions across releases. |
| Lifecycle | [Quit](../../../apps/desktop/src-tauri/src/lifecycle.rs) handles native termination, the menu bar and busy confirmation. The [updater](../../../apps/desktop/src-tauri/src/updates.rs) checks signed contents and compatibility before preserving sessions. | Exercise a notarized release and the physical fallback dialog with an unresponsive WebView. |
| Storage | [Schema upgrades](../../../packages/reverie-persistence/src/upgrade.rs) back up older databases and verify existing data before committing. The host registry lives alongside the v33 database. SQLite commits new topics, new sessions and session edits with their operation receipts. [Rollback checks](../../../packages/reverie-persistence/src/atomic_moves.rs) cover list reorders, session moves and project relocation. | Database transactions do not include external filesystem moves. |

### Evidence from the macOS development build

An isolated workspace ran a shell and a local stand-in for Claude through the normal adapter. Closing the window left the session running. After a forced desktop exit the process continued producing output. On reopen the terminal ID, child PID, native mapping and first scrollback rows matched. A hook sent while detached appeared in the recovered activity state. The original process accepted fresh input. Duplicate launch was refused. Explicit Quit cleared the run record and stopped the group, including a child that ignored SIGTERM.

### Evidence from packaged macOS builds

An isolated pair of debug bundles used ad hoc Apple signatures and a disposable Tauri signing key. The trial enabled a loopback update feed for its own test identifier. It used an existing build of the pinned Ghostty library after a clean Zig build failed on an undefined `INFINITY`. No production data, publishing credentials or real CLI account participated.

- After a WebView reload the download remained staged. Tauri replaced the bundle and relaunched. The same stand-in CLI process accepted input, retained its earliest scrollback and sent activity through its original hook endpoint. A second session launched on the new build.
- Changing the advertised host protocol blocked a live install. The original process kept working. Native Quit stopped the group, cleared its record and installed the staged package without reopening.
- With one host suspended, the other session opened first. Resuming the delayed host restored it automatically. Cancelling a busy native Quit kept both alive. Confirming it stopped both groups.
- A synthetic v29 workspace with committed data in the WAL retained session history and native references through migration and a second open. The second open created no additional backup.

The repeatable [Mac upgrade rehearsal](updates-migration.md#rehearse-a-live-upgrade) also rejected altered bytes and the wrong signed version. With the valid archive, the Tauri updater replaced the temporary bundle while its viewer was disconnected. The original child accepted input, invoked the replacement hook and returned its PID in a terminal title. The installed MCP helper successfully listed peers through two successive connection services without restarting. This trial runs below the WebView and uses a disposable updater key. Release CI checks the signed app and extracted archive before finishing the draft.

### Evidence after the lifecycle review

- A stalled WebView delivery could prevent the native Quit timer from starting. [Quit requests](../../../apps/desktop/src-tauri/src/lifecycle/quit_requests.rs) now start that timer before restoring the window. A simulated stall reached the fallback after 1.5 seconds. An expired web response could neither override cancellation nor start a second shutdown. This used a substitute for the native dialog.

- Blocked publication of the child identity on a real PTY launch. The test command never executed. With normal storage the same PID accepted input after reconnect.
- Forced a workspace write failure during exit. The receipt stayed on disk and a duplicate launch was refused. Lifting the failure let the next audit finish. Killing the host of a separate test process that ignored hangup triggered verified group cleanup.
- Simulated an update by preserving an expected terminal ID across a forced desktop restart while withholding its record. The app kept the journal and refused replacement. Restoring the record reattached the original process and cleared the journal.
- Opened a private SQLite online copy of an installed v29 workspace. All pre-existing columns matched immediately after migration. The graph and native references survived normalization and a second boot. Restoring the retained backup and migrating again produced the same data. This exercised storage and workspace startup only. No CLI conversation was resumed.
- Repeated the storage trial from v29 through v32 on a private online copy. The repository loaded the session graph twice. SQLite integrity and foreign key checks passed, including after restoring and upgrading the retained backup.
- With fresh homes, network access blocked and no provider input, installed Mac Codex and Cortex reached sign-in with the adapter permission flags. Claude reached the welcome screen and exited offline. Separately, [native history trials](platforms.md#macos-cli-history-and-resume) verified all three CLIs could reopen a conversation by ID against a loopback fixture.

## How to work

Deliver substantial, usable features. Keep moving through related changes until a user can do something new. During development add focused unit tests where a mistake would be costly or easy to repeat, such as launching a duplicate agent or losing a session mapping. Reuse existing checks. Build new test infrastructure only when it solves a concrete problem.

At a feature boundary, walk through the real experience once with the integrated changes. The integrator owns broad checks and platform runs. Run them earlier only when a specific risk could change the implementation. Treat the scenarios throughout these documents as a reference for selecting checks. They do not each need a test, a report or a separate work item.

## First milestone

A user can launch a local agent, leave it working across a Reverie restart, and pick up in the same interactive terminal with its scrollback intact. Explicit Quit stops the agent. Build this path through the actual desktop before expanding into remote execution.

Batches 1 and 2 are work areas for this one milestone. Start with the session identity, launch, attach and stop interfaces needed by the first real session. Connect the pieces as they become available. Defer remote protocol fixtures, platform matrices and performance sweeps until the relevant work lands or a concrete risk warrants them.

## Batch 1. Extract behavior while keeping the current runtime live

One integrator owns shared contracts and workspace wiring. Each implementation agent owns a working part of the feature and the focused checks that matter for it. Keep the current application operational during extraction.

| Area | Owns | Hand back |
| --- | --- | --- |
| 1A. Runtime writer | New runtime modules, domain launch and mutation methods | Typed handlers, serialized writes, reservation and commit events. |
| 1B. Storage | Persistence crate and migration fixtures | Backup guard, atomic version stamps, install identity, intent and receipt repository, interrupted upgrade tests. Coordinate repository traits with 1A. |
| 1C. Terminal engine | New engine, Ghostty and wire modules, native test fixtures | One VT worker with replaceable sinks, attach Full, read rows, resize and mode tests. Keep compatibility imports for the debug example. |
| 1D. Activity | Correlator, watch bindings, hook fact conversion and bridge registration interfaces | Run-scoped ingestion without AppHandle, replay and gap tests. Preserve CLI identity contracts. |
| 1E. Viewing client | Client reducer, machine-qualified navigation and projection fixtures | Snapshot plus delta reducer, stale selection and binding tests, existing desktop renderer still usable. |
| 1F. Platform adapters | OS-specific process identity, local IPC and containment | Launch and clean up the local agent independently of the window. Keep Windows support possible at the same boundary. |

Integrator alone edits root manifests, shared exports, `main.rs`, `commands.rs`, existing `terminal/runtime.rs`, workspace composition and top-level scripts during this batch. Define extraction seams first, then import each area's modules. Do not have multiple people move the same worker or split a large type across files without moving state ownership. Limit compatibility wrappers to the cutover.

Move directly into the independent host as each interface is ready. Keep new host work in an isolated dev workspace until recovery and cleanup work together.

## Batch 2. Independent hosts and crash recovery

| Area | Depends on | Work |
| --- | --- | --- |
| 2A. Session host | 1C, 1F | Bootstrap, exclusive lock, authenticated IPC, child containment, bind/seed, host fact cursor, exit receipt. |
| 2B. Supervisor | 1A, 1B, 1F | Reservations, durable batches, union discovery, boot ordering, owner fencing, conflict and recovery reporting. |
| 2C. Agent ingress | 1D, 2A contract | Move HTTP waiters and stable bridge endpoints to the host. Reconstruct runtime watchers, bridge registrations and pending decisions. |
| 2D. Desktop bindings | 1E, 2B contract | Replace implicit restart with attach, remove frontend pre-kills, handle status while recovering, detach and resubscribe. |

Wire startup recovery and explicit quit into the dev desktop for hosted sessions. Select one engine per data root. Never let the legacy and new engines launch the same session or sweep each other's records. A failed attach cannot fall through to legacy spawn.

**Milestone check.** Once the desktop flow works end to end, interrupt Reverie during an active task and reopen it. Confirm the same agent process made progress, scrollback remains available and input works. Quit explicitly and verify cleanup. Extend this walkthrough for adapter-specific behavior when changing hooks or approvals.

## Batch 3. Desktop lifecycle and update cutover

1. Native shell owner adds tray, hide/restore, native confirmation, singleton activation and a shared Rust quit/update controller. Check windowless behavior with the WebView actually gone.
2. Packaging owner stages the signed host and helpers, verifies old helper paths, update compatibility metadata, installation locks, old payload retention and safe cleanup. Rehearse failed install and failed relaunch.
3. Storage owner rehearses [the migration](updates-migration.md) with copied fixtures and a second boot. Verify backup and restore using disposable roots. Record any unrecoverable legacy session cases before broad rollout.
4. Integrator makes the recovered host path the default and removes the old unconditional exit kill and boot normalization. Move update preparation ahead of installer entry. Remove legacy UI shutdown ownership. Keep the legacy record reader isolated.

**Milestone check.** Use a packaged build to update during live work, then reopen the same session and start a new one. Verify migration on a disposable copy of an existing workspace. Confirm that explicit quit with a staged update still stops local work. This delivers local continuity independently of networking.

## Batch 4. Windows and multi-machine work

Windows has a working [native development build](platforms.md#native-windows-development-build). See [installed desktop pairing](#installed-desktop-pairing) for the current workflow.

### Desktop workflow review

The wire v6 trials started agents in existing topics with eligible defaults. They missed empty projects, sessions without a terminal and workspaces configured for Bypass. The remote sidebar had no topic creation action. Launch policy filtering could hide every agent and terminal. Selecting a stopped session required another click even with an available resume.

| Workflow | Current behavior | Remaining work |
| --- | --- | --- |
| Choose a computer | Projects groups work by device. Now and search mix devices. A remote route keeps its owner through creation, receipt and attachment. | Dashboard and dispatch still start from local data. Add an explicit device destination there. Remote project and topic rows only expand. They lack the local overview and management actions. |
| Create work | Wire v7 adds New topic on an existing project, then opens New session. General needs no project. The composer shows the owner’s agents and launch settings. | Add a project folder on its own computer today. The remote topic flow still has a separate submit step and inherits the workspace policy. Local topic creation can choose defaults and launch directly. |
| Open and control | Selection attaches to an existing run or starts or resumes once. Bypass works on paired computers. A missing conversation ID cannot silently start a different conversation. | Check live handoff and actual CLI history on both installed builds with inherited Bypass and an Ask override. Remote settings changes require an idle session. File drops and clipboard images remain local. |
| Organize and recover | Session rename, follow-up, set aside, stop and archive target the owner. The owner keeps durable receipts. | Restore an archived session on the owner. A viewer restart loses the pending operation ID. A surviving viewer can query the outcome after a network interruption. The last workspace projection is held in memory. |
| Supervision and release | See the [status table](#current-status) for host recovery, updates and bridge delivery. | Complete 4F with real accounts, lock and wake, a network interruption and update under load. Finish the [security review](#pre-release-security-review) before release. Mobile and headless distribution remain deferred. |

The focused checks cover v32 receipt migration, launch arguments, paired protocol behavior and navigation. A browser trial with a simulated owner exercised the project plus, topic submit, agent choice and reopening a saved session. It recorded one command per action, all for the intended owner. This trial stops at the command boundary.

For the next installed trial, start with an empty project on one machine and General on the other. Create a topic and session from the opposite desktop. Confirm the native process and folder on the owner, then stop and reopen the same conversation from Projects. Verify the previous history and a new terminal ID. Repeat with the roles reversed. Open a live Bypass run and verify a takeover keeps its PID. Closing a neighboring tab must leave dormant work asleep.

### Earlier transport trials

The first prototype connected a read-only Devices panel to an opt-in owner. A test viewer reached a disposable owner over system SSH with the actual bundled relay binary staged in its expected location. A fresh code matched before approval. The viewer loaded 50 visible sessions across three pages and excluded an archived session. Killing just the SSH subprocess cleared the view. A new SSH connection restored it without another approval, and explicit disconnect closed the owner's grant. This trial used a fixture repository and the native client. It did not exercise an interactive desktop or the reverse connection.

The next prototype added scoped creation, receipt lookup and optional exact-run stop. In a disposable workspace, a test viewer selected a project topic and Codex CLI through the SSH relay. A temporary Windows harness connected the real grant handler and SQLite store to the native session host. A stand-in executable verified the working directory and received a flag-shaped prompt as text. The trial interrupted SSH after the child started and before the reply. On reconnect the viewer recovered the original receipt under a new connection ID, saw one running session and stopped that run. The owner confirmed exit, one session row and a closed grant. This covered neither the interactive desktop binding nor a real CLI account.

The [saved device implementation](connections.md#product-direction-for-saved-devices) replaces the temporary invitation and project permission picker described in the earlier trials. Pairing is manual by SSH destination. No discovery, SSH credential setup or permission tiers. A cross-platform trial used the native device managers, system SSH and the relay with fixture repositories and a test session handler. Both sides compared a fresh code and issued a create request on the same connection. Restarting the managers with serialized rosters and mismatched versions exposed no workspace. Matching versions reconnected without confirmation. Removing the viewer on the owner blocked the old pairing. A separate Windows test exercised DPAPI. The trial did not use installed interactive windows or live CLI accounts.

Wire v3 adds a bounded binary terminal stream. A paired local test passed terminal data and history larger than one encrypted fragment in both directions and rejected stale input. A separate macOS trial connected the runtime lease to a real shell and Ghostty. Paste, Enter, output, resize, history and local takeover succeeded. A browser trial with a simulated peer exercised canvas input and reconnect. These checks exercised separate boundaries.

Wire v4 adds a live agent directory and ordered messaging on the paired connection. The paired runtime test (former `packages/reverie-core/src/peer/worker/tests.rs`) uses local IPC, the encrypted device protocol and two connection services. It covers matching session IDs in separate workspaces, approval on the destination, two-way messages across a reconnect and rejection after registration replacement. It uses in-memory repositories and calls the services directly. A [delivery test](../../../packages/reverie-core/src/connection_service/paired/tests.rs) drops a receipt and verifies that replay writes once, unread notifications leave the message available, and a reply racing a close gets no delivery confirmation.

Wire v5 adds [native resume and one-time tool decisions](connections.md#current-remote-operations). Owner tests cover changed resume offers and competing decisions. The frontend checks cover request identity and remote actions. The following SSH trial exercised messaging and terminal transport separately from those new actions.

Two test installations used disposable owners, a test relay location and real MCP stdio helpers over local IPC. Both sides confirmed the same fresh code. The fixture sessions deliberately shared a session ID. Discovery defaulted to local, and the destination still had to approve the cross-device connection. Two messages crossed before the SSH process stopped. Both sides went offline, restored the conversation over a fresh channel and exchanged two more messages. Each side ended with four ordered rows. Removing the viewer on the owner blocked reconnection and further discovery.

A simulated terminal on each machine exchanged input and 72,000 bytes of history. The owner rejected duplicate input and invalidated the lease. The first harness expected that lease to survive. The corrected trial acquired a new attachment and confirmed old leases failed after reconnect and removal. This exercised the transport without a real PTY or two desktop windows. The [installed Windows trial](platforms.md#installed-desktop-and-updates) exercised ConPTY separately.

### Installed desktop pairing

The macOS and Windows development apps ran under isolated identities with disposable projects and the normal credential stores. The Mac build used an ad hoc signature. Windows used an unsigned per-user installer. The trial used the installed relay over system SSH, real PTYs and a stand-in for Claude Code. The stand-in accepts the adapter's launch arguments and sends permission hooks. It cannot verify a provider account or the real CLI's conversation history.

- Both desktops confirmed a matching code. Choosing an agent in a remote Windows topic opened a ConPTY session in the main workspace. The sidebar stayed visible. Ctrl+Tab moved between running sessions and input followed the selection. The owner received both approval and denial. Resume supplied the saved native ID to a new process. Confirmed Stop ended the selected run.
- The reverse trial started a remote session. Interrupting the trial SSH connection preserved the child and both devices reconnected. Selecting the session locally reclaimed control. The viewer regained input after the owner switched away and the viewer retried.
- An in-place Windows development build replacement retained the pairing. The first permission request after resume exposed an ordering bug. Hook timestamps ending in `+00:00` now compare correctly against the new launch time. The repeat trial delivered the first denial and a subsequent approval and cleared the pending state.
- Removing the pairing on the owner closed the remote view. The child remained alive until explicitly stopped. Both test rosters were then cleared.
- On wire v5 the installed MCP helpers ran under disposable agent stand-ins. One agent requested a connection and the other approved it. A message and reply crossed the link. Interrupting the trial SSH process and reconnecting left a single unread copy. New delivery succeeded and removal blocked discovery and further sends.
- That trial exposed two failures. Windows debug terminal output could crash the host. The [Windows build wrapper](platforms.md#native-windows-development-build) now selects the working Ghostty build mode. Exited agents could remain in discovery. [Run registration](../../../apps/desktop/src-tauri/src/terminal/ingress/registration.rs) now retires hook and MCP access on exit or failed installation while preserving it across network loss.
- On wire v6, both desktops launched remote sessions. The viewer renamed a General session inline and closed it through the normal tab confirmation. The other session on that host kept running. The helper saw the peer count go from one to two and back to one. Follow-up and Done for now saved on the owner. Both remaining runs stopped and both rosters were cleared.
- The rebuilt ad hoc Mac trial blocked on Keychain access. The v6 interaction trial used a disposable in-memory Mac key in a separate test build. This did not verify persistent key access across upgrades. Use an isolated credential store for future development rehearsals. Never ask a user to approve a test build's login Keychain prompts.

Repeat with real CLI accounts, including history and hook installation, after a Mac release update and an in-app Windows upgrade. Include physical lock and wake on each end.

### Integration milestones

| Area | Inputs | Exit evidence |
| --- | --- | --- |
| 4A. Windows desktop | Platform probes, host and lifecycle | Real installed Windows build, native PTYs, hooks, tray, no speech affordances, per-CLI results, installed update under load. |
| 4B. Device transport | Typed operations, projection tests | The [direct transport](device-links.md#cutover-plan) replaced the development SSH path. Both devices confirm a pairing. |
| 4C. Remote operations | Writer, lease contracts, command receipts | Create on target, authorize, query uncertain outcome, resume and stop exact run. Race two clients. Honor Bypass and per-session overrides. Reject stale revisions. |
| 4D. Multi-machine UI | Client reducer, capability fixtures | Machine selection, scoped creation and navigation, aggregate attention, offline and control states, foreground reclaim and correct terminal handoff. |
| 4E. [Cross-device MCP](connections.md#cross-device-mcp-messaging) | Device link and connection service | A Mac agent discovers a Windows agent and exchanges messages both ways using the existing bridge. Verify reconnect, duplicate delivery and removal. |
| 4F. Integration | All five areas | Two real machines exercise each direction, including upgrade, loss of network and local quit while viewing remote work. |
| 4G. [Pre-release security review](#pre-release-security-review) | Installed desktop builds | Record findings and remaining risks before enabling remote access in production. |

Keep remote operations behind explicit enablement. Do not make Tailscale or any network setup a prerequisite for local use. Confirm that a remote-capable build still launches with no network and no configured account. Mobile, USB and downloadable headless builds require separate product decisions after this milestone.

### Viewer suspension

A browser trial with a simulated peer caught an input race while the viewer waited for an outstanding poll. The viewer now clears its terminal and approval controls synchronously on hide, page exit or native suspension. A queued keystroke stayed local and a late launch result did not reopen the terminal. A new attachment required an explicit return. A changed native viewer epoch also invalidated the old view when the event was missed. Physical lock and wake remain unverified.

Detaching while a poll was pending used to leave a readable screen on the old terminal controller until the request finished. [Viewer cleanup](../../../apps/desktop/web/components/session/RemoteTerminal.tsx) now drops cached rows, pending input and the canvas on detach. A disposable Chromium profile with a simulated peer verified that terminal and approval text disappeared while the poll was still waiting. No test text appeared in captured storage writes, console output, diagnostic calls or a plain-text scan of the closed profile. A read marker key remained detectable on disk after removal. This check does not establish secure deletion.

### Isolated device recovery

A [disposable Mac identity](../agent-automation.md#disposable-mac-pairing-trials) exercised the desktop storage code across four separate test processes. The first saved a fixture roster. The second reopened it with the original key and moved the key aside. The third verified that a missing key blocked access and restoring it invalidated the pending reset. After another key loss the fourth confirmed a reset, checked that startup stayed idle and requested a new identity. A separate marker in the trial directory was unchanged. This covered the file store and confirmation logic. No signed upgrade or login Keychain access was involved.

## Pre-release security review

The first pass covered the source and the trials above. Release qualification still needs the checks in the last column. Keep keys, hostnames, terminal contents and raw SSH logs out of trial reports.

| Area | Evidence and limits | Before release |
| --- | --- | --- |
| Device trust | The [vault](../../../apps/desktop/src-tauri/src/peers/vault.rs) keeps the private key in Keychain or user-scoped [DPAPI](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata). The roster is a private file with names, public pins and routing details. Removing a peer blocked redial. An already accepted operation can finish. Earlier SSH pairings are ignored. | Repeat lost key recovery, re-pairing and revocation during an operation on installed builds. Verify key access after signing changes. |
| Sensitive data | The direct desktop filters transport diagnostics and maps failures to fixed categories. Owner history, titles, command summaries, file paths and saved conversations can contain private data. | Check native crash reports and diagnostics with recognizable test strings. The [viewer trial](#viewer-suspension) covered browser storage and pending requests. |
| Lock and wake | A native suspension invalidates outstanding viewer offers and cancels unsent actions. A paired transport test verified that input from the old attachment failed and a new attachment worked in both directions. The [Mac observer](../../../apps/desktop/src-tauri/src/window_visibility.rs) listens for sleep, [screen sleep](https://developer.apple.com/documentation/appkit/nsworkspace/screensdidsleepnotification) and session deactivation. A separate notification releases a viewer on screen lock. The [Windows observer](../../../apps/desktop/src-tauri/src/windows_visibility.rs) listens for [lock and disconnect](https://learn.microsoft.com/en-us/windows/win32/termserv/wm-wtssession-change) and suspend. Short deadlines reject stale actions. Screen visibility alone cannot establish OS lock state. | Lock and suspend each OS with an active terminal. Confirm stale screens clear and old input cannot run. Evaluate reauthentication before control resumes. |
| Peer input | Bounded frames and history, run identity, attachment sequences and owner takeover limit stale requests. The transport trial rejected duplicate input. The installed desktop trial verified owner takeover and removal during live control. A tool decision must match the current pending question. | Check malformed traffic and simultaneous local takeover against installed builds. |
| [MCP authorization](connections.md#cross-device-mcp-messaging) | Destination consent, registration replacement, ordered replay and revocation have focused coverage. The route is direct. An MCP message grants no terminal or tool authority. | The installed helper trial passed messaging, reconnect and removal. Repeat with a replaced agent across an installed upgrade. |
| Key exchange | The direct driver requires X25519MLKEM768 on both sides. | Repeat negotiation checks on dependency upgrades. Track identity and release signing separately. |

### SSH key exchange finding, 2026-12-12

Historical. It applies to the former SSH transport. The Iroh link requires the hybrid key exchange on both ends. See [endpoint configuration](device-links.md#endpoint-configuration).

A mixed-version OpenSSH trial negotiated classical key exchange even though the client preferred a hybrid. Requiring a hybrid failed before login. Verify the negotiated result for each supported combination.

Two isolated tests with matching OpenSSH versions over private stdio negotiated `mlkem768x25519-sha256`. A standalone harness compiled Reverie's SSH preference functions (former `packages/reverie-peer/src/ssh.rs`) and applied them to a policy listing classical Curve25519 first. Both handshakes verified the pinned temporary Ed25519 host key and exchanged `NEWKEYS`. The server denied login by design. This tested SSH negotiation only. Installed app pairing and reconnect remain unverified on a hybrid route.

The SSH prototype preferred hybrid key exchange and allowed classical fallback within the effective SSH policy. The prototype classified login and host verification errors before discarding SSH stderr. Its Noise layer used X25519. Hybrid SSH addresses passive recording of the network link and does not upgrade the authentication keys or protect a compromised endpoint.

See [OpenSSH's migration guidance](https://www.openssh.org/pq.html) and the [NSA announcement for National Security Systems](https://www.nsa.gov/Press-Room/News-Highlights/Article/Article/4662430/nsa-advises-immediate-transition-to-post-quantum-cryptography-to-protect-nation/).

## Optional scenarios by risk

Pick cases when the changed code, an observed failure or a release risk calls for them. A short manual check can be enough. Automate a case when it protects an important invariant or saves repeated work.

| ID | Fault or scenario | Required observation |
| --- | --- | --- |
| L1 | Hide, destroy and reopen window, then repeat with main process killed | Same child start identity and RunKey, monotonic progress, fresh Full, no second launch. |
| L2 | Crash after reservation, after spawn, before Started commit and after child exit | Exactly one known outcome or a visible unresolved state. No blind replay. |
| L3 | Partial quit during concurrent launch, archive subtree, child ignores graceful stop | Durable scope excludes new starts. All verified descendants accounted for before cleanup. |
| L4 | PID reuse, damaged registry, duplicate host, stale record, dev/release collision | No unrelated kill, no duplicate launch, healthy sessions still accessible. |
| L5 | Detach during approval, activity and agent-to-agent message | Same pending identity and remaining deadline, no implicit grant, no duplicate delivery claim. |
| T1 | Continuous redraw, hidden and slow subscriptions, stale history after resize | Stable row coverage and generation, no stuck input, bounded queues and worker progress. |
| T2 | 1, 8, 32 live fixtures with one focused | Compare CPU, private memory, handles, threads, queue depth, paint and echo latency to baseline. Investigate regressions before selecting a host cost limit. |
| U1 | Signed Mac or Windows update, incompatible release, launcher path replacement, installer exits early | Preserved runs or clear deferral, helper still usable, correct upgrade intent. |
| M1 | WAL, legacy schema, missing native history, duplicate IDs and interrupted migration | IDs, edges, metadata and mappings preserved. Recovery tested twice. |
| W1 | Native Windows build, cold install, tray reopen, update and explicit quit | No toolchain PATH reliance, no hidden voice initialization, verified native tree cleanup. |
| R1 | Remote create reply lost, reconnect, switch machines during async lookup | One target session and one local launch on the intended owner. |
| R2 | Simultaneous controllers, local reclaim, revoked access and stale input | At most one authority for input/resize. No stale writes or automatic privilege elevation. |
| R3 | Offline startup, viewer quits, remote host restarts | Local work remains available. Remote processes stay under their own owner. |

## Checks and operating rules

Use narrow tests during each extraction. Current commands include `cargo test -p reverie-core`, `cargo test -p reverie-persistence`, `npm run test:unit`, `npm run test:web:harness` and `node scripts/run-with-zig.mjs cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml`. Keep the [existing full gate](../implementation-queue.md#checks-to-keep-green) at integration boundaries. Run `npm run test:unit` separately since the current `npm run check` script does not include it. Include the host build in the existing integration checks when it lands.

Use [agent automation](../agent-automation.md) only in the gated dev channel. A real packaging test needs isolated, signed test builds and a controlled update feed. Never expose automation through the peer protocol. For local focused terminal measurement preserve the [current budgets](../terminal/performance-and-acceptance.md), including 60 fps foreground painting and echo comfortably below 50 ms. Report network latency separately. Capture medians, p95, peaks, test workload and machine class. Never include prompts, raw frames, credentials or real workspace data in shared traces.

## Decisions to revisit with evidence

| Question | Working choice | What changes it |
| --- | --- | --- |
| Cost of one process per terminal | Keep one host per run. | If resource use becomes a concern, use T2. Consider grouping only after isolating private memory and wakeup costs and quantifying larger failure scope. |
| Owner never returns after crash | Preserve uncertain work, record exits, surface unresolved ownership on next launch. | Decide on bounded restart or independently proven idle retirement after long-detach tests. No silent timer for active work. |
| Runtime file layout | Test bundle replacement first. | Pin immutable companion files at launch if updater, trust or file locks require it. |
| Compatibility span | Preflight every live build and defer unproven combinations. | Set a supported window after multi-generation tests. |
| Remote authorization | Paired device key in the trust list, with removal as revocation. See [device links](device-links.md#threat-model). | Security review against that threat model before enabling remote access in production. |
| Headless and mobile | Mobile uses Tauri v2, Android first. Headless stays a compile boundary proof. | Android WebView terminal performance or input problems found during the mobile build. |
