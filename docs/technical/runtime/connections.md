# Devices, permissions and remote operations

[Decision record](README.md) · [Application boundary](composition.md) · [Terminal contract](terminal-activity.md)

## Product direction for saved devices

Add a device once. Both installations remember the relationship across sleep, restarts and updates. Reverie manages connectivity while both runtimes are reachable. Start pairing in Settings. Incoming requests appear in the main window. Each computer owns its projects, sessions and processes. No account, shared database or cloud service is involved.

- **Now** combines local work and running remote sessions in one activity list with machine and project context.
- **Projects** groups the tree by device. Use the plus beside a project to create a topic there. Use the plus beside General, a topic or the open tabs to start another session. Choose an agent on that computer. Selecting an existing session attaches to its terminal or asks its owner to reopen it.
- **Settings → Devices** shows saved computers. There is no routine connect, disconnect or permissions step. Removal immediately invalidates the local relationship, including while offline. It leaves agents and pre-existing SSH access alone. The other computer can retain an offline or blocked listing. Remove stale entries on both sides before pairing again.

## Device pairing in the development build

1. Install the same app version and channel at the default location on both computers. Use an existing SSH alias, host or `user@host`. Configure custom ports and keys in system SSH. Only the initiating computer needs to log in to the other one. Tailscale is optional. Any existing network route that supports SSH works.
2. Verify the SSH host key and arrange unattended key-based login outside Reverie. An interactive password login alone cannot support background reconnects. Reverie never enables SSH, requests a password, installs keys or weakens host verification. Treat an unrestricted shell login as full access to that OS account. Removing a Reverie pairing does not revoke a shell credential.
3. Keep Reverie running on the other computer. On one computer, open **Settings → Devices → Add a device**, enter the SSH destination and choose **Send request**. The other computer shows a request in its main window. The five-minute deadline starts when you send the request. It only limits setup. Neither machine advertises or browses services. No Bonjour, mDNS, subnet scan, Tailscale API or public Reverie port is involved.
4. Compare the six digits on the two screens and confirm on both. Cancel if either name or code is unexpected. Anyone controlling a paired computer can see workspace names and statuses, read and control eligible live terminals, and run agents that can change files on the other. This applies to future projects too. Pair only computers you trust at that level.

### Recover saved devices

If the device list fails to load, restore access to the OS credential store and choose **Try again**. When the roster and machine ID are intact but the OS reports the private key is missing, Settings also offers **Reset pairings**. Restore the key if possible. For permanent loss, confirm removal of all local pairings, remove the stale entry on each other computer and pair again. The reset checks the roster, machine ID and missing key a second time before clearing the local list. It leaves workspaces, running agents and SSH configuration alone. An unreadable vault or corrupt file only offers retry.

### Trust and capabilities

Pairing is a single two-way trust decision. There are no view-only, project-scope or custom permission modes. Keep three checks independent in code.

| Check | What it answers |
| --- | --- |
| Device identity | Is this the saved peer on a current, authenticated connection with a matching application and protocol version? |
| Device capability | What can this installation do? A device can render a terminal or initiate remote work without a local PTY. Windows can run local agents without providing speech input. |
| Owner and run state | Is this action valid now? Check the project and topic, adapter availability, launch policy and exact current run before committing. |

Capabilities describe actual hardware and software support. A remote claim cannot authorize an operation. Pairing never exposes a general Tauri dispatcher. The protocol has no operation for changing workspace trust or defaults, editing device security settings, installing updates or quitting the other app. Treat interactive control as sensitive. A person typing in a terminal can read its history and respond to prompts displayed by the CLI.

### Transport and persistence

- The [desktop](../../../apps/desktop/src-tauri/src/peers.rs) restores a private device roster after local host recovery, without needing an open window. `machine.id` and `devices.v2` live in the installation's private runtime directory outside the workspace database. The roster contains peer IDs, names, pinned public keys, pairing IDs and the initiating side's SSH route. The [device vault](../../../apps/desktop/src-tauri/src/peers/vault.rs) uses the default macOS Keychain or Windows user-scoped DPAPI for the local private key. A missing key with an existing roster fails closed. Only one setup operation can access the vault at a time. Device reads and Quit can proceed while the OS waits for a credential decision. If Quit wins, setup cannot start a network afterward. Temporary invitations from the earlier prototype cannot enroll a device.
- The [SSH adapter](../../../packages/reverie-peer/src/ssh.rs) uses system [OpenSSH](https://man.openbsd.org/ssh_config.5) with strict host checks and noninteractive public-key login. It requests no shell terminal or agent, X11 or port forwarding. Its fixed command runs the installed [relay](../../../apps/reverie-bridge/src/peer.rs). The Mac path is under `/Applications/Reverie.app/Contents/MacOS/`. Windows uses the SSH user's local app data folder under `Reverie`. The dev channel uses `Reverie Dev` on either platform. On first setup, Reverie tries the fixed Mac relay command. If the remote command exits before establishing a channel, it tries the fixed Windows relay on the same SSH destination. Host verification, sign-in or network failures stop setup. Once paired, the initiating computer saves the working route and uses it directly on reconnect.
- On each dial the adapter checks the effective host configuration with [ssh -G](https://man.openbsd.org/ssh.1#G). It puts enabled ML-KEM/X25519 first, then enabled SNTRUP/X25519 variants, preserving the remaining order. The per-process [KexAlgorithms](https://man.openbsd.org/ssh_config.5#KexAlgorithms) option only reorders that list. Older devices can negotiate a classical exchange in the same handshake if both policies allow it. If the probe fails, OpenSSH uses its normal settings. No SSH config files change and no weaker retry follows a failed handshake.
- The first 16 bytes select a stable channel-specific [local endpoint](../../../packages/reverie-core/src/peer_endpoint.rs). The locator grants no authority. An unpaired installation waits on this private endpoint without opening the vault. A local relay connection or an outgoing request starts identity setup. The receiver accepts one pending request at a time and limits repeated prompts. The relay copies bytes between SSH and a private Unix socket or local Windows pipe. It cannot start a workspace or access terminal host IPC through this protocol.
- [Wire v7](../../../packages/reverie-peer/src/wire.rs) uses the [snow implementation](https://docs.rs/snow/) of Noise XX with X25519, ChaChaPoly and SHA-256 inside SSH. Both sides prove possession of their installation keys. The comparison code and fresh connection ID come from the [handshake hash](https://noiseprotocol.org/noise.html#channel-binding). The code is a user check for initial pairing, never a credential. The owner checks the pinned key, machine and pairing IDs on resume. The initial exchange requires both confirmations and a saved roster on each side before any workspace is sent. Interrupted storage can leave a one-sided listing that needs removal.
- Each [device worker](../../../packages/reverie-core/src/peer/worker.rs) serves its own workspace and consumes the other over one [two-way SSH channel](https://www.rfc-editor.org/rfc/rfc4254.html#section-5.2). The side with the saved SSH route redials using backoff and jitter. The receiving side waits. Multiple devices can be paired, with one link per relationship. Never forward one peer's workspace to another.
- [Exchange](../../../packages/reverie-core/src/peer/serve.rs) alternates bounded updates in each direction. A packet can carry a projection, an operation or lookup and the other side’s receipt. Encrypted fragments carry at most 60 KiB of JSON each, capped at 8 MiB per complete message and 50,000 projected rows. A new connection starts with a fresh [allowlisted projection](../../../packages/reverie-core/src/peer/projection.rs). The owner checks for changes about every three seconds and after operations. The projection omits working-directory fields, native conversation IDs, raw tool arguments and hook configuration. Treat titles and permission summaries as sensitive. They can include commands and file paths.
- Versions must match exactly. Refuse incompatible peers before serving any workspace. Keep the saved relationship and retry automatically so staggered upgrades recover. A changed peer key or revoked pairing blocks automatic access. The SSH adapter classifies recognizable host verification and login failures, then discards the raw diagnostics. Other failures can appear as offline. Do not silently accept a replacement host.

### Current remote operations

A trusted computer can control an existing Bypass session and launch with Bypass. The same typed [launch settings](../../../packages/reverie-peer/src/policy.rs) apply locally and over the wire. The owner publishes the inherited topic settings and each session override. The composer shows both permission and sandbox choices. Unset settings inherit from the topic and workspace. New workspaces start in Auto. Existing workspaces with an unset permission mode still use Ask. The tab strip shows the configured mode. A paired viewer can change an idle session’s settings for its next launch. Changing the settings of a running agent currently requires stopping it first on the remote path. Pairing itself never changes a workspace default.

**New topic** sends a project ID and title. The owner validates the project and assigns the topic ID and sort order. SQLite commits the topic with its operation receipt. The viewer waits for that ID under the selected project and opens the session composer there. Cancelling the second step leaves the topic available. No remote path is accepted.

[Launch eligibility](../../../packages/reverie-core/src/peer/launch.rs) covers active project topics with an existing folder and the owner's General topic. The owner provisions its own scratch folder for General. Offers name a supported, enabled CLI and indicate whether the CLI accepts an initial prompt. A compatible Cortex installation starts interactively. Reverie never types into a possible trust question. Cortex releases before 0.8 that lack the permission flags are unavailable. Claude and Codex can start interactively or with an initial prompt. For a prompt of up to 8,192 UTF-8 bytes, Reverie adds a fixed introductory line to keep leading flags and subcommands inside the positional argument. The owner derives cwd, flags, session and terminal IDs. It rechecks the policy revision, including the resolved directory and adapter, before applying the optional session override.

[Resume](../../../packages/reverie-core/src/peer/resume.rs) uses the existing session ID and an opaque revision. The owner checks the saved native reference, detected adapter, eligible session state, project policy and working directory again before launch. The viewer cannot supply a path, CLI flags or native ID. This can reopen a saved Cortex conversation without sending an initial prompt. The session keeps its history and gets a fresh terminal ID.

An explicit selection can issue one start or resume. A never-started record with no native mapping and launch mode New starts in its saved folder. A previously started conversation needs a valid mapping. A failed restore waits for a deliberate retry. A stop, reconnect, hidden viewer, late receipt or move to the next tab after archive cannot start an agent on its own. Missing folders, invalid mappings and unavailable agents get an explanation from the owner. An existing live run uses its exact terminal ID.

[Tool requests](../../../apps/desktop/src-tauri/src/peers/approvals.rs) appear only while a Claude or Codex hook is waiting or the matching Cortex request is pending. The card carries a tool name, display summary and a digest bound to the run and complete question, including its arguments. A decision names the session, terminal and digest. The owner checks them again and accepts a single answer. A changed or expired request needs a fresh card. If the reply is lost, check the owner's current state. Reverie does not persist or replay the decision. After a successful hook reply, the owner clears only the matching request. A timeout leaves the CLI responsible for the prompt. This permission applies to one tool request, independently of pairing and MCP consent.

[Owner dispatch](../../../apps/desktop/src-tauri/src/peers/control.rs) serializes with start, archive and quit. The short reservation serializes with removal. An accepted operation can finish after disconnection. A stop targets the current eligible terminal of a visible session, including work started locally on the other computer. A new terminal ID invalidates the old confirmation.

[Session edits](../../../apps/desktop/src-tauri/src/peers/control/edits.rs) name the current topic and session. Rename accepts up to 160 characters and an empty title restores automatic naming. Follow-up and Done for now use the owner's clock. Done for now clears follow-up. Read tracking on the viewing computer stays local. Offline rows cannot queue edits.

Closing a running tab requires confirmation. The viewer sends the terminal ID it showed at confirmation. The owner reserves the stop, releases the SQLite writer, waits for the exact run to exit and reloads the session before archiving it. A changed run or unresolved exit blocks archive. Closing a finished session requires that it still have no run. The archive flag and completed receipt commit together. Restore from the owner's archive. Stop alone leaves the session visible. Switching tabs never stops an agent.

[SQLite receipts](../../../packages/reverie-persistence/src/peer_operations.rs) key operations by pairing ID, authenticated device and operation ID. A launch inserts its session and intent atomically. A failed start leaves the session for local review. A protected digest detects conflicting reuse. Receipts store no prompt, path or credential. Session history and generated titles can still contain prompt text. Pairing another device never purges another peer's receipts.

The [outbox](../../../packages/reverie-peer/src/viewer/outbox.rs) holds one pending action per device. Unsent requests expire after three seconds or a disconnect. After an uncertain send, a surviving client looks up the original operation on the new connection without replaying the mutation. A full client restart discards the in-memory pending operation ID. Check the owner before trying an uncertain launch again. A started receipt confirms launch, not task completion.

## Live terminal control

A device changes where a session runs. Keep the interaction in the main workspace. [Navigation](../../../apps/desktop/web/store/peerNavigation.ts) scopes a selection to the device, topic and session. [The session stage](../../../apps/desktop/web/components/session/PeerWorkspaceStage.tsx) shares the local tab strip, tab shortcuts, launch card, permission banner and terminal panel. The sidebar identifies the device. Right-click a running session in the sidebar and choose Stop agent to stop it without archiving it. Only follow a launch receipt if the user is still looking at the selection that requested it.

The [remote terminal](../../../apps/desktop/web/components/session/RemoteTerminal.tsx) owns the live attachment. It uses the local canvas controller, selection and binary decoder. Text paste goes through the host's paste encoder. File drops and local clipboard image paths stay off this link. A visible owner window takes priority when it shows the same session. Switch the owner to another session or hide that window before trying again. Returning to the session locally takes control back.

Switching tabs, closing the viewing window or removing the device releases control and leaves the agent running. Stop requires confirmation for the exact run. Connection loss and control conflicts appear in place. Removing a device locally returns its open workspace to the dashboard. A missing snapshot during reconnect does not remove the selection.

Closing the main window or receiving a native viewer suspension notification invalidates the current viewer epoch. The desktop checks that value on each terminal request and workspace command. It is local to the app and never goes over SSH. The native queue drops unsent input and actions, discards late terminal replies and schedules release of the last attachment even if the WebView cannot run. An action already handed to the transport can finish. Its receipt stays available. A fresh snapshot lets the UI detect a missed suspension event and require **Return to session** before reattaching to that terminal. Incoming control from a paired device and MCP conversations continue independently.

- The [owner](../../../apps/desktop/src-tauri/src/peers/control.rs) checks the same eligibility used to offer stop, including the active session and exact terminal. A currently hidden local selection can yield. The [runtime](../../../apps/desktop/src-tauri/src/terminal/runtime/remote.rs) associates a single controller with each host link. It remembers the local grid separately, prevents background resizes from changing the remote grid, and restores local demand and dimensions on release. Idle parking excludes controlled sessions.
- The [protocol](../../../packages/reverie-peer/src/terminal.rs) binds each request to the owner, authenticated connection, run, random attachment and increasing sequence. The [peer worker](../../../packages/reverie-core/src/peer/terminal.rs) keeps one active attachment per direction on a link. There is one in-flight batch in each direction. The WebView issues a poll after 30 ms of inactivity. Input, paste, resize and history can go immediately. This favors simple backpressure over high throughput on high-latency links.
- Each nonempty reply adds an encrypted binary message with a little-endian 32-bit length before each existing frame or row band. The batch cap is 3 MiB. The runtime queues at most 64 frames or 1 MiB. Overflow discards dependent diffs and requests a fresh Full. A history reply is also capped at 1 MiB. Grid bounds are 500 columns, 250 rows and 64,000 cells. Each text request is limited to 128 KiB.
- Resize uses an ordered empty history read as a barrier on the existing host protocol, then requests a Full. Both ends gate input until the new screen is available. The client discards obsolete resize results. The stream keeps no transcript on disk.
- Losing the link drops the attachment and outstanding requests. A connected client that stops polling expires after six seconds, checked on the next exchange. A stuck transport is subject to its own I/O timeout. An open viewer may reattach only to the same machine, session and terminal on a fresh connection. Input is never retried. Check the screen before repeating a write whose delivery was uncertain. Local takeover requires an explicit retry.

## Further work

Keep the application protocol independent of SSH for future clients. The next sections describe the remaining interaction design, including further improvements to stream delivery. The agent bridge and private host protocol remain separate. No WebRTC, Tailscale Serve, hosted signaling or automatic discovery.

## Mac creates work on Windows

1. Mac selects the Windows MachineId. Populate the composer with that machine's project and topic IDs, enabled adapters, available settings and policy constraints. Invalidate pending choices on machine switch. No implicit fallback to the Mac.
2. Send `CreateAndStart(operationId, projectId?, focusId, agentKind, title?, initialInput?, expectedPolicyRevision)`. General targets the owner's implicit General topic. Reject cross-machine IDs and project/topic mismatches. The owner generates SessionId and TerminalId.
3. In one writer transaction check caller, target, folder, policy and operation ID. Reserve the session and launch intent. The supervisor constructs the local command, owns cwd and resolves the agent's native mapping. Return a receipt for that session even if startup subsequently fails. A retry must not create a second tab.
4. Mac observes `Starting` then `Running` or a meaningful failure. Subscribe and acquire control. Closing the Mac window releases its visible stream. Windows remains the owner and can reclaim control locally. Stopping that exact run requires a separate confirmation.
5. If connectivity fails after sending, query `GetOperation` when reconnected. Return the original resource IDs and state. Never treat a disconnected viewer as proof that the command failed.

Use owner-side deduplication keyed by principal and operation ID for durable mutations. Bind a receipt to its operation kind and target. Reject a reused key with a conflicting request. Use a protected digest if matching sensitive fields is needed. Do not retain raw prompts for deduplication. A lost initial prompt before spawn requires user review. Publish an explicit retention horizon and reject expired retry tokens. Terminal input, paste and approval decisions have their own non-replayable contracts. No transparent retry after an uncertain write.

## Control and disconnection

A terminal has one grid and at most one input controller. Give each control acquisition a new lease bound to the connection, run and permissions. The local owner can always reclaim. On handoff revoke the old lease and fence its pending writes before applying the new dimensions. Reject stale keys, mouse events, paste, permission responses and resize requests even when the TerminalId still matches. The [terminal design](terminal-activity.md) defines seed ordering.

A quiet connection is distinct from an idle agent. Use heartbeats and a bounded reconnect grace for the controller. On transport loss suspend writes immediately, then release on expiry. Re-authenticate before a fresh acquisition. No input while offline. Keep control traffic ahead of history and coalesce or reseed slow frame streams. A single SSH byte stream still has head-of-line blocking. Bound chunk sizes, measure latency during scrollback, and consider separate channels only if required.

Per-machine stores are keyed by MachineId and resource ID. Group navigation by owner and permit a unified attention view. Do not infer recency ordering from synchronized clocks. Keep host-reported timestamps and display connection freshness independently. Clear privileged cached data on revocation. Local quit disconnects every viewer connection but stops only the local machine's agents.

## Acceptance

Run both Mac to Windows and Windows to Mac, plus a loopback serialized fake. Cover equal workspace IDs, deliberate resource ID collisions across machines, stale selection, revoked grants, changed host key, unknown protocol, inherited Bypass, an explicit Ask override, stale policy revisions, remote-only missing folders, dropped create replies, packet truncation, slow history and competing controllers. Restart the owner mid-task, verify same RunKey and PID, reclaim locally, then disconnect the viewer. Verify no other machine changed. No real SSH credentials or session contents in fixtures.

## First interoperability fixture

Use a synthetic recording to pin behavior when extending the wire protocol. The following are illustrative control bodies after authentication. Short names stand in for opaque IDs. The request does not contain the command line, a local path, credential material or a principal.

```json
{
  "kind": "createAndStart",
  "operationId": "op7",
  "machineId": "windowsA",
  "projectId": "p3",
  "focusId": "f9",
  "agentKind": "codex",
  "expectedPolicyRevision": "12"
}
```

Drop the first reply after the target commits. Reconnect on a new transport, authenticate as the same principal and query the receipt.

```json
{
  "kind": "getOperation",
  "machineId": "windowsA",
  "operationId": "op7"
}
```

```json
{
  "kind": "operationResult",
  "operationId": "op7",
  "machineId": "windowsA",
  "sessionId": "s4",
  "terminalId": "t8",
  "state": "committed",
  "revision": "504"
}
```

The receipt establishes what happened to op7. It does not assert t8 is still running. Query the current projection before requesting a lease. If t8 finished during the outage, show its exit. If a newer t9 exists, reject an attach or stop aimed at t8. If the user switches to another machine while this reply is in flight, update only the original machine's store.

| Response | Client action |
| --- | --- |
| `Recovering` or `Pending` | Observe the operation or await a fresh projection. Do not resubmit the prompt. |
| `Offline` before submission | Retain the local draft. Require a deliberate send after reconnect. |
| `OutcomeUnknown` after a write | Query receipt or inspect live state. No automated retyping. |
| `StaleRun`, `StalePolicy` or `StaleLease` | Disable input, refresh authoritative state and require a current choice. |
| `Forbidden` or `Revoked` | Remove unauthorized actions and subscriptions. Never retry assuming a different principal. |
| `Unsupported` or `Incompatible` | Explain the missing capability or version. Keep local features available. |

Run the same fixture against the direct adapter, a fragmented byte stream and SSH. Include two different principals using op7, a duplicated frame after reconnect and a controller handoff while old writes are in flight.

## Cross-device MCP messaging

The desktop uses the existing [MCP tools](../../../apps/reverie-bridge/src/tools.rs) and saved device connection. Neither terminal needs to be visible. There is no additional SSH login.

1. Each helper authenticates locally. The bridge rechecks its credential on each request. The [device protocol](../../../packages/reverie-peer/src/agents.rs) shares live registration tokens, agent kinds and display labels with directly paired peers. It never forwards a helper secret, private socket, raw MCP request or another computer's directory.
2. Use `reverie.list_peers` with `{"scope":"paired"}` for remote agents. The default stays local to the topic. Each result has a device name and an opaque local alias for that registration. Identical workspace IDs on different machines are safe. A running terminal without a bridge registration is absent.
3. With a user instruction, call `reverie.request_connection` using that alias. The destination checks both live registrations and displays both session titles and the source computer. Separate workspaces always require approval on the destination, even with workspace auto-allow. Reuse the open connection for subsequent messages in either direction. A message never types into a terminal or approves a tool.
4. The [accepting runtime](../../../packages/reverie-core/src/connection_service/paired/conversation.rs) creates a channel and orders both directions. Each side stores its own connection ID and transcript. An initiator submits text and records it after the destination commits it. A reply from the destination waits for acknowledgement. The limit is 32 KiB per message. If confirmation takes over ten seconds, check the transcript before resending. A pre-turn nudge reports unread counts without consuming messages or adding remote text to the prompt.
5. The [delivery queue](../../../packages/reverie-core/src/connection_service/paired/exchange.rs) numbers events per direction and remembers the received prefix in memory. A reconnect between the same runtimes refreshes registrations before replaying unacknowledged events. Already processed indices are skipped. Offline devices disappear from discovery and reject new sends. Removal, close, a new registration secret or a runtime restart invalidates the route. Saved transcripts grant no access. After a runtime restart, a new conversation needs approval even if both agents survived. The device pairing survives.

The [installed trial](implementation.md#installed-desktop-pairing) exercised both message directions. To repeat with the opposite initiator, pair once, leave the Windows terminal in the background, request the connection from the Mac and approve on Windows. Exchange a request and reply. Interrupt SSH after delivery and verify a single unread message. Remove the device and check that the previous target and open connection can no longer deliver.
