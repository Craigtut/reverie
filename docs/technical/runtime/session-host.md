# Session host and recovery

[Decision record](README.md) · [Composition](composition.md) · [Terminal and activity](terminal-activity.md)

The macOS desktop runs one private host per live terminal. Network clients never speak the host protocol. The workspace owner mediates all control.

[Recovery](../../../apps/desktop/src-tauri/src/terminal/runtime/audit.rs) reserves discovered sessions before opening the workspace to launches. Startup waits up to 800 ms for the initial pass. Later passes rotate through up to four pending records every three seconds. Existing links handle their own reconnections. A late attachment publishes `terminal_inventory_changed` so the viewer can bind without a restart. Uncertain ownership blocks a replacement launch.

Today the local implementation uses private files and OS locks. The installation identity, SQLite run intents and event cursors below describe the target for cross-device operations.

## Recovery in the desktop build

[Discovery](../../../apps/desktop/src-tauri/src/terminal/host/discovery.rs) reads canonical terminal UUIDs in the private host directory. A directory read failure still stops startup. A single unreadable JSON record preserves its terminal ID while healthy hosts continue through recovery.

New hosts save a private `.launch` copy of the run identity, including the scoped connection secret and child birth evidence, after publishing the child PID and before releasing the launch gate. If JSON decoding fails, recovery can authenticate the original host or verify its group using the copy. The copy never supplies an exit outcome. A missing primary file, a redirected primary path or conflicting ownership evidence requires repair. Restore the matching private record in place. Never publish these files or remove a lock to bypass recovery.

- A known session mapping from the update journal or a missing record's launch copy protects the corresponding row. An unidentified legacy run protects every session present at startup. Fresh sessions can still launch unless a quit is pending.
- The tray's reconnecting item shows each pending terminal ID, its session name when available and the current recovery step. **Retry now** wakes the audit and disconnected link monitors. It cannot create a replacement process.
- Quit retains its stop marker until every run resolves. A live update checks the host identity and child PID of every link. Recovery never recreates a missing lock as evidence that an owner exited.
- [Hook ingress](../../../apps/desktop/src-tauri/src/terminal/ingress/hooks.rs) retries queued lifecycle messages after an upstream rejection or transport failure even when the CLI goes quiet. It pauses retries while detached. A permission request keeps its original deadline across replay. Losing an acknowledgement can still cause duplicate lifecycle events, and host death loses the in-memory queue.

The focused tests cover corruption beside a healthy record, an invalid link, conflicting identities, missing locks, ID reuse and a rejected hook followed by a quiet CLI. The [process test](../../../apps/desktop/src-tauri/tests/session_host.rs) reconnects to a real host and verifies input and shutdown.

## Why an independent process

[TerminalSessionRuntime](../../../apps/desktop/src-tauri/src/terminal/runtime.rs) now supervises links. The [host server](../../../apps/desktop/src-tauri/src/terminal/host/server.rs) owns the worker that drains a PTY into Ghostty. A surviving CLI alone cannot restore the grid. The desktop keeps launch decisions, workspace writes and activity interpretation.

The host owns a single incarnation. After its agent exits it cannot be repurposed to launch another command. Once a host accepts Start it can only report that attempt or stop its tree. The supervisor is the sole issuer of starts. This limits the work that needs to be backwards compatible.

## Identity and durable evidence

Use one app owner lock per OS account, channel and data root and one exclusive host lock per session. Dev and release never share endpoints or records. The OS releases a dead owner's lock. A timestamp or PID file alone is insufficient. Never unlink a locked inode to steal ownership. A second desktop invocation asks the first to show its window. An SSH relay cannot claim the owner lock.

| Evidence | Writer | Contents and lifetime |
| --- | --- | --- |
| Installation identity | Runtime | Random MachineId, channel and root identity. Stable across updates. |
| Run intent in SQLite | Runtime | RunKey, operation ID, state, desired action, last committed event sequence, host protocol, creation and last transition. One unresolved run per session. |
| Private launch material | Supervisor | Per-run randomly generated secret, restricted to this user. Persist before launch, pass by private bootstrap handle. Never in argv, command logs or workspace projections. |
| Discovery record | Host | RunKey, endpoint locator, host process identity including start evidence, protocol range, build and phase. Add child identity and containment evidence when available. Publish by atomic replace under the private root. |
| Exit receipt | Host | RunKey, final sequence, observed outcome, termination reason if known, native ID evidence and cleanup status. Persist before releasing lock. No output, environment or prompt. |
| Stop batch | Runtime | Durable intent for exact runs, outstanding verification, parent mutation or quit. Survives partial cleanup. |

Index records by run under a protected directory independent of the install location. Validate owner, ACL, type and parent path before following any locator. Use random short socket names within a user-owned directory on Unix and local-only named pipes with an explicit user ACL on Windows. Reject unexpected links or reparse points. Create bootstrap handles with a closed inheritance list. The CLI inherits only its own scoped hook and bridge credentials. It must never inherit the supervisor's handles or credentials.

Use OS peer identity where available and a reviewed authenticated handshake with per-run secret, fresh challenges in both directions, negotiated version and RunKey binding. Use an established implementation. Never trust the record's declared PID as the identity of the connected peer. Validate that the endpoint belongs to the expected host instance. Do not disclose credentials or accept commands before authentication. Treat arbitrary code already running as this OS user as a limitation of this trust boundary. Do not promise isolation from a fully compromised user account.

## Launch transaction

1. Serialize on the local session. Check shutdown gate, effective archive, policy, path availability, native identity collisions and request deduplication. Resolve an existing healthy run to attach. Return `Recovering` on unresolved ownership. Reserve the session and a fresh TerminalId in the writer before spawning. A remote caller cannot supply a TerminalId.
2. Store the intent, private material and launch request identity. Do not persist the environment or initial prompt. If interrupted before enough input exists to start, mark the request incomplete and require a deliberate retry. A new prompt must never be inferred.
3. Spawn the matching bundled host outside the GUI lifetime. Give it a bootstrap channel, no GUI stdio dependency and no updater-owned cleanup group. The host takes the session lock and publishes a `Prepared` endpoint. No agent exists yet. Prepare stable hook and bridge endpoints and return their locators to the authenticated runtime.
4. Resolve CLI path, cwd, inherited launch policy, credentials and session mapping on the execution machine. Build the command through the adapter. Inject host-owned hooks and exact launch identity. Preserve General scratch creation and template setup. Recheck the reservation before sending one `Start`. A prepared host with no Start and no owner expires without spawning.
5. Host checks RunKey and launch nonce, refuses reuse, creates containment, sets up PTY/VT and output draining, records child identity, then returns `Started`. Put the child behind a startup barrier until ownership evidence is durable. On macOS the [launch helper](../../../apps/desktop/src-tauri/src/terminal/host/launch.rs) starts inside the PTY. The host and helper check peer PIDs on a private Unix socket. The host verifies the group leader and writes its PID and birth time before sending the command. The helper exits on EOF or timeout and uses exec to preserve the PID on release. On Windows prove assignment to a Job Object before releasing the suspended child. If the PTY library cannot do this, resolve the gap in the platform adapter before claiming crash-safe spawn.
6. Commit `Running`, durable native ID evidence where available and the operation result together. Start watchers, restore visibility and attach viewers. Deferred initial input belongs to the one host launch and is never resent on reconnect. A lost Started reply triggers discovery of the exact RunKey, never another Start.
7. If initialization fails after the child exists, terminate and verify its containment before releasing the lock. If ownership is uncertain, retain the record and block replacement. A late startup completion for a cancelled reservation must stop that same run.

A crash between send and commit is expected. The prepared/running endpoint and the exit receipt make the operation observable independently of the runtime. Administer secrets, discovery and receipts separately from the primary DB so a host never competes with schema migration.

## State machine and fencing

```text
Reserved -> Prepared -> Starting -> Running -> Stopping -> Exited
                            |          |
                            |          +-- natural exit ---> Exited
                            +-- launch failed --> verify cleanup --> Exited
```

Detached is an attachment state orthogonal to process state. A running host may have no runtime connection, a runtime and no viewer, or one active controller plus observers. Only a verified exit or proof that no child started settles an outstanding RunKey. Missing proof produces a runtime recovery state.

After mutual authentication the host issues a new supervisor epoch, fencing the previous connection. Accept only commands for that epoch and RunKey. Allow exactly one authenticated owner connection. Reject a second owner while the existing authenticated channel is healthy. After loss, require the owner lock and recovery handshake. Discard commands queued on a fenced channel, including delayed resize, input and approval responses. A stop already accepted is irreversible and reported on reconnect. Session and tab identifiers must never be sufficient to kill a run.

| Host request | Reply and invariant |
| --- | --- |
| Hello / Inspect | Protocol range, build, RunKey, phase, epoch, liveness, dimensions, sequence, pending interactions, terminal generation. No global inventory. |
| Start | Once from Prepared, bound to reserved launch. A duplicate nonce can only report the same attempt. |
| Subscribe / Ack | Ordered host facts after the committed cursor, or explicit gap plus authoritative current state. |
| Bind / Unbind | Replaceable frame subscriber. Bind seeds a full frame. Losing the sink leaves the PTY alive. |
| Input / Paste / Resize / ReadRows | Run, epoch, stream and control validation as applicable. No implicit spawn. |
| ResolveApproval | Exact pending key and deadline. Return accepted, expired or already resolved. |
| Stop / InspectStop | Idempotent by run and operation ID, including during launch. Report cleanup evidence. |
| AcknowledgeExit | Runtime has committed exit facts. Private record cleanup can proceed. |

## Boot and reconciliation

[Startup](../../../apps/desktop/src-tauri/src/main.rs) now takes the owner lock, reads the registry and calls [seed_with_surviving_sessions](../../../packages/reverie-core/src/workspace_service.rs) before restoring the host links. The old spawn sweep only processes legacy records. The following steps extend that baseline to durable operations and remote clients. A clean process exit marker is diagnostic only.

1. Take the owner lock. Open storage through the [migration guard](updates-migration.md). Seed missing graph roots only. Start in recovering mode. Reject launches, remote writes, automated relaunch and all reaping.
2. Load graph, unresolved intents, stop batches and host records. Enumerate the union, including receipts for hosts that exited with no runtime attached. Probe validated endpoints concurrently with bounded timeouts and per-session serialization. Verify locks and OS identities separately. A corrupt registry is never an empty inventory.
3. Resolve outstanding quit, stop, archive and delete intent before any attach. Reconcile every other run using the table below. Block affected sessions while allowing unrelated healthy ones to recover.
4. Rebind activity, hooks and agent bridge registrations. Fold missing events before exposing control. Normalize only conclusively inactive rows. Recompute sleep assertions, start idle policy and safely sweep unreferenced scratch roots. Publish one coherent snapshot, then deltas.
5. Repeat discovery on disconnect, wake and explicit retry. Run a low-frequency audit against the registry to catch missed exits or lost endpoints. Surface unresolved runs in the tray and workspace with retry and diagnostic detail. Do not require the user to find PIDs.

| Evidence | Action |
| --- | --- |
| Matching healthy live host and active row | Adopt, bind streams on demand. Keep native mapping and original start time. |
| Matching exit receipt, no live tree | Apply final evidence once, deregister, settle request, remove private files after commit. |
| Host live, durable quit/stop or verified archived ancestor | Finish the recorded stop and descendant verification. Never reactivate. |
| Verified host with a deleted row | Verify correct DB and installation, authoritative deletion and valid ownership before stopping. A missing or restored DB alone proves nothing. |
| Missing endpoint with held lock, incompatible protocol, auth failure or live unverified process | Quarantine the record, retry with backoff, block replacement and cleanup. Never send a signal solely because a timeout elapsed. |
| Two live claimants | Freeze control and launch, diagnose both independently, surface conflict. Do not guess based on start time. |
| No host, no lock, verified original process gone and no surviving contained tree | Finalize interrupted intent. Preserve mapping. Offer native resume only when supported. Never invent an exit code. |
| Dead host, surviving verified child group | Terminal ownership is lost. Stop only with strong OS identity and group evidence, verify, then offer native resume. Escalate ambiguous evidence to recovery UI. |
| Old run's exit arrives after replacement | Acknowledge the old record without changing the current session or deleting its files. |

Do not reuse [terminal/orphans.rs](../../../apps/desktop/src-tauri/src/terminal/orphans.rs) unchanged. Its JSON stores program, args and cwd and identifies an app-owned process group. Keep legacy records separate from host records. New registry entries should contain no raw command lines. The legacy reader is confined to migration.

## Stop and orphan policy

The runtime freezes new starts in scope before it gathers live and starting runs. Recheck the inventory after the confirmation UI returns. If the busy set grew, refresh the confirmation. Write a stop batch before dispatch. Parallelize stops with bounded concurrency. Acknowledge only once the direct child has been reaped and containment is empty. Track graceful and escalated outcomes separately. A host dying mid-stop leaves the batch outstanding.

On Unix preserve the dedicated process group in [pty.rs](../../../packages/reverie-core/src/pty.rs). The present 400 ms grace is a baseline to measure. A leader exiting before its descendants does not prove cleanup. Test a grandchild ignoring termination after its parent exits and a helper holding the PTY open. Never signal a reused group. A process that deliberately starts a separate session can escape group containment. Document the OS limit and report incomplete verification instead of claiming universal cleanup. On Windows use the [platform gate](platforms.md).

Archive and delete reserve the subtree, stop all affected runs, then commit the mutation. If a stop fails, preserve recoverable rows and scratch files and show the incomplete operation. Do not automatically restart already stopped runs. For an explicit restart, wait for verified exit and issue a fresh TerminalId. For an idle park, preserve normal resume behavior.

Hosts keep reading the PTY while the supervisor is absent. They retain pending interaction deadlines and status evidence. They exit after their tree ends, leaving a receipt even if no app ever returns. A disconnected host with a still-live child needs a last-resort policy. The first implementation recovers on the next launch. A later option is one bounded attempt to reopen the installed app after an unplanned disconnect. This would require a shared crash-loop guard and suppression during quit or update. Detached work has no silent time-based kill by default. Before rollout decide whether long-unattended, proven idle hosts can park autonomously. Unknown, working and approval states must never be treated as idle from lack of output.

### Host failure on macOS

A record from a gated launch can prove no command ran if the host lock is free and no PID was published. A legacy record without a PID or exit receipt remains ambiguous. If a host dies after launch the owner checks the lock, user, group leader and microsecond birth time before stopping a surviving group. Recovery checks for group disappearance before retiring the receipt. An unverified group remains protected. A lost host without an exit result leaves the exit code unknown.

The workspace commit precedes update acknowledgement and receipt removal. If any step fails, the supervisor holds the session for retry. A missing session or ancestor cannot authorize a stop. Explicit Quit still applies to authenticated local hosts.

## Proof of ownership

When investigating recovery risk, interrupt the affected transition. For example, losing the Started reply exercises duplicate launch prevention. A stale endpoint exercises ownership verification. Assert one successful start at most, no unverified kill, no action against another run and a visible recovery path for every unresolved intent. Test a real main-process kill separately from a WebView reload.

## Recovery trace for the first integration test

Use two fixture runs, A and B. A keeps emitting a counter and holds an approval. B exits while the desktop is absent. The runtime has committed through fact 41 for A and 18 for B.

| Point | Host evidence | Expected runtime action |
| --- | --- | --- |
| Application exits during update | A holds its session lock and original HTTP waiter. B still runs. | No stop batch, no cleanup, no normalization. |
| Before relaunch | A emits fact 42. B writes exit receipt 19 and terminates. | No subscriber is required for either change. |
| New owner opens storage | Both rows may still say Running. Only A has an endpoint. | Load both intents. The discovery set includes B's receipt. Start no CLI. |
| Owner reconnects | A proves the same RunKey and issues a new epoch. | Replay fact 42 or rebuild from a gap. Publish the remaining approval deadline. Bind a fresh Full if selected. |
| Owner settles B | Receipt 19 contains a verified final outcome. | Commit observed exit, mapping and cursor together. Remove receipt only after commit. |
| Owner dies before acknowledging B | Receipt 19 remains on disk. | On next boot the already committed cursor suppresses duplicate completion. Finish cleanup. |
| User explicitly quits | A's waiter is still pending or expired. | Record quit, stop A, verify its group, close the waiter without granting permission, acknowledge the exit and finish quit. |

Repeat with A's lock held but endpoint unavailable. The owner must surface A as unresolved and still settle B. A subsequent request to start A must return a recovery error. This detects the dangerous shortcut of treating an unavailable endpoint as a dead process.
