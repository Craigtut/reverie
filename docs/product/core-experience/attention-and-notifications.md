# Attention and notifications

> Part of the [core experience](README.md). Serves the triage job: pull the user in only where they are actually needed.

## Problem

A CLI's lifecycle only surfaces the asks it models: a permission gate, Claude's question picker. An agent deep in a long autonomous run that wants a decision, a review or an answer has no such gate. It asks inline, keeps going or ends its turn, and the question scrolls away among everything else. With several agents running, the user finds it late or not at all.

Separately, every "needs you" signal Reverie has lives inside the window. If the user is in another app, nothing reaches them.

## Two pieces

**The wave.** Agents get an `attention` tool on the Reverie bridge (the `reverie-bridge` MCP server every Claude, Codex and Cortex session already has). Calling it with one short line ("Should the held-out split be by user or by date?") raises a flag on the agent's own session. It does not pause the agent. The tool description and server guidance tell the agent to stop and wait at the prompt afterwards, or continue only with work that does not depend on the answer.

**Notifications.** A system notification when a session needs the user and the Reverie window is not focused. Clicking it brings Reverie forward on that session.

## How a wave reads

- The session derives into the `blocked` state (amber), even while the agent is still working. It joins Needs your input on Home, the Now list and the rollup counts like any other blocking ask. The agent's message is the session's status line.
- An amber banner floats over the terminal: "Claude Code needs you", the message, and Dismiss. A permission request banner wins if both are present; it is the more urgent thing to answer.
- It stands until a turn starts after it (the user replied), the user dismisses it, the user marks the session "Done for now", or the agent withdraws it (`clear: true`). Viewing the session does not clear it: reading is not answering.
- A new wave replaces the old one. There is one per session.

## What notifies

| Kind | Default | Fires when |
| --- | --- | --- |
| An agent calls for you | On | The agent raises attention |
| Permission requests | On | A session enters `awaiting_permission`, or a different request replaces the current one |
| Questions and plan approvals | On | A session enters `awaiting_response` |
| Errors | On | An unrecoverable error appears |
| Finished turns | Off | A working turn comes to rest |

Rules shared by all kinds:

- Notify on entering a state, never on dwelling in it.
- Never for a stale snapshot (older than two minutes). The activity spine replays persisted state at boot and after CLI restarts.
- Not while the Reverie window has focus. The in-app state already says it.
- The same kind for the same session is not repeated within 20 seconds.
- One notification per session in the OS tray. A newer one replaces it; viewing the session or dismissing its wave withdraws it.

The Notifications tab in Settings has a master switch, one toggle per kind, a sound toggle and **Send a test notification** (which also triggers the macOS permission prompt).

## Architecture

```
agent ──attention tool──▶ reverie-bridge ──IPC──▶ bridge_server ──▶ AttentionHandler (desktop)
                                                                     │ persist SessionAttention
                                                                     │ emit session_record_changed
CLI hooks / rollouts ──▶ correlator (activity spine) ──┐             ▼
                                                       └──▶ notifications::on_activity / on_attention
                                                                     │ notice::policy decides
                                                                     ▼
                                                               NoticeRouter (prefs, cooldown)
                                                                     │
                                                    ┌────────────────┼──────────────────┐
                                                    ▼                ▼                  ▼
                                              DesktopSink      (future) PushSink   (future) PeerSink
                                         macOS / Windows OS     APNs / FCM relay   paired device link
```

| Owner | Responsibility |
| --- | --- |
| `reverie-core::attention` | `SessionAttention` (message + `raisedAt`), validation, `is_pending`, the `AttentionCall` parse, the `AttentionHandler` trait |
| `reverie-core::notice` | `NoticeKind`, `Notice` composition, `NoticePreferences`, `policy::activity_notice`, the `NoticeSink` trait and `NoticeRouter` |
| `reverie-core::bridge_server` | Routes `session.attention` for the authenticated caller. An agent can only wave on its own session |
| `apps/desktop/src-tauri/src/attention.rs` | The desktop `AttentionHandler` and the dismiss command |
| `apps/desktop/src-tauri/src/notifications/` | Router install, notice composition from workspace records, focus tracking, click routing, the OS sinks |
| `apps/desktop/web/domain/activity.ts` | `pendingAttention` and its place in `deriveSessionState` |

Storage: `sessions.attention_json` and `workspace.notice_preferences_json` (migration v35 to v36). The attention record is stored verbatim; whether it still stands is derived on read against the state timeline, the same pattern as the follow-up flag.

### Platform delivery

- **macOS, bundled app**: `UNUserNotificationCenter`. The request identifier is the session's thread id, so a newer notice replaces the old one and a click maps back to the session through the center's delegate. Authorization is requested lazily on the first notice.
- **macOS, dev binary** (`npm run dev`): `UNUserNotificationCenter` throws outside an `.app`, and that exception would abort through tao. The sink detects a missing bundle and falls back to `osascript display notification`. Same text, attributed to Script Editor, no click routing. Use a bundled build to test the full path.
- **Windows**: a WinRT toast through `tauri-winrt-notification`, attributed to the AppUserModelID the NSIS installer registers (the bundle identifier; a `cargo run` binary borrows PowerShell's). Clicking a toast fires its `Activated` event in the running Reverie process, which opens the session the same way the macOS delegate does. Reverie registers no COM activator, so a toast clicked from the notification center after Reverie restarted only restores the window. Delivered toasts are not withdrawn.

## Mobile push, later

Mobile is one more `NoticeSink` on the same router. Policy, preferences and composition do not move. What it still needs:

- **A delivery path.** While a paired phone is connected over the device link, the desktop can send the notice in-band and the app shows a local notification: no push infrastructure needed. Background delivery needs APNs/FCM, which means a relay service that holds provider credentials and device tokens. That is a deliberate exception to local-first and needs its own decision.
- **Presence across devices.** The desktop sink stays quiet while its window has focus. A push sink should also stay quiet then, so presence needs to become a router-level input instead of a sink-local check.
- **The projection.** The peer `Session` record does not carry `attention` yet. It uses `deny_unknown_fields`, so adding the field must wait for the wire's version handling rather than break older viewers.
- **Per-device preferences**, if the user wants the phone louder or quieter than the desktop.

## Not built

- Badge counts on the Dock or taskbar.
- Notification actions (Approve / Deny from the banner itself).
- Withdrawing delivered Windows toasts, and click-to-session for toasts that outlive a Reverie restart (needs a COM activator).
