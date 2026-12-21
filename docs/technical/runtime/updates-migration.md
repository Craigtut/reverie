# Desktop lifecycle, updates and migration

[Decision record](README.md) · [Recovery algorithm](session-host.md) · [Current packaging](../packaging-and-distribution.md)

## Separate the user's intent from the exit event

The [main window handler](../../../apps/desktop/src-tauri/src/main.rs) hides the window when the menu bar icon is available. The [native macOS handler](../../../apps/desktop/src-tauri/native/reverie_quit.m) intercepts AppKit termination before the process exits. Tauri can otherwise report only the final exit, too late to distinguish Quit from a crash.

The [lifecycle controller](../../../apps/desktop/src-tauri/src/lifecycle.rs) gives each Quit request an ID. [useAppQuit](../../../apps/desktop/web/hooks/useAppQuit.ts) acknowledges it and asks about busy work. After 1.5 seconds without acknowledgement the native handler takes over. A stale confirmation cannot authorize a later quit. Once confirmed, Rust records intent, prevents new launches, stops local agents and verifies the result before installing any staged update. An interrupted quit leaves evidence for the next audit. An unexpected exit alone leaves hosts running.

The table includes future behavior for remote peers and Windows.

| Event | Action | What must survive |
| --- | --- | --- |
| Close main window | Prevent quit, save local navigation, release foreground lease and rendering demand, hide window. Optionally destroy WebView after measuring. | Runtime, activity, agent connections, remote availability, pending work and tray. |
| Reopen or second app invocation | Activate existing owner, restore window, refresh snapshot and bind current stream. | Same run and database writer. |
| Close dispatch popup | Preserve its current dismiss behavior. | Main application unaffected. |
| Quit menu, Cmd-Q or tray Exit | Confirm busy local work with native fallback. Freeze launches, persist quit batch, stop and verify local hosts, end peers and release assertions. | No owned live trees. Remote owners remain running. |
| Quit with staged install | Same verified stop first, then install. Honor stay-quit semantics where supported. | Quit intent must never become update-preserve. |
| Relaunch to update | Check compatibility, record preserve intent, detach, install and restart. | All compatible live runs, including waiting approvals. |
| Process crash or force quit | No unconditional kill. Follow [boot reconciliation](session-host.md) at next owner startup. | Hosts and exit evidence. |
| OS logout, reboot, container removal | Best-effort bounded cleanup and native resume next time. | Durable mappings, subject to durable storage. No live-process guarantee. |

Use one transition at a time. A window close cannot change a pending quit or installation. A cancel before committing quit restores normal operation. A partial stop leaves unfinished evidence and a visible retry. Never claim a clean quit by clearing the marker while hosts are unaccounted for. If the user launches again during finalization, finish the old batch before accepting new work. Scope every replay to its original RunKeys.

On macOS, show a menu bar item while running, hide the Dock icon when windowless and restore normal activation when showing a window. Windows uses the notification area. Offer Show Reverie, local working and attention counts, update status and Quit. If tray creation fails, keep a reachable way to reopen the app. Test task switching, second launch, menu focus, notification area restart and closing the final window with no WebView listener. Use [Tauri's tray API](https://v2.tauri.app/learn/system-tray/) and the installed [macOS Dock visibility API](https://docs.rs/tauri/2.12.7/src/tauri/app.rs.html). Respect [design guidance](../../design-vision.md) and keep frontend text in Typography.

## One release, compatible in-flight hosts

The product version continues to move in lockstep through [set-version.mjs](../../../scripts/set-version.mjs). Ship the host, messaging bridge and required forwarders in the same application package. The Mac release workflow signs and notarizes it. Windows uses an installer without Authenticode and a detached Tauri signature for the update. Add no host release feed or user-facing selector. Maintain three compatibility checks separately.

1. **Local host contract.** New runtime must authenticate, inspect, attach, resolve pending work and stop all surviving host versions. A compatible command protocol alone is insufficient if hook payloads or frame encoding changed.
2. **Installation files.** A previously launched CLI may invoke a helper after installation. Frozen environment paths, hook settings, dynamic libraries and trust hashes must remain valid. Check [Codex hook generation](../../../packages/reverie-core/src/codex_hooks.rs) and CLI registration paths. Never silently rewrite global CLI configuration at update.
3. **Workspace format.** Only the runtime opens SQLite. No old host writes to a newly migrated workspace. A client on another machine negotiates its own application protocol separately.

The current macOS implementation replaces the bundle directly. Existing hosts stay in memory. The [archive inspector](../../../apps/desktop/src-tauri/src/updates/bundle.rs) checks the verified app identifier, version, executable, three helper binaries and Ghostty library. `ReverieSessionHostProtocol` in Info.plist covers host commands, frames and helper contracts. Bump it together with the host version when any of these changes incompatibly. Today a live install requires exact equality. For an unknown or different value with running local hosts, show a confirmation before stopping them. Cancel leaves the download staged. The [restart decision](../../../apps/desktop/src-tauri/src/updates/restart.rs) binds confirmation to one verified package and the local runs present when the prompt opened. Release the launch lock while the user decides. Recheck the inventory on confirmation and ask again if a new run appeared. After a confirmed stop, verify all exits as for Quit, then install with relaunch enabled and no runs to recover.

The [Rust updater](../../../apps/desktop/src-tauri/src/updates.rs) holds the signed download in memory across WebView reloads. It freezes launches, verifies managed hosts and writes the source version, target version and terminal-to-session mapping to `session-hosts/update.intent` before entering the installer. The [journal](../../../apps/desktop/src-tauri/src/updates/journal.rs) clears only after every expected run has reconnected or its verified exit has committed. Missing records keep their sessions protected across restarts. With older journals lacking the mapping, the owner blocks new launches until the missing IDs resolve. The app warns once about missing records or a version mismatch. It never replays an installation or infers a stop from that file.

Installed Windows builds run hosts from a [private copy of the executable and Ghostty DLL](../../../apps/desktop/src-tauri/src/terminal/host/windows_image.rs) per desktop lifetime. An open marker protects the installation during handoff and while any host runs. A later launch reclaims unused copies only after checking for locks. The [NSIS installer](platforms.md#installed-desktop-and-updates) allows an in-place upgrade with a matching host protocol. It defers if installed files are busy, including helpers. Uninstall, relocation and protocol changes wait for all hosts to exit. [Windows update inspection](../../../apps/desktop/src-tauri/src/updates/windows.rs) checks the signed installer name and protocol.

The in-app updater moves a mapped MCP executable into the private host directory and puts an identical copy back at the CLI path before setup. The running bridge keeps its original file and open pipes. The two moves are separate. If publication fails the updater attempts to restore the old name. An interruption between moves can require running the installer again to restore the helper. The next startup after it exits reclaims that image. A busy hook, a lock that prevents moving the executable or a fresh process opening the replacement can still delay setup. NSIS waits briefly for the old desktop and helpers to release their files. Tauri exits directly after launching NSIS, so the desktop writes the recovery journal first. The installer receives the restart flag only for an explicit relaunch. On the next start the journal reports a failed version change and continues to protect unaccounted runs.

### Rehearse a live upgrade

On Apple Silicon, run [scripts/macos-update.sh](../../../scripts/macos-update.sh) from a clean checkout with the desktop dependencies installed. It builds two debug apps with ad hoc signatures and signs the archive with a temporary updater key. The real updater rejects altered bytes and a mismatched version before replacing a private copy. The test reconnects to the original PID, sends input and checks the terminal reply and installed Codex hook. It skips the feed, WebView, Apple account and production installation. Use two successive [Developer ID builds](../packaging-and-distribution.md#mac-pairing-after-an-update) to check that existing pairings reconnect.

On Windows use the [installer rehearsal](windows-release.md). Both platforms use the same [session exercise](../../../apps/desktop/src-tauri/tests/session_host.rs). The [installed MCP helper](../../../apps/desktop/src-tauri/tests/session_host/bridge.rs) calls `reverie.list_peers` through the session host on both sides of the upgrade. Each call reaches a fresh in-memory connection service. The helper process and its authenticated stream must survive the handoff.

### Target transaction across platforms

1. Verify release signature and platform. Determine the target's supported host range and required helper/format compatibility from authenticated release metadata or inspected verified contents. Existing version strings alone do not establish this. If compatibility is unknown, allow download and defer installation with running hosts.
2. Freeze launches and collect the exact inventory including starting and remote-controlled local runs. Resolve pending starts. Ask every live host for phase, run, build, contract and cursor. Block incompatible or unverified runs. Let the user keep working or explicitly stop named affected sessions. Never downgrade an unknown host into an orphan.
3. Persist an update ID, source and target build, preserved RunKeys and last applied cursors. Flush the writer. Notify peers of reconnect, fence input and detach frame streams. Hosts keep draining PTYs and serving stable agent endpoints. Release app-level OS resources.
4. Call the installer only now. [Tauri's Windows updater](https://v2.tauri.app/plugin/updater/) can terminate the running app as part of installation. The pinned plugin 2.14.1 calls its before-exit hook and can exit from `install_inner`. A post-install JS callback is too late. On macOS use the same ordering even when installation returns.
5. If install fails in-process, rediscover the same hosts, unfreeze after reconciliation and surface the error. If the installer exits or relaunch fails, the next startup reconciles actual installed build and preserved runs. Never interpret an update journal as proof of success or repeat installation in a crash loop.
6. On launch adopt live hosts, consume completed receipts, rehydrate watchers and publish the new snapshot before clearing the journal. A healthy old host stays on its original code. New sessions use the installed build. A second update must account for every surviving generation, not just the previous version.

If a security fix requires retiring an existing host, identify affected sessions and obtain an explicit stop decision before the incompatible install. Do not promise a live binary upgrade of the PTY owner.

## Data migration for existing installations

The channel keeps `workspace-shell.v1.sqlite3` under its existing app data root. [Startup](../../../apps/desktop/src-tauri/src/workspace_startup.rs) checks for legacy ownership and refuses to seed over a missing or empty database when previous workspace evidence exists. It skips scratch cleanup on first open, on the first boot of each version and during unresolved recovery.

[Migration](../../../packages/reverie-persistence/src/upgrade.rs) rejects future schemas. Fresh databases and current v33 workspaces need no backup. Moving from v30 adds the peer operation table and its run index. The v31 to v32 migration preserves existing receipts and permits a completed session edit. Version 33 preserves session receipts, names the target column `subject_id` and adds a topic creation outcome. Both Dev desktops must upgrade before reconnecting. An older binary cannot open the upgraded database. Existing project, topic, session and history rows retain their identifiers. No active grants migrate. Before upgrading an existing older schema, it pins a SQLite snapshot, creates an online backup including committed WAL pages and verifies the standalone copy before publishing `workspace-before-v…-from-v…-….sqlite3` beside the original. Schema changes, the version stamp and comparison against that backup share a transaction. A failed migration rolls back. Recovery from a retained copy is a separate manual decision. Never edit or renumber shipped migrations.

### First transition

The installed legacy app still owns every master PTY. Its updater runs the legacy quit logic. Communicate the one-time stop through release notes or a preparatory build that can show an in-app notice **before** users install. Allow busy work to finish, flush native capture, identify unmapped sessions and use normal shutdown. No promise of recovering an uncaptured conversation. Do not auto-start a fleet of agents after migration.

Treat the two existing machines as independent upgrades. Never send one machine's database, credentials or CLI homes to the other. Keep dev and release storage and helper roots separate. Retain the original application identifier and data locations. Keep General scratch directories and CLI-owned session storage intact.

### Proposed persistence additions

| Store | Key | Purpose |
| --- | --- | --- |
| Installation | Singleton within user/channel root | Random MachineId stable for this installation. Keep an independent root binding to detect a copied database. |
| Run intents | SessionId, TerminalId, unique unresolved session constraint | Desired state, operation ID, phase, compatibility, acknowledgement cursor, exit evidence. No raw tokens. |
| Lifecycle batches | Batch ID plus operation and RunKeys | Stop and update recovery, including incomplete subtree mutations. |
| Command receipts | Principal, operation ID | Durable remote create/mutation deduplication and outcome references. Introduce with remote commands. |
| Saved devices | Peer and pairing IDs | Private roster outside the workspace database. Local private key in OS-protected storage. |

Do not cascade away unresolved stop evidence on graph deletion. Use short transactions to finalize only after verification. Private host endpoints and receipts live outside the workspace schema. Keep identity tied to installation, not a hostname, username, SSH destination or the constant seeded WorkspaceId. If a restored database disagrees with the root, suspend automatic adoption, pairing and cleanup until resolved. A copied workspace on another machine needs a new installation identity and fresh grants. Never inherit authority over the original machine.

### Target procedure including installation identity

1. Acquire exclusive application ownership and inspect the channel, expected file, schema version and available space without mutating data. Reject a future schema or damaged database visibly. Distinguish a genuine first run from a missing file beside existing runtime artifacts. Do not seed a blank replacement over evidence of an existing installation.
2. Before migration, produce a protected consistent backup with the [SQLite online backup API](https://www.sqlite.org/backup.html) or equivalent tested facility. Copying only the main file can omit committed [WAL](https://www.sqlite.org/wal.html) data. Verify backup readability, integrity, schema and relationship counts. If backup fails, leave original data untouched.
3. Capture a local comparison manifest of record counts and stable IDs, ancestor edges, ordering, native refs, custom titles, archive flags, timeline, flags, set-aside, viewed times, re-entry summaries, launch settings, connections, messages, bookmarks, navigation and preferences. Compare sensitive fields locally. Do not log native IDs, paths or contents.
4. Apply append-only changes in a transaction with the schema version stamp. Audit earlier migrations for compatibility with the wrapper. Verify `integrity_check`, `foreign_key_check` and manifest invariants before commit. Keep identity creation idempotent across a DB commit and root marker write. A missing root marker during that transition is a recoverable state, never permission to mint another ID blindly.
5. Run discovery before live normalization. Read legacy `terminal-spawns.json` only through a separate verified legacy recovery path. Never mistake a new host for a legacy orphan. Normalize dead legacy running rows without fabricating exit codes. Preserve native refs and activity history. Reconcile folder bookmarks and General scratch ownership before sweeping anything. No destructive scratch sweep on uncertain migration or first verification boot.
6. Reopen and verify projected data and native resume eligibility. Keep the validated backup through acceptance and provide an explicit recovery path. If the schema transaction failed, roll it back. If post-commit validation fails, block writes and preserve both copies. Restore only while quiescent, with an explicit decision about any newer data and WAL companions. An old executable cannot safely write a newer schema.

### Acceptance evidence

Exercise synthetic fixtures for empty, v33, v32, v31, v30, representative older, archived, duplicated seed IDs, real WAL changes, missing folders, missing native files and invalid future versions. Interrupt backup, schema batch, stamp, root binding, normalization and first reopen. Run each fixture twice. Assert no duplicate General topic or unintended status transition. Verify legacy history with one deliberately resumable test conversation per adapter. Use protected local copies for actual installation checks, never production data in CI. Do not open a real mapped conversation from a fixture against shared CLI homes.

The migration preserves mappings to native history that still exists. It cannot recreate deleted CLI files, active PTYs from the legacy app or previously evicted scrollback.
