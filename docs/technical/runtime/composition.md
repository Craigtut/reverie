# Runtime composition and extraction

[Decision record](README.md) · Target composition. The starting-point audit used `f16e021` with a local companion experiment present. See [current status](implementation.md#current-status) for the modules already extracted.

## Four boundaries

| Boundary | Owner | Contract |
| --- | --- | --- |
| Application operations | Execution machine's runtime | Authorize a typed request, commit a change, publish an ordered view. The embedded client calls the same handler as a paired device. |
| Device connection | Shared client and the runtime's peer endpoint | Negotiate capabilities, establish caller identity, project a view, detect gaps, reconnect. Only projected data crosses a machine boundary. |
| Local supervision | Session supervisor and a child-independent host | Reserve a run, spawn once, observe it, bind a stream, stop it, acknowledge its exit. Never reachable via a remote passthrough. |
| Presentation | Tauri adapters, native surfaces and React | Translate commands, paint frames, manage local focus and drafts. Closing a surface detaches a subscriber. |

One user operation can cross several boundaries. A device link must never be handed a local host handle. A change to the local PTY command set must not expand what a remote principal can do.

## Rust dependency graph

These are ownership units. Create a crate when it separates build dependencies or has multiple real consumers. Start new behavior in cohesive modules behind narrow interfaces.

```text
desktop shell  -> client + runtime + persistence + platform adapters
headless test  ->          runtime + persistence + platform adapters
client only    -> client -> protocol
runtime        -> protocol + core + supervisor + repository traits
persistence    -> core + runtime storage contracts
supervisor     -> host protocol + local transport
session host   -> host protocol + terminal engine + agent-facing ingress
terminal engine -> terminal types + PTY + Ghostty
device link    -> Iroh endpoint, trust list, pairing (reusable, no Reverie dependencies)
```

- **Protocol.** Small Rust types for machine-qualified references, capability snapshots, authorized views, operations, errors and event envelopes. No Tauri, SQLite, Ghostty or transport dependencies. Reuse existing ID and terminal types from a dependency-light module. Split out their owning types or map explicitly at a DTO boundary. Avoid duplicating domain policy in serializers.
- **Core.** Keep domain invariants in [WorkspaceService](../../../packages/reverie-core/src/workspace_service.rs), [agent adapters](../../../packages/reverie-core/src/agents.rs), activity reconciliation and connection policy. The [current manifest](../../../packages/reverie-core/Cargo.toml) pulls in PTY, gix, notify and HTTP server dependencies unconditionally. A Tauri-free dependency is not automatically a mobile dependency. Do not make the client depend on this whole crate. Keep host-only dependencies behind the execution boundary.
- **Runtime.** Own the application command handlers, launch planning, session supervisor, current activity bindings, peer authorization, lifecycle state and event publication. Give each its own state and narrow API. A composition root wires handles together. Never move all Tauri state fields into a single runtime object that also implements every operation.
- **Client.** One connection state machine per execution machine, one reducer for snapshots and ordered events, and a control handle per selected terminal. Compose a multi-machine view from those reducers. Reuse on desktop and future mobile. Device-local drafts, navigation and renderer caches stay on the viewer.
- **Session host.** A separately runnable binary with no dependency on Tauri or the workspace repository. Its private contract carries launch, attach, control and exit evidence. Keep the Ghostty binding and build scripts here or in its terminal engine dependency. A reader and a VT worker are internal implementation details.
- **Platform adapters.** Resolve data paths, bookmarks, executable discovery, process containment, local IPC, sleep assertions and platform UI on their respective sides of the boundary. Pass explicit paths and capabilities into runtime construction. Headless test binaries use temporary roots and real local IPC. No synthetic AppHandle.

Preserve the root workspace's default Swift-free, Zig-free checks. The [desktop manifest](../../../apps/desktop/src-tauri/Cargo.toml) currently declares its own workspace. Decide where the native host builds before adding members. A practical first choice is a dedicated native workspace for host and VT with the existing Zig wrapper. Do not feature-unify Ghostty into every core test through a default workspace member. Keep protocol and runtime tests runnable with a fake host. Update the version script, lockfile checks and bundle scripts together.

## State ownership and serialization

Define `MachineId` per installation and data channel. The same `WorkspaceId` can occur on multiple machines because `seed_workspace_id()` uses a constant. Preserve all existing graph IDs. Use `(MachineId, SessionId)` for a tab and `RunKey = (MachineId, SessionId, TerminalId)` for one process lifetime. A native CLI ID is adapter evidence. A PID is local diagnostic evidence. Neither routes control messages.

Keep these axes independent.

| Question | Owner | Example |
| --- | --- | --- |
| Does the session belong in this view? | Domain graph and ancestor archive bits | Archived project hides a still-unarchived child. |
| What is durable? | Workspace repository | Native reference, policy override, last validated exit, latest activity, timeline. |
| Is this incarnation alive? | Supervisor, verified against host | Starting, running, stopping, exited, recovery unresolved. |
| What is the agent doing? | Activity interpreter | Working, awaiting permission, awaiting response, idle, done. |
| Who can type and resize? | Runtime lease manager | One controller per live terminal. |
| What can I see right now? | Client connection and view | Offline snapshot, recovering, current, permission revoked. |

The owner shares a single repository between workspace and activity services. [WorkspaceService](../../../packages/reverie-core/src/workspace_service.rs) and [activity persistence](../../../packages/reverie-core/src/activity_persistence.rs) use the repository's writer for the full read, change and save sequence. A native claim and its first activity commit in one SQLite transaction. Folder probes happen outside the writer. A generated title must still match the expected conversation and prior title. Reordering a list, moving a session with its neighbors or relocating a project with its session folders each uses a single SQLite transaction. These writes update only the affected columns.

The [supervision module](../../../packages/reverie-core/src/session_supervision.rs) owns run records, startup protection, recovery decisions and running and exit commits. [Idle policy](../../../packages/reverie-core/src/idle_policy.rs) evaluates a snapshot and elapsed time. Both are independent of Tauri. The desktop supplies the OS process evidence, event delivery and transport. It rechecks the current terminal, recovery status and activity immediately before parking.

An operation that spans external work follows a split sequence. Validate ownership, policy and scope. Persist intent and reserve affected objects in a short transaction. Do the external work outside the writer. Re-enter with the operation ID and expected run to settle success or failure. Publish only committed results. Archive, remove and folder relocation must exclude concurrent launches under the affected ancestor. Validate the ancestry again at launch commit.

## Concrete extraction map

All Rust shell paths below are relative to [desktop src](../../../apps/desktop/src-tauri/src/). Web paths are relative to [web](../../../apps/desktop/web/).

| Current entry | First change | End owner and check |
| --- | --- | --- |
| `main.rs` setup, `state.rs`, `shutdown_marker.rs` | Inject explicit roots and platform ports. Split boot into storage, discovery, reconciliation, ready. | Runtime startup is testable with no window. Shell owns native event loop. |
| `commands.rs` start, archive, delete, permission, hook setup | Extract request validation and orchestration. Keep adapter command construction on the target. | Runtime handlers shared by direct calls and remote dispatcher. Reject raw executable and environment overrides from peers. |
| `terminal/runtime.rs::run_stream_worker` | Separate PTY/VT ownership from title, native capture, file watch and session writes. Replace captured Tauri channel with a replaceable stream subscription. | Engine feeds identical bytes to a test sink and Tauri. Then move engine to host. |
| `terminal/ghostty.rs`, `terminal/wire.rs` | Preserve generation, row IDs, mode bits and binary layout. Keep native fixtures with the engine. | Host encodes once, desktop forwards bytes. Rust and TS agree on golden payloads. |
| `activity_bridge.rs`, `correlator.rs`, `claude_activity_poll.rs`, `codex_titles.rs`, `reentry_summary.rs` | Replace `AppHandle` lookups and emissions with typed inputs and a run-aware writer. | Runtime owns watches, reconciliation and event sequence. No UI subscription needed. |
| `bridge.rs`, `connection_commands.rs`, `bridge_installer.rs` | Separate agent-facing stable ingress from connection policy and installation. | Host proxies calls to local runtime. Runtime owns connection records. Install remains explicit and local. |
| `terminal/reaper.rs`, `keep_awake.rs`, `power.rs` | Compute protection using all controllers, pending requests and live output. | Runtime manages resource policy without a focused WebView. OS implementation is replaceable. |
| `hooks/useAppQuit.ts`, `hooks/useAutoUpdate.ts`, `services/updateApi.ts` | Move pending update handle, busy check and final intent to Rust. | Tray and window invoke the same lifecycle controller. Window loss cannot decide quit. |
| `hooks/useTerminalSession.ts`, `store/terminalStore.ts`, `hooks/useWorkspaceMutations.ts` | Consume scoped bindings. Separate observe, acquire, attach, create and restart. Remove frontend pre-termination. | A remount attaches to the existing run. One backend decision per mutation. |
| `hooks/useSessionActivity.ts`, `hooks/useWorkspaceModel.ts`, `services/shellApi.ts` | Subscribe to a versioned projection and detect gaps. | Frontend derives views without becoming the inventory source. |
| Speech, dispatch, clipboard, shortcuts, native windows, UI health | Expose only supported actions. Dispatch selections include machine scope. | Device-local shell. Remote users cannot invoke a local debug or automation command. |

The experimental companion is an integration consideration only. If retained, replace any board supplied by React with a restricted runtime projection. Do not widen its input surface or assume it ships.

## Proposed interfaces

```rust
// Signatures show ownership. Async details depend on the chosen executor.
trait Application {
    fn execute(&self, caller: Caller, command: Command) -> Result<Receipt, Error>;
    fn observe(&self, caller: Caller, scope: Scope) -> Result<Subscription, Error>;
}
trait RunSupervisor {
    fn ensure_running(&self, intent: LaunchIntent) -> Result<RunKey, LaunchError>;
    fn attach(&self, run: RunKey, sink: FrameSink) -> Result<Attachment, AttachError>;
    fn stop(&self, run: RunKey, reason: StopReason) -> Result<StopReceipt, StopError>;
}
```

The authenticated adapter supplies `Caller`. Payloads cannot assert who sent them. A receipt can report pending work. Subscriptions own cancellable readers with bounded queues. Dropping the last view releases rendering demand, never the process. A remote client receives a projection of a receipt, never handles or host secrets. Use direct in-process calls for desktop. Serialize the same operation types only where a transport needs bytes.

## Build proofs

1. Build a tiny test executable against the runtime with a temporary SQLite workspace and a fake host. Create, observe, stop, archive, restore and reopen a session with no UI dependencies.
2. Run the same command trace through an in-memory serialized peer and compare authorized views. Simulate a send failure between commit and reply.
3. Replace the fake host with a separate binary and a synthetic interactive program. Disconnect every UI subscriber while the program continues writing, then attach a clean subscriber.
4. Inspect target dependency graphs. The client-only build must omit Tauri, Ghostty, PTY, Swift, SQLite hosting and agent launch code. The headless test must compile from sources outside `apps/desktop`, including any required build scripts, with no GUI or speech dependencies. This is an architectural test, not a new shipping target.
