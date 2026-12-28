# Changelog

## 0.10.0

You can now dictate into a running session from your computer, phone or tablet. If you pair devices, update each of them to 0.10.0.

### What's new

- Select the microphone and watch your words appear in a live preview. Stop to insert the text, review it, then press Enter to send. Audio stays on the device you speak into.
- Press Command+Shift+M on Apple devices or Ctrl+Shift+M on Windows and Android to start or stop dictation. You can hide the microphone and keep using the shortcut.
- The new speech model downloads automatically on an unmetered connection. In **Voice input** settings you can test your microphone, see download progress or turn off automatic downloads.
- On a phone or tablet, use Enter on the terminal key bar to send a prompt without opening the keyboard.

### Fixes

- On Android, scrolling the terminal or using the key bar keeps the keyboard closed after you dismiss it.

## 0.9.4

Claude Code sessions on a Mac no longer look busy after Claude has finished, and the terminal is easier to use from a phone or tablet.

If you pair devices, update each of them to 0.9.4.

### What's new

- On a phone or tablet, hold a word in the terminal to select it, drag the handles to adjust, then choose Copy. Tap a web address to open it on your device, or hold it to copy the link.
- On a phone or tablet, tap the prompt box in Claude Code, Codex or Cortex Code to open the keyboard.
- When an update can't keep your running agents alive, Reverie offers to stop them and update right away. Choose Cancel to keep working and update later.
- In the desktop sidebar, notices about paired devices and their saved sessions take up less space.

### Fixes

- On a Mac with Agent messaging on, Claude Code sessions stayed marked as working after Claude finished. They now settle as they should. A session that is already stuck clears after its next turn.
- Paired devices reconnect more reliably after one of them sleeps or restarts.
- The plus buttons for adding topics and sessions stay visible on touch devices, including a tablet with a trackpad.
- The Connections panel and connection requests are readable in both light and dark themes.
- Agent terminals keep their colors when you launch Reverie from a shell that turns color off with `NO_COLOR`.

## 0.9.3

Messages between agents reach Claude Code and Codex more reliably, and you can see why a message is still waiting.

Finish active work and quit Reverie before you install this update. Afterward, resume your sessions so they pick up the new messaging behavior.

### What's new

- The Connections panel shows why a message between agents is waiting and whether it was handed to the agent or acknowledged. Agents can check the same details themselves.
- New workspaces open Claude Code, Codex and Cortex Code in fullscreen by default. Existing display preferences don't change.

### Fixes

- On macOS, Claude Code receives messages from other agents on the same computer as soon as it starts, and reconnects if Reverie briefly loses contact. After you interrupt Claude, automatic delivery waits until your next prompt.
- Codex receives messages from other agents whether it is idle or working, without mixing them into your prompts or touching an unsent draft. Automatic delivery works with Codex 0.179.0.
- Pending messages are no longer lost when Reverie reconnects to a running session. Messages held back by the limit of four automatic deliveries in ten minutes get another chance as the window opens up.
- If Reverie can't confirm that a message was handed off, it leaves the message in the inbox instead of starting a duplicate turn.

## 0.9.2

On a phone or tablet, the viewer now shows when it is looking for your computer, connecting or waiting to retry.

If you pair devices, update each of them to 0.9.2.

### What's new

- Browse saved project, topic and session names while a paired computer reconnects. Live sessions open once the computer is back online.
- Choose Take control to move a running terminal to another paired device. The agent keeps running on its original computer.
- Home and Recent look the same on desktop, tablet and phone. Phone lists have larger text and full-width touch targets.
- On Android, Back closes overlays first, then steps back through a project or returns to the previous tab.
- In the desktop sidebar, Projects now comes before Recent, and unseen replies have their own indicator.
- The destination picker starts with projects collapsed. Expand a project to choose a topic or create one.
- In Codex sessions started or resumed from Reverie, Command Center opens as a popup when you ask for it. Codex side conversations are turned off.

### Fixes

- Project and topic arrows stay visible when expanded, so you can see where to click to collapse them.
- On macOS, the menu bar icon adapts to light and dark backgrounds.
- The viewer no longer offers first-time pairing before your saved devices load. When a connection fails, it shows whether Reverie will retry automatically, and you can choose Retry yourself.
- On Android, the QR scanner for pairing a device works in the release app.

## 0.9.1

On macOS, a message from another agent can now wake an idle Claude Code or Codex session.

To use this in an existing conversation, wait for the agent to finish, type `/exit`, then choose Resume in Reverie. If you pair computers, update both to 0.9.1.

### What's new

- On macOS, a new message from another agent can wake an idle Claude Code or Codex session, including one running in Bypass. The woken turn uses tokens and the session's existing permissions, and Reverie allows at most four automatic starts per recipient in ten minutes.
- Settings > Agents has a single Agent messaging switch. Turning it on lets agents on this computer message each other across all projects. Paired devices still need your approval.
- Messaging stays on if you previously allowed the whole workspace without narrower topic rules. Otherwise it starts off, so you can choose whether to allow workspace access.

### Fixes

- Automatic wake works with Codex 0.178.x. Resumed Codex sessions keep their selected approval and sandbox settings.
- Agents can reply using either the sender's ID or the conversation ID, and the reply stays in the original conversation.
- When an older entry in an agent CLI's configuration file blocks messaging, Settings points you to that file.

## 0.9.0

Reverie now runs on Windows x64 as well as Apple Silicon Macs, and you can pair two computers to work with each other's sessions.

Update both computers to 0.9.0 before you pair them.

### What's new

- Pair two computers on a local network or over Tailscale. Compare the six digits and approve the connection on both computers.
- Open a paired computer's sessions next to your local tabs. You can create topics, start or resume sessions and answer pending tool requests. Closing a running remote tab asks before it stops and archives the session on that computer.
- Paired sessions appear in search and Earlier. You can rename them, mark them for follow-up or choose Done for now.
- Get system notifications when an agent needs attention. Choose which requests notify you in Settings.
- Shift-click a local path or linked document in a terminal to open it.
- Install Reverie on Windows with the x64 installer. Windows may warn about an unknown publisher. On both platforms, Reverie verifies the signature of automatic updates.
- Closing the window leaves agents running. After a crash or a compatible update, reopen Reverie to reconnect to the same processes. Quit stops local sessions.
- Each desktop keeps its own list of computers allowed to connect, so restoring a workspace doesn't bring that list along.
- The sidebar has separate Recent and Projects sections. Topics list their newest sessions first.
- New workspaces start with Auto permissions. You can choose a different setting for each session.
- Messages between agents are kept in inboxes, and a message can wake a Codex session. Agents can ask permission to exchange messages across devices.
- The tray lists sessions that need recovery and offers a retry. A damaged record no longer stops healthy sessions from reopening.

### Fixes

- On Windows, status checks and completions no longer open a console window.
- Hiding a remote terminal clears pending input right away, even while the viewer is still waiting for a reply.
- On macOS, the updater rejects an update package with conflicting files or an unexpected app executable before installing it.

## 0.8.0

The top of the sidebar now shows the sessions you're actively working with, so you can see what's working, waiting on you or ready to review without opening the project tree.

### What's new

- Sessions that are working, waiting on you, ready to review or your turn appear above the project tree. Each row shows a small project and topic label, and the section hides when nothing is in play.
- A session you've looked at but haven't replied to stays as your turn instead of going idle. It clears when the agent takes its next turn, when you choose Done for now (from the hover check or the session menu, with Undo), or after three days without a turn.
- An Earlier list holds the past week's your-turn sessions.
- Dormant sessions show how long it has been since their last turn. Topic and project rows show their most recent turn instead of a session count.
- Home has a Your turn rail. Home is now an icon beside search instead of a row.
- Projects start collapsed when Reverie opens. A reload keeps the tree as it was.
- Sessions marked for follow-up use the same ring as your turn, and Done for now clears the flag.

## 0.7.1

### Fixes

- Claude Code sessions started with the sandbox on report their activity to Reverie again. Before, an error appeared after every prompt and tool call.

## 0.7.0

Choose how much each agent can do on its own, and set sandboxing separately.

### What's new

- Choose Ask, Auto or Bypass for Cortex Code, Claude Code and Codex, and set sandboxing separately. Set workspace defaults in Settings or during onboarding, then override either choice for a topic or session.
- Existing YOLO choices carry over as Bypass.
- In Codex, Auto reviews eligible approval requests. Turning the sandbox off removes sandbox escalation requests from that review.
- Settings > Agents has a fullscreen toggle for Cortex Code. With fullscreen off, Cortex Code uses Reverie's terminal scrollback.
- Sandbox overrides for Cortex Code need a Cortex Code build that lists `--sandbox` in `cortex --help`.

### Fixes

- New and resumed Cortex Code sessions in Bypass no longer exit at startup with current Cortex Code builds.

## 0.6.15

### Fixes

- The visible terminal keeps showing live output when you switch to another window. Hidden windows pause updates and catch up when you show them again.

## 0.6.14

### What's new

- If Reverie hits an internal error, it writes the details to `crash.log` in its data folder (`~/Library/Application Support/com.muselab.reverie/`), so a crash leaves a readable cause behind.

### Fixes

- Reverie no longer quits without warning when macOS reports an internal error while handling the mouse or keyboard. This was seen on macOS 27 when the pointer moved over a system control.
- Session status indicators and the background dot field no longer go blank or turn solid black after macOS restarts its graphics process. Reverie also avoids background wake-ups that could trigger those restarts.

## 0.6.13

### Fixes

- Reverie no longer turns black and stops responding after a few minutes when several agents are working at once. Status indicators for working sessions look the same and cost about half as much to draw.
- If the window does stop responding, Reverie restarts it within seconds instead of staying stuck. Your agent sessions keep running throughout.
- A single missed response no longer makes a healthy window look frozen.
- Opening Reverie with a very long-running Codex session no longer keeps a CPU core busy for many minutes.

## 0.6.12

### Fixes

- Opening or resuming a Claude Code or Codex session leaves it idle until work starts, without a false ready-for-review notification.
- Finished Codex turns no longer stay marked active, and active goals show as working between turns.
- Claude Code status recovers from missed interruptions, and approval requests stay separate from questions that need an answer.
- Dashboard status and timeline no longer roll back to an older state or bring back results you already reviewed.

## 0.6.11

### Fixes

- Fullscreen Claude Code and Codex sessions fill the window after you resize it, instead of leaving empty space below. They also redraw cleanly at the new size.
- Claude Code no longer leaves a stale copy of its prompt on screen after a resize.

## 0.6.10

### What's new

- When you change the fullscreen setting for Claude Code or Codex, Reverie offers to restart that CLI's open sessions so the change applies right away. The session you're viewing resumes immediately, the others switch when you next open them, and sessions that are working or waiting on you are left alone.
- Fullscreen sessions use more of the window, with extra rows at the bottom.

### Fixes

- Turning Codex fullscreen off now works for resumed sessions. Before, they came back fullscreen with empty space at the bottom.
- Resumed Codex sessions no longer show as working when they are idle.
- Restarting a session, for example after toggling auto-approve, no longer leaves the new process running with no terminal shown.

## 0.6.9

### What's new

- Settings has a fullscreen toggle for Codex, next to the one for Claude Code. It applies the next time a Codex session starts or resumes.
- Codex sessions now start inline in Reverie's scrollback by default. Codex 0.157 made its fullscreen view the default, so sessions had been switching to it on their own. Turn on the new toggle to keep fullscreen.

### Fixes

- Trackpad scrolling in fullscreen sessions (Claude Code, Codex and other apps that capture the mouse) follows your fingers instead of jumping.
- Rows from another session no longer show through at the bottom of a fullscreen session.

## 0.6.8

### Fixes

- A pending approval notice with a long command no longer pushes the terminal off to one side and leaves most of the session blank.
- The approval notice floats below the session tabs instead of behind them, so the command and the approve and deny buttons stay readable. Its appearance no longer makes the agent redraw its prompt.

## 0.6.7

### Fixes

- Live agent output resumes immediately when Reverie returns to the foreground.

## 0.6.6

### Fixes

- Returning to Reverie after it has been in the background no longer leaves the window black or frozen while it catches up.

## 0.6.5

### Fixes

- Codex sessions move to Ready only after the whole turn finishes, not at an intermediate stop.
- New Codex sessions stay linked to their own conversation instead of sometimes picking up another session or one of its subagents. Sessions first used long after launch also get a name.
- Automatic session titles no longer include spinner characters from agent CLIs.

## 0.6.4

### Fixes

- On macOS 26, Reverie's window corners match the rounding of other windows.

## 0.6.3

### What's new

- Reverie uses a standard macOS window. Its corners match other windows on your Mac, and you can resize it by dragging any edge or corner.

### Fixes

- Reverie uses far less CPU while idle, even in the background with no agents running.
- Resizing the window no longer flashes white. The window's backdrop follows your light or dark theme.

## 0.6.2

### What's new

- Idle sessions on the dashboard show how long ago they were last active.
- Reverie uses less power in the background. On battery, idle background sessions are parked sooner and the background dot animation runs at a lower frame rate. Background work slows down or pauses while Reverie isn't in front.

## 0.6.1

### Fixes

- You can resume a Claude Code session after its project folder was renamed, moved and relinked. Before, the session stalled and dropped back to the launch button.
- If a session can't be resumed because its saved conversation isn't on this computer, Reverie explains why instead of failing quietly.

## 0.6.0

Start an agent from anywhere on your Mac with Dispatch, speak instead of type, and approve agent requests without switching into the terminal.

### What's new

- Press a system-wide shortcut to open Dispatch, a small window over whatever you're doing. Speak or type a task, and Reverie picks a project and topic (or General) and starts an agent there.
- Voice input is transcribed entirely on your Mac (Apple Silicon), and no audio leaves the device. Settings shows setup progress while the speech model downloads and prepares on first use.
- Approve or deny an agent's command or change from Reverie without switching into the terminal (Claude Code and Codex).
- When a session finishes a turn while you're away, Reverie writes a short summary of what the agent did or what it needs. It appears above the session and on the dashboard, and clears when a newer turn finishes.
- Home opens to a dashboard that groups sessions by what they need from you: working, needs attention, ready or idle.
- Flag a resting session for follow-up, and it stays in its own group until you reply.
- Each agent CLI has its own settings, including a fullscreen toggle for Claude Code.
- Sessions start and resume with a retro CRT-style loading sequence.
- Terminal history is cleaner, resizing reflows text more accurately and rendering is steadier. Idle sessions use less overhead.
- Sidebar session icons fade by state and show their brand color only while active.

### Fixes

- Agent cursors stay steady, and a cursor the agent hid no longer flickers back.
- Returning to a session repaints it right away instead of leaving it blank until new output.
- Changing the terminal font size while scrolled back keeps the same history in view.
- Closing the voice popup before recording starts now stops the microphone, so it never keeps listening in the background.
- The dispatch popup always opens on a connected display, even after you unplug an external monitor.

## 0.5.1

After you update, Reverie opens with an empty workspace because the app's macOS identifier changed. Your previous data stays on disk under the old identifier.

### What's new

- Paste an image from the clipboard into a session. Reverie saves it to a temporary file and inserts the path, so you can hand a screenshot to an agent without saving it first.
- When an agent CLI isn't installed, the empty session picker and Settings > Agents show an install command you can copy and a link to its setup instructions.
- Reverie notices when a project folder is renamed, moved or deleted. It flags a missing folder so you can locate it, and on macOS it reconnects a moved folder automatically.
- Sessions remember their scroll position as you switch between them, so you return to where you left off.
- Dashboard session cards have the same right-click menu as sidebar rows.
- A green mark breathes on the sidebar while an agent is working, even when its branch is collapsed. A session that needs your attention takes priority over it.
- A sidebar row's removal options are now a single Archive action.

### Fixes

- Reverie launches again. 0.5.0 failed to open with "reverie-desktop cannot be opened because of a problem."
- High CPU use that could make sessions feel stuck is fixed.
- Sessions you haven't scrolled stay pinned to the newest output, so the cursor and latest lines stay visible.
- Resumed sessions display reliably instead of going blank or missing history.
- The terminal glow covers the whole window on tall or portrait windows.
- Codex session titles and live status work again, and the active Codex goal shows correctly.
- Agents that redraw their interface in place no longer leave blank rows behind.

## 0.4.0

### What's new

- Rename sessions, topics and projects from the sidebar. Double-click a row or choose Rename from its right-click menu. A renamed session keeps its name even when the agent changes its terminal title.
- Right-click a sidebar row to reveal a session's or project's folder in Finder.
- Drag the edge of the sidebar to resize it. Reverie remembers the width.
- Archive a session from the sidebar.
- New topic and new session controls appear as a "+" when you hover over a row.

### Fixes

- Sessions you've already viewed no longer reappear in Ready for you after you reopen Reverie.
- A session that crashed no longer shows as running after you reopen Reverie.
- A session no longer gets stuck in an old state when its agent CLI restarts mid-turn.
- Resumed sessions no longer flicker on launch, and new sessions start at the right size without a burst of resizes.
- Codex session titles come from your first prompt.
- Long project names truncate cleanly next to their Git line counts.

## 0.3.0

### What's new

- Projects that are Git repositories show live status on the dashboard and in the sidebar. Hover over the changes mark to see lines added and removed. Projects don't need to use Git.
- Shift+Enter adds a new line in an agent prompt instead of sending it.
- Reverie keeps your Mac awake while agent sessions are running, so sleep doesn't interrupt long jobs.
- Settings has General, Agents and Archived tabs, plus an About section with the app version, license and a link to the project on GitHub.
- Session status dots are larger and crisper, the tab selector animates, and window corners are closer to native.
- Right-clicking no longer opens the generic web view menu.

### Fixes

- Notifications appear in the bottom-right corner.
- New sessions show "Starting" instead of "Resuming" while they load.

## 0.2.0

### What's new

- Reverie updates itself. Updates download in the background, and you choose when to relaunch. If agents are working, Reverie asks before relaunching. Check for updates yourself or turn automatic checks and downloads on or off in Settings. A downloaded update can also install when you quit.

### Fixes

- The terminal no longer looks stale or misaligned when you return to the window or resize it.
- When an agent CLI starts a new session, resume and status tracking follow the new session.
- Closed a security gap in how Reverie decides which program and folder a session launches with.

## 0.1.0

The first release of Reverie, a local-first desktop workspace for running, organizing and resuming many terminal AI agent sessions at once. It runs on Apple Silicon Macs and is open source under the MIT license.

### What's new

- Organize agent work into projects, topics and sessions. The sidebar keeps your map of work across reloads and relaunches.
- Run many terminal sessions at once, with scrollback that reflows when you resize.
- Launch and resume Claude Code and Codex sessions, and see what each one is doing.
- Archive, restore or permanently delete projects, topics and sessions.
- Agent sessions can find and coordinate with each other.
