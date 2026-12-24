# Activity ingestion architecture

Reverie's durable job is to take session lifecycle signal from an open-ended set
of agent CLIs, each of which exposes that signal in a different way, and normalize
it into one internal model so the product (dashboard, glyphs, state rollups) stays
CLI-agnostic. This doc describes the ingestion spine: where signal enters, how it
is normalized, and how to add the Nth CLI.

The normalized model is [`ActivityState`](../../packages/reverie-core/src/activity.rs)
(status, sequence, cwd, active tools, awaiting-permission, last error, final exit).
The status taxonomy is `working`, `idle`, `awaiting_input`, `awaiting_permission`,
`awaiting_response`, `done`, `error`. Two of those are first-class blocking UI
states every adapter must be able to produce rather than degrade:
`awaiting_permission` (blocked on a tool-permission decision, suppressed under
auto-approve) and `awaiting_response` (blocked mid-turn waiting for the user to
answer a question or approve a plan: Claude's AskUserQuestion / ExitPlanMode
pickers or an MCP elicitation dialog, and unlike `awaiting_permission` it is not
suppressed by auto-approve, so a "yolo" session can still sit on a question).

`idle` is Reverie's neutral prompt state after startup, resume, or interruption.
It carries no new result to review. `awaiting_input` means a turn completed, so
it can produce the unseen-result indicator. Opening a conversation never creates
a completion timestamp.

## The spine

There is a fixed pipeline with exactly one pluggable stage. Only the **Source**
varies per CLI; everything downstream is shared and never per-CLI.

```
 transport engines (Sources)                       universal spine (never per-CLI)
 ───────────────────────────                       ─────────────────────────────────
 hook server  (PUSH)      ─┐
 session_log  (FILE)      ─┼─► ActivityUpdate ─► correlate() ─► ActivityPersistence.record
   ├─ Codex  (append-fold)│      { source,        - resolve SessionKey -> Reverie session
   └─ Cortex (snapshot)   │        key,            - capture native id on first sight
 Claude agents JSON (POLL) ┘        fidelity,       - reconcile dual-source by turn + fidelity
                                    state }         - emit session_activity_changed
                                                    - emit session_record_changed on capture
```

The contract between the two halves is one type,
[`ActivityUpdate`](../../packages/reverie-core/src/activity_source.rs):

```rust
enum ActivityUpdate {
    State   { source: ActivitySourceKind, key: SessionKey, fidelity: Fidelity, state: ActivityState },
    Removed { source: ActivitySourceKind, key: SessionKey, native_session_id: String },
}
enum SessionKey { Reverie(SessionId), Native(String) }   // the two binding modes
enum Fidelity   { Coarse, Inferred, Definitive }         // Ord; higher wins ties
```

A source's only obligation: produce `ActivityUpdate`s and run a thin drain that
hands each to `correlate`. The binding, native-id capture, merge, and emit happen
once, in the [correlator](../../apps/desktop/src-tauri/src/correlator.rs), for
every CLI. The drains live in
[`activity_bridge.rs`](../../apps/desktop/src-tauri/src/activity_bridge.rs) and are
deliberately one-liners.

## The four orthogonal axes

A new CLI is classified on four independent axes. Most combinations reuse existing
machinery, so adding one is usually "pick the engine, write a thin wrapper."

1. **Transport** (how bytes arrive): `push` (the CLI POSTs to our hook server) |
   `file-watch` (the CLI writes a file we watch) | `poll` (we pull an API on an
   interval) | `in-band` (we parse the PTY/OSC stream we already render).
2. **Derivation**: `snapshot` (one small read is the whole current state) | `fold`
   (accumulate current state from a stream of deltas).
3. **Binding**: `token` → `SessionKey::Reverie(id)` (the source already knows the
   Reverie session, e.g. a per-session hook token) | `native-id` →
   `SessionKey::Native(String)` (the source only knows the CLI's own id; the
   launch-time capture poll attaches the native ref so it can bind).
4. **Fidelity**: how complete and real-time the signal is. Drives multi-source
   merge precedence (`Definitive` hook > `Inferred` log-tail > `Coarse` parse).

Snapshot-vs-fold is **one transport (file-watch) with two derivations**, which is
exactly why one engine serves both.

### Where the current CLIs sit

| CLI    | Transport  | Derivation | Binding   | Fidelity     | Engine |
| ------ | ---------- | ---------- | --------- | ------------ | ------ |
| Claude | push + poll | event + snapshot | token + exact native id | Definitive hooks, Coarse status fallback | `hook_server` + `claude_activity` |
| Codex  | file-watch + push | fold | native-id | Inferred\* (+ Definitive hooks) | `session_log` (`CodexLogSource`, Append) + `hook_server` |
| Cortex | file-watch | snapshot   | native-id | Definitive   | `session_log` (`CortexStateSource`, Snapshot) |

\* Codex combines turn-level sources. Its rollout records are not first-class
lifecycle transitions (`awaiting_permission` is folded heuristically from
`with_escalated_permissions`, so the watcher is `Inferred`), so Reverie layers a
second source on the same session: per-session Codex lifecycle hooks injected via
`-c` overrides ([`codex_hooks.rs`](../../packages/reverie-core/src/codex_hooks.rs))
that POST `Definitive` edges to the hook server. The two sources are merged
turn-by-turn by the reconciler before persistence (see The correlator, below).

## The engines

### Push: the hook server

[`hook_server.rs`](../../packages/reverie-core/src/hook_server.rs) binds a localhost
HTTP server. The launch path mints a per-session token and registers it against the
owning `SessionId`; the CLI is configured to POST lifecycle events, or run a small
forwarder for an external notification, to
`/hooks/<cli>/<token>`. Each payload is translated to an `ActivityUpdate::State`
keyed `Reverie(id)` at `Definitive`. The native CLI id rides along in
`state.session_id` and is captured into the record on first sight. This is how
Claude works (via `claude --settings <file>`, no credential-home redirect).

The captured native id is **not immutable**. A CLI can switch the active
conversation inside one running process (Claude `/resume` of an externally
started session, or `/clear`), which surfaces as a `SessionStart` edge carrying a
*new* native id under the same token. The translator flags such edges with
`session_boundary: true` on the `ActivityUpdate::State`, and `ActivityPersistence.record` at that boundary re-points the session's
`native_session_ref` to follow them. This is safe (not a folder-scan guess)
because the token authenticates the owning Reverie session directly, so the edge
is the live process telling us, authenticated, which conversation it now holds.
Without it the dashboard would freeze (activity routes by native id) and a later
resume would target the abandoned conversation. The re-point is CLI-agnostic: any
future push-hook CLI only has to set `session_boundary` on its own start edge.

### File: the session-log engine

[`session_log.rs`](../../packages/reverie-core/src/session_log.rs) watches only the
**active** session files it is told to (`SessionLogControl::register` /
`unregister`), tracks a byte offset per file, and feeds each `SessionLogFold` only
the bytes since the last read. Cost scales with new output, not accumulated history
(the difference between O(new bytes) and re-folding a 100 MB+ log on every append).

- A `SessionLogFold` is the thin per-CLI piece. It carries its own `source_kind`
  and `fidelity`, so one watcher can serve several CLIs at once. `Append` folds
  accumulate across `push` calls (keeping a partial-line buffer); `Snapshot` folds
  parse the whole (small) file each change.
- A `SessionLogSource` recognizes a CLI's files (`matches`) and builds a fold
  (`new_fold`). `CompositeLogSource` composes several, so a single watcher (one
  thread, one control) serves every file-transport CLI:
  [`CodexLogSource`](../../packages/reverie-core/src/codex_rollout.rs) (rollout,
  Append) and [`CortexStateSource`](../../packages/reverie-core/src/cortex_state.rs)
  (`activity/state.json`, Snapshot).

The launch path registers a session's watch file shortly after launch, scoped
to sessions Reverie owns. It does not register inactive historical files at boot,
because replaying a dead process's last record would falsely revive its status. `watch_path_for_ref` derives the file per CLI:
Codex's native ref points straight at the rollout; Cortex's points at `meta.json`,
so the engine watches the sibling `activity/state.json`.

## The correlator

[`correlate(app, update)`](../../apps/desktop/src-tauri/src/correlator.rs) is the
single consumer of `ActivityUpdate`. It:

- serializes reduction, persistence, and publication across source threads.
- binds `SessionKey` to one session through
  [`ActivityPersistence`](../../packages/reverie-core/src/activity_persistence.rs),
  which owns native-id capture, stale-update rejection, and timeline transitions.
- publishes only the accepted, persisted snapshot. Rejected, unbound, and
  duplicate updates emit no event and schedule no title or re-entry summary.
- emits `session_record_changed` when native identity is captured or changed.
- applies Codex turn ordering through
  [`ActivityReconciler`](../../packages/reverie-core/src/activity_reconciler.rs).
  It tracks source cursors and retired turn ids. Delayed activity from an old
  turn cannot replace current work, and a completed turn cannot be reopened by
  ordinary trailing log records. Explicit goal continuation remains active until
  a terminal goal update.

The launch path publishes an `idle` baseline before spawning a resumed CLI and
resets Codex reduction at that boundary. Records older than the launch cannot
replay as live work. The existing timeline is preserved. Claude and Codex
`SessionStart` also mean idle, except a compaction event, which leaves the turn
as it was and does not rebind identity.

The frontend store applies activity and its timeline atomically. Rejecting a
stale event also rejects its timeline, so status and dashboard ordering agree.

## CLI signals verified in October 2026

Verified against Claude Code 2.1.296 and Codex CLI 0.162.1.

Claude:

- `SessionStart` uses a bounded command hook that forwards stdin to the local
  HTTP receiver. HTTP hooks are unsupported for this event. Other subscribed
  events use HTTP hooks. User settings and credential homes remain untouched.
- `UserPromptSubmit` starts work, `Stop` certifies a completed turn, and
  `PermissionRequest`, asking tools, and `Elicitation` identify blocked states.
- `StopFailure` reads `error` and `error_details`. Interrupted tool failures go
  idle. Subagent and unknown hook events do not reopen the parent conversation.
- A capability-checked `claude agents --json` poll runs every three seconds while
  Reverie owns running Claude sessions. It matches exact native ids, preserves
  hook detail when status agrees, and cannot overwrite a hook received during
  the query. Missing sessions, unknown values, and command failures change no
  state. Queries have time/output bounds and retry backoff.
- Claude reports `busy` while any background task runs, even at the prompt. That
  includes the [inbox listener](inter-agent-connections.md#how-automatic-delivery-works)
  Reverie attaches for the life of a session, so `busy` alone proves nothing. It
  counts only when hooks show a live turn, or when the last `Stop` listed a
  background task other than the listener. Otherwise the poll reads it as `idle`.
  Each task wakes Claude when it ends, so another `Stop` follows with a current
  list. Verified against Claude Code 2.1.357.
- `/compact` at the prompt sends no `Stop`. Its `SessionStart` changes no state,
  so a resting session stays at rest and a live turn stays live.
- Interactive `idle` does not distinguish an interrupted turn from a completed
  one. Recovery therefore reports neutral idle; only `Stop` creates a new review
  result. Repeated idle notifications preserve an existing completion timestamp.

Codex:

- `UserPromptSubmit` starts a turn. Either the `agent-turn-complete` notification
  or rollout `task_complete` can finish an ordinary turn. Completion no longer
  depends on notification delivery. `Stop` remains a continuation gate and is
  ignored as a completion signal.
- `turn_aborted` ends activity without claiming a review result. Active goals
  survive intermediate task completions. Rollout turn start/end timestamps are
  stable, and `request_user_input` remains distinct from a permission request.
- Existing injected hooks and their trusted hash were verified with the installed
  CLI. The shared app-server daemon reported these independently launched PTY
  sessions as `notLoaded`, so its status is not used as evidence that they are idle.

Primary references: [Claude hooks](https://code.claude.com/docs/en/hooks),
[Claude session status](https://code.claude.com/docs/en/agent-view#list-sessions-as-json),
[Codex hooks](https://learn.chatgpt.com/docs/hooks), and
[Codex app server](https://learn.chatgpt.com/docs/app-server).

## How to add a new CLI

1. **What transport does it expose?**
   - It can POST lifecycle events → **push**. Add a route/translation in
     `hook_server` that emits `ActivityUpdate::State { key: Reverie(id), .. }`.
     Bind a per-session token at launch.
   - It writes a session file → **file-watch**. Continue to step 2.
   - It only has an API to poll, or only terminal output → **poll** / **in-band**.
     Model polling on `claude_activity`, with capability checks, bounded queries,
     exact identity matching, and timestamps captured before each query.
     Either transport emits `ActivityUpdate` into `correlate`.
2. **Is the file a snapshot or an append-log?**
   - Snapshot (the file is the current state) → a `Snapshot` `SessionLogFold` that
     parses the whole file (model on `CortexStateFold`).
   - Append-log (a growing transcript) → an `Append` `SessionLogFold` that folds
     new records and keeps a partial-line buffer (model on `CodexRolloutFold`).
   Add a `SessionLogSource` for it and include it in the `CompositeLogSource` in
   `main.rs`. Register its watch file via `watch_path_for_ref` + the launch poll.
3. **How does an update bind to a Reverie session?**
   - The source knows the Reverie session (a token) → `SessionKey::Reverie`.
   - The source only knows the CLI's id → `SessionKey::Native`; make sure the
     adapter's `discover_native_session` captures the native ref so the launch
     poll can attach it.
4. **What fidelity is the signal?** Authoritative snapshot or hook → `Definitive`.
   Folded from non-transition records → `Inferred`. Parsed from terminal output →
   `Coarse`. This only matters once a session has more than one source.

That is the whole surface. Nothing in the spine changes.

## Implemented: Codex dual-source reconciliation

Codex's definitive lifecycle signal is built. Per-session Codex hooks are injected
as `-c` SessionFlags overrides (the highest-precedence layer, additive to the
user's own config, with a pre-seeded `trusted_hash` so they fire Trusted with no
bypass flag), POSTing `Definitive` edges to the hook server alongside the rollout
watcher. The reconciler in the correlator merges the two sources turn-by-turn, so
a `Definitive` approval signal wins over the `Inferred` log-tail. See
[`codex_hooks.rs`](../../packages/reverie-core/src/codex_hooks.rs) and
[`activity_reconciler.rs`](../../packages/reverie-core/src/activity_reconciler.rs).

## Deferred (designed for, not built)

- **In-band transport.** Its constraints are already satisfied:
  `ActivityState` tolerates low fidelity, and the correlator merges by fidelity.
  In-band would reuse the existing Ghostty/PTY stream and OSC parsing
  (`derive_session_title` already reads OSC titles from it).
