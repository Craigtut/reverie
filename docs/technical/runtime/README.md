# Reverie runtime architecture

Decision record, 2026-12-12. The macOS desktop and native Windows development build run each live terminal in an independent process from the same application. Reverie remembers paired devices and reconnects directly over Iroh. Now mixes work across devices and Projects groups it by computer. Either side can [start and resume sessions, answer pending tool requests](connections.md#current-remote-operations) and [control eligible live terminals](connections.md#live-terminal-control). Agents can [exchange messages across devices](connections.md#cross-device-mcp-messaging) with destination approval. An unsigned [Windows installer upgrade](platforms.md#installed-desktop-and-updates) preserved a live ConPTY session. Installed development builds paired over direct links and controlled live terminals in both directions with disposable CLI stand-ins. Running sessions open directly in the main workspace with the usual tabs and a device label. Paired sessions appear in search and Earlier. Rename, mark for follow-up, set aside and archive use the shared session menus. The owning computer saves these edits. See the [Windows installer rehearsal](windows-release.md) for signing and replacement checks. Verify Mac pairing across Developer ID updates and real CLI accounts on both platforms. Mac and Windows use a shared update feed with Tauri signatures. Windows installers have no Authenticode signature. See [implementation status](implementation.md#current-status) for what works locally and what remains before release. The rest of this design describes the target architecture. It supersedes the WebRTC and account-based remote access proposal.

The [installed trials](device-links-evidence.md#wp5-installed-desktop-trial) cover direct device links. See [device links](device-links.md) for the design, [pre-release checks](device-links-implementation.md#before-release) for open work and [packaging](../packaging-and-distribution.md#test-two-installed-dev-builds) to build a trial.

## The product contract

Reverie is a local-first workspace for organizing and resuming agent work. A user installs one application, sees one version and runs one updater. A window is a view onto that work. Closing a window, updating the app or losing the network should never be interpreted as an instruction to terminate an agent.

The reference experience is to start a task from a Mac in a project on a Windows PC, close the Mac window, update Reverie on the PC while the agent works, then take control from either machine. The Windows CLI, working directory, process identity and live terminal survive the update. If the CLI finished in the meantime, show that result. Never silently launch another copy to simulate continuity.

## What we decided

1. Compose applications from shared Rust libraries. Keep workspace behavior, agent lifecycle, activity interpretation, device capabilities and connection semantics independent of Tauri and React. Retain the React/Panda shell and imperative terminal renderer on desktop.
2. Embed the runtime in the desktop application. The app can run without a window. No separately installed service, second updater, required login item or privileged system daemon.
3. Give each live terminal a small independent session host. It owns the agent process tree, PTY, Ghostty state, bounded in-memory scrollback and the endpoints that must survive an application restart. The runtime supervises hosts and owns workspace writes. Rendering belongs to the viewing device.
4. Ship all components together. Existing hosts may finish on older code while new sessions use the installed release. Keep private protocol compatibility explicit. Users never choose or manage a host version.
5. Each machine owns its workspace, folders, credentials, CLI installation, history and execution policies. Aggregate views across connected machines. No database merge, file synchronization or account service.
6. Deliver Windows as a full desktop peer with both local execution and remote control. Voice is unavailable there initially. Hide unsupported actions. Query capabilities at the point of use.
7. Use the same application operations locally and remotely. Local calls can stay in process. Devices connect directly with Iroh over the local network or Tailscale, as planned in [device links](device-links.md). The first SSH development pairings require a new invitation. No WebRTC, Tailscale Serve, Iroh relay, hosted signaling or hosted lookup. The listener serves only paired device keys. Encryption and key authentication come from Iroh's TLS. Devices pair with an invitation and a matching number.
8. Design for a future headless executable and shared Rust client behavior on mobile. Mobile clients use Tauri v2 with the existing React shell and terminal renderer, Android first. They view and control sessions and never run agents. A small USB accessory can consume a restricted view. No headless distribution or accessory build is required for the first implementation.
9. Preserve both existing installations independently. Prioritize the workspace graph, native session mappings and history. One transition from in-process PTYs requires a clean stop. Do not invent a terminal transcript or attempt to transplant a live legacy PTY.

## Process boundaries

```text
Mac or Windows desktop, one installation
  main process
    native shell and tray             optional window with React and canvas
    shared client                     local views and remote connections
    embedded runtime                  workspace, supervisor, activity, policy
      SQLite                          only the local runtime writes this workspace
      private local IPC
        session host A                PTY, Ghostty, hooks, process tree A
        session host B                PTY, Ghostty, hooks, process tree B

other paired device (desktop or phone)
  direct Iroh connection            LAN or Tailscale, paired keys only
    device link in the main process  no relay binary, no OS login
      same application operations     no direct access to session host IPC
```

The host is an independent OS process even when the runtime is embedded. A headless composition replaces the native shell with a CLI entry point. A mobile composition can omit all code for running local agents. The dependency test is whether a shell-free Rust executable can manage a workspace and host a session without compiling the desktop tree.

## Lifecycle that users can rely on

| Intent or failure | Outcome |
| --- | --- |
| Close last window | Keep the runtime and sessions active. Show the menu bar or notification area icon. Hide the Mac Dock icon while windowless. Reopen without restarting anything. |
| Quit Reverie, including from tray | Confirm active work, persist quit intent, stop and verify every locally owned tree, then exit. Disconnect from remote machines. A staged install on quit retains quit semantics. |
| Update and relaunch | Preflight compatibility, detach, install, reconnect and reconcile. Same live terminals if their hosts remain healthy. |
| UI reload or main process crash | Hosts continue consuming output. Recover inventory and pending interactions before normalizing stale state or launching anything. |
| Link loss or viewing device sleeps | Release control after a bounded grace period. Work continues on the execution machine. |
| Stop, archive or delete | Stop the relevant owned sessions, including descendants. Verify before destructive cleanup. |
| Agent exits, host dies or machine reboots | Reconcile the actual outcome. Use the CLI's native resume when available. A fresh process starts with a fresh terminal. |

A verified detached host is expected during recovery. An unknown process is never a safe kill target. A host that cannot be reached is never evidence that it is safe to create a replacement.

## How to read this plan

This page records product decisions. The implementation documents propose concrete interfaces, ordering and failure behavior for review. Values such as timeouts, queue sizes and compatibility windows are engineering proposals until measured. The existing terminal wire format and workspace identity rules remain in force unless a change is called out explicitly.

| Read | What it establishes |
| --- | --- |
| [Runtime composition](composition.md) | Rust ownership, dependency graph, code extraction map, authority and state. |
| [Session host and recovery](session-host.md) | Launch transaction, local IPC, orphan reconciliation, shutdown and failure tests. |
| [Terminal and activity continuity](terminal-activity.md) | Rebinding a live terminal, hooks, approvals, native identity and agent bridge. |
| [Desktop lifecycle, updates and migration](updates-migration.md) | Tray behavior, installer ordering, compatibility and preserving existing data. |
| [Device links](device-links.md) | Iroh transport, pairing, discovery, the reusable link crate, mobile clients and threat model. |
| [Device links implementation plan](device-links-implementation.md) | Work packages, gates, invariants and required tests for building it. |
| [Devices and remote operations](connections.md) | Capability and permission semantics, remote creation and control, agent messaging. |
| [Platform qualification](platforms.md) | Windows evidence, native probes and dependency tests for future deployments. |
| [Implementation sequence](implementation.md) | Feature milestones, parallel ownership, focused checks and open decisions. |

Build usable features in substantial batches. Use focused unit tests while building and verify the integrated experience at meaningful milestones. The detailed scenarios are a reference for specific risks.

Start implementation with the [first milestone](implementation.md#first-milestone). Review the [open engineering decisions](implementation.md#decisions-to-revisit-with-evidence) before treating proposed defaults as promises. The central test is whether an owner can disappear and return without losing work or losing track of that work.
