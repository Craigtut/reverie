# Changelog

All notable changes to Reverie are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project aims to follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.10.0] - 2026-12-27

If you pair devices, update each of them to 0.10.0. Voice input uses a new on-device model. By default, Reverie downloads it on an unmetered connection (455 MB on Apple devices, 528 MB on Windows and Android).

### Added

- Dictate into a running session on Mac, Windows, iPhone, iPad or Android. Use the microphone or press Command+Shift+M on Apple devices or Ctrl+Shift+M on Windows and Android. Watch the live preview, then stop to paste the text once. Review it before pressing Enter.
- Test dictation in Voice input settings, hide the session microphone or manage the model download. Interrupted downloads can resume.
- The mobile terminal key bar now includes Enter, so you can submit a prompt with the keyboard closed.

### Changed

- Dispatch and session dictation share Cohere Transcribe 2 Nano. Audio and live previews stay on the recording device. Only the final text goes to a paired terminal. Voice requires macOS 14 or later on Apple silicon, iOS or iPadOS 17 or later, Windows x64 or Android arm64.
- Mac CI and release builds use Xcode 26.3 for the Swift speech bridge.
- Publishing a release deploys the website to GitHub Pages at [reverie.superduper.design](https://reverie.superduper.design). Download buttons now link directly to the latest installers.

### Fixed

- On Android, scrolling the terminal or pressing a key on the key bar no longer reopens a keyboard you dismissed. Tap the prompt box or the keyboard button to bring it back.

## [0.9.4] - 2026-12-24

If you pair devices, update each of them to 0.9.4.

### Added

- On a phone or tablet, hold a word in the terminal to select it, drag the handles to adjust the selection, then choose Copy. Tap a web address to open it on the device, or hold it for Open and Copy link.
- On a phone or tablet, tapping the prompt box in Claude Code, Codex or Cortex Code opens the keyboard.

### Changed

- When an update can't keep running agents alive, Reverie offers to stop them and update. Cancel leaves the agents running and the download ready. Previously the update had to wait until you quit.
- Paired device notices and saved workspace rows are more compact in the desktop sidebar.
- Releases also carry the installers under fixed names, `Reverie_aarch64.dmg` and `Reverie_x64-setup.exe`, for direct download links.
- The source for runreverie.com lives in this repository, with user guides and a changelog. Publishing a release deploys the site.

### Fixed

- On macOS, Claude Code sessions settle when Claude finishes. The listener for local messages kept them marked as working.
- Paired devices can reconnect after sleep or a restart. Retries to a sleeping device no longer block its own connection when it returns, and the viewer refreshes as soon as you come back to it.
- The add buttons for projects and topics stay visible on touch devices, including a tablet with a trackpad.
- The Connections panel, session chip and connection request banner follow the light and dark themes.
- Agent terminals keep their colors when Reverie is launched from a shell that sets `NO_COLOR`. A value set for the session still applies.

## [0.9.3] - 2026-12-20

Finish active work and quit Reverie to install this update. Resume your sessions afterward to pick up the new messaging behavior.

### Fixed

- On macOS, Claude Code listens for local messages from startup and reconnects if Reverie briefly loses contact. After you interrupt Claude, automatic delivery stays paused until your next prompt.
- Codex receives local messages as tool output in an idle or active conversation. This keeps peer messages separate from your prompts and preserves unsent drafts. Automatic delivery also works with Codex 0.179.0.
- Pending messages survive a reconnect to the same running session. When the limit of four automatic deliveries in ten minutes is reached, queued messages get another chance as the window opens. If a handoff cannot be confirmed, Reverie leaves it in the inbox and avoids starting a duplicate turn.

### Added

- The Connections panel and the agent’s `status` tool show why a local message is waiting and distinguish a handoff from an acknowledgement.

### Changed

- New workspaces use fullscreen by default for Claude Code, Codex and Cortex Code. Existing display preferences are preserved.

## [0.9.2] - 2026-12-17

Update both ends of a device link to 0.9.2. On a phone or tablet, the viewer now shows when it is looking for your computer, connecting or waiting to retry.

### Added

- Browse saved project, topic and session names while a paired computer reconnects. Open a live session once the computer is online.
- Choose Take control to move a running terminal to another paired device. The agent keeps running on its original computer.

### Changed

- Home and Recent use the same session views across desktop, tablet and phone. Phone lists have larger text and full-width touch targets.
- Android Back closes overlays before walking back through a project or returning to a previous tab.
- Projects comes before Recent in the desktop sidebar. Unseen replies have a distinct indicator.
- The destination picker starts with projects collapsed. Expand a project to choose a topic or create one.
- When you start or resume Codex in Reverie, Command Center opens as a popup when requested. Codex side conversations are disabled.

### Fixed

- Project and topic arrows stay visible when expanded, so you can see where to click to collapse them.
- The macOS menu bar icon adapts to light and dark backgrounds.
- The viewer waits for saved devices to load before offering first-time pairing. If a connection fails, you can see whether Reverie will retry automatically and choose Retry yourself.
- Android development builds install alongside the release app. The release build preserves the QR scanner components needed to pair a device.

## [0.9.1] - 2026-12-17

To use the new messaging behavior in an existing conversation, wait for the agent to finish, type `/exit`, then choose Resume in Reverie. If you pair computers, update both to 0.9.1.

### Fixed

- On macOS, a new local message can wake an idle Claude Code or Codex session, including one running in Bypass. This uses tokens and the session's existing permissions. Reverie limits automatic starts to four per recipient in ten minutes.
- Codex 0.178.x now supports automatic wake. Resumed Codex sessions keep their selected approval and sandbox settings.
- Agents can reply using the sender's ID or the conversation ID. Reverie keeps the reply in the original conversation.
- Settings now points to the CLI configuration file when an older bridge entry blocks messaging.

### Changed

- Settings → Agents now has one Agent messaging switch. Turning it on lets agents communicate across all projects on this computer. Paired devices still require approval.
- Messaging stays on if you previously allowed the whole workspace without narrower topic rules. Otherwise it starts off so you can choose whether to allow workspace access.

## [0.9.0] - 2026-12-14

Reverie now runs on Apple Silicon Macs and Windows x64. Upgrade both computers to 0.9.0 before pairing. If you paired devices using a development build or the first 0.9.0 draft, remove the old pairing on any device that still lists it and create a new invitation.

### Added

- Pair two computers on a local network or Tailscale. Compare the six digits and approve the connection on both computers.
- Open a paired computer's sessions alongside local tabs. Create topics, start or resume sessions, and answer pending tool requests. Closing a running remote tab asks before stopping and archiving the session on its computer.
- Find paired sessions in search and Earlier. Rename them, mark them for follow-up or choose Done for now.
- Get system notifications when an agent needs attention. Choose which requests to hear about in Settings.
- Shift-click a local path or linked document in a terminal to open it.
- Install Reverie on Windows with the x64 installer. Windows may show an unknown publisher warning. Reverie verifies the signature on automatic updates on both platforms.

### Changed

- Restoring a workspace no longer restores the list of computers allowed to connect. Each desktop keeps that list separately.
- Closing a window leaves agents running. Reopen Reverie after a crash or compatible update to reconnect to the same processes. Quit stops local sessions.
- The sidebar separates Recent and Projects. Topics show their newest sessions first.
- New workspaces start with Auto permissions. You can override the default for each session.
- Agent messages persist in inboxes, and a message can wake a Codex session. Agents can request permission to exchange messages across devices.
- The tray shows sessions that need recovery and offers a retry. A damaged host record no longer prevents healthy sessions from reopening.

### Fixed

- Windows status checks and completions no longer open a console window.
- Hiding a remote terminal clears pending input immediately, even if the viewer is still waiting for a reply.
- The Mac updater rejects packages with conflicting files or an unexpected desktop executable before installation.

## [0.8.0] - 2026-12-11

### Added
- The sidebar shows the sessions you are actively working with at the top, above
  the project tree: anything working, waiting on you, ready to review, or still
  your turn. Rows keep the tree's order and a small project / topic label, and
  the section hides itself when nothing is in play.
- A "your turn" state: a session you have looked at but not yet replied to stays
  in play instead of dropping to idle. It leaves when the agent takes its next
  turn, when you choose "Done for now" (hover check or session menu, with Undo),
  or after three days without a turn. An Earlier list holds the past week's.
- Dormant sessions in the tree show how long since their last turn, and topic
  and project rows show their freshest turn in place of the session count.
- Home has a "Your turn" rail.

### Changed
- Home is an icon beside search instead of a row.
- Projects start collapsed when the app opens. A reload keeps the tree as it was.
- A session marked for follow-up shows the same ring as "your turn", and
  "Done for now" clears the flag.

## [0.7.1] - 2026-12-11

### Fixed
- Claude Code sessions launched with the sandbox on report their activity to
  Reverie again. Claude's sandbox blocked Reverie's local hook server, so every
  hook failed with HTTP 403 and the error showed up after each prompt and tool
  call.

## [0.7.0] - 2026-12-06

### Added
- Choose Ask, Auto, or Bypass for Cortex Code, Claude Code, and Codex, and set
  sandboxing separately. Set workspace defaults in Settings or onboarding and
  override either choice for a topic or session.
- Cortex Code has a fullscreen rendering toggle in Settings → Agents. With
  fullscreen off, Cortex uses Reverie's terminal scrollback.

### Changed
- Existing YOLO choices carry over as Bypass. Codex Auto reviews eligible
  approval requests. Disabling the sandbox removes sandbox escalation requests
  from that review.
- Cortex sandbox overrides require an interactive Cortex build that lists
  `--sandbox` in `cortex --help`.

### Fixed
- New and resumed Cortex sessions use `--permission-mode bypass` when Bypass is
  selected. The previous `--yolo` flag caused current Cortex builds to exit at
  startup.

## [0.6.15] - 2026-12-05

### Fixed
- The visible terminal keeps showing live output when you switch to another
  window. Hidden windows pause updates and catch up when shown again.

## [0.6.14] - 2026-11-23

### Added
- If Reverie ever hits an internal error, it now writes the details to
  `crash.log` in its data folder
  (`~/Library/Application Support/com.muselab.reverie/`), so a crash leaves a
  readable cause behind.

### Fixed
- Reverie no longer quits without warning when macOS raises an internal error
  while handling the mouse or keyboard (seen on macOS 27 when the pointer moved
  over a system UI element). Other Mac apps log that error and carry on, but
  Reverie's windowing layer turned it into a crash. Updating to Tauri 2.12 lets
  macOS handle it the same way it does for every other app.
- Session status indicators and the background dot field no longer go blank or
  turn solid black after macOS restarts WebKit's graphics process. Reverie now
  notices the restart and repaints them.
- The hidden Dispatch popup no longer wakes up every time the main window gains
  or loses focus. Those background wake-ups could make WebKit restart its
  graphics process.

## [0.6.13] - 2026-10-19

### Fixed
- Reverie no longer turns black and stops responding after a few minutes when
  several agents are working at once. Each working session's status indicator
  made WebKit copy a fresh image on every frame, and with a few agents busy that
  overloaded the window's renderer. The indicators now draw directly, with the
  same look at about half the cost.
- If the window does stop responding, Reverie now checks why, records what it
  found, and restarts the window's web process within seconds. Before, it
  reloaded the page into the same stuck process, which never recovered. Your
  agent sessions keep running throughout.
- The window's liveness check no longer goes quiet for good when a single
  response is lost, which could make a healthy window look frozen.
- Opening Reverie with a very long-running Codex session no longer keeps a CPU
  core busy for many minutes. Reading a large Codex transcript now takes time in
  proportion to its size.

## [0.6.12] - 2026-10-10

### Fixed
- Opening or resuming Claude Code and Codex sessions now leaves them idle until
  work starts, without creating a false ready-for-review notification.
- Completed Codex turns no longer remain marked active when a completion
  notification is missed. Delayed events from older turns cannot overwrite the
  current turn, and active goals continue to show as working between turns.
- Claude Code startup hooks now use a supported transport. Session status checks
  recover missed interruptions, and approval requests remain distinct from
  questions that need an answer.
- Dashboard status and timeline updates now match the accepted, saved activity
  state. Stale events cannot roll back the display or resurface reviewed results.

## [0.6.11] - 2026-10-08

### Fixed
- Fullscreen Claude Code and Codex sessions now fill the window after you resize
  it. A session started before the window was enlarged kept its original height
  and left empty space below, because the terminal never measured the taller
  window.
- A fullscreen app redraws cleanly after a resize. Reverie told the app about the
  new size before its own terminal had grown, so the redraw could be squashed
  into the old size.
- Claude Code no longer leaves a stale copy of its prompt on screen after a
  resize. A safeguard against resize flicker could restore rows Claude had just
  cleared; it now refreshes the screen once the resize settles.

## [0.6.10] - 2026-09-30

### Added
- Changing the fullscreen rendering setting for Claude Code or Codex now offers
  to restart that CLI's open sessions so the change applies right away. The
  session you are viewing resumes immediately in the new view; the others switch
  the next time you open them. Sessions that are working or waiting on you are
  left alone.

### Changed
- Fullscreen agent sessions use more of the window. The scroll padding and fade
  at the bottom of the terminal only help inline sessions, so a fullscreen app
  now gets that space as extra rows.

### Fixed
- Turning Codex fullscreen off now works for resumed sessions. Codex ignored the
  setting on resume and came back fullscreen, leaving empty space at the bottom
  of the terminal.
- Resumed Codex sessions no longer show as working when they are idle. A session
  whose last turn had finished read as working again every time it resumed.
- Restarting a session (for example after toggling auto-approve) no longer loses
  track of the new process, which could leave it running with no terminal shown.

## [0.6.9] - 2026-09-29

### Added
- A fullscreen rendering toggle for Codex in Settings, next to the existing one
  for Claude Code. When on, Codex runs its own fullscreen transcript view; when
  off, Codex stays inline in Reverie's scrollback. It applies the next time a
  Codex session starts, including resumed ones.

### Changed
- Codex sessions now start inline by default. Codex 0.157 made its fullscreen
  view the default, so Codex sessions had been switching to it on their own. Turn
  on the new toggle to keep the fullscreen view.

### Fixed
- Scrolling in fullscreen agent sessions (Claude Code and Codex fullscreen, and
  other apps that capture the mouse) is no longer jumpy on a trackpad. Reverie
  now scrolls by how far you move instead of sending a full scroll step for
  every tiny trackpad event, and matches each CLI's step size so the content
  follows your fingers.
- Rows from another session no longer show through at the bottom of a
  fullscreen session such as Codex. Leftover pixels below the fullscreen app's
  grid are now cleared when it paints.

## [0.6.8] - 2026-09-02

### Fixed
- A pending approval notice no longer pushes the terminal off to one side of the
  window. A long command in the notice stretched the terminal's measured width,
  which parked the live grid past the right edge and left most of the session
  blank until the notice cleared.
- The approval notice now floats below the session tabs instead of sitting behind
  them, so the command it is asking about and the approve and deny buttons stay
  readable. It also no longer resizes the terminal as it appears, which had made
  the agent redraw the prompt it had just asked.

## [0.6.7] - 2026-08-25

### Fixed
- Live agent output now resumes immediately when Reverie returns to the foreground.
  Recovery frames can no longer be discarded by a focus timing race or a second
  burst of terminal output, and the current terminal explicitly repaints on return.

## [0.6.6] - 2026-08-25

### Fixed
- Returning to Reverie after it has been in the background no longer leaves the
  window black or frozen while queued terminal frames catch up. Reverie pauses
  frame delivery while away and resumes from a fresh view of the current terminal.
- WebView recovery now waits for an immediate focus heartbeat before reloading the
  interface. A bounded, content-free lifecycle log records recovery decisions for
  future production diagnosis.

## [0.6.5] - 2026-08-23

### Fixed
- Codex sessions now move to Ready only after Codex reports that the full agent
  turn completed. Intermediate stop events no longer make an active session look
  finished.
- New Codex sessions stay paired with the exact conversation reported by their
  launch hook. Reverie no longer guesses from the newest rollout in a project,
  which could bind another session or one of its subagents. Sessions first used
  long after launch also recover their rollout path and generate a name.
- Automatic session titles no longer retain spinner glyphs emitted by agent CLIs.

## [0.6.4] - 2026-07-27

### Fixed
- Reverie's window corners now match the rounding macOS 26 uses for its own
  windows. Release builds were compiled against an older macOS SDK, which made
  macOS fall back to the older, squarer corners even though the window itself was
  already set up correctly.

## [0.6.3] - 2026-07-27

### Changed
- Reverie's window is a standard macOS window now. Its corners match the rounding of
  other windows on your Mac, and it can be resized by dragging any edge or corner,
  which previously barely worked.

### Fixed
- Reverie uses far less CPU while idle. The small liveness marks in the sidebar and on
  the dashboard were forcing their rows to redraw sixty times a second, even with
  Reverie in the background and no agents running.
- Dragging the window to resize it no longer flashes white before the contents catch
  up. The window's backdrop now follows your light or dark theme.

## [0.6.2] - 2026-07-09

### Added
- Idle sessions on the dashboard now show how long ago they were last active, as a
  small age label on the row.

### Changed
- Reverie uses less power in the background. When your Mac is on battery, idle
  background sessions are parked sooner, the ambient dot field animates at a lower
  frame rate, and background work such as the folder-change watcher and the webview
  heartbeat slows down or pauses while Reverie is not in the foreground.

## [0.6.1] - 2026-07-02

### Fixed
- Resuming a Claude session after its project folder was renamed, moved, and relinked.
  Reverie now brings the saved conversation along to the folder's new location, so the
  session resumes instead of stalling and dropping back to the launch button. When a
  session genuinely cannot be resumed (its saved conversation is not on this machine),
  Reverie now explains why instead of failing quietly.

## [0.6.0] - 2026-06-30

### Added
- Dispatch, a global quick-launch popup. A system-wide shortcut opens a small,
  always-on-top capture window over whatever you are doing. Speak or type a task and
  Reverie classifies where it belongs (a project and topic, or General) and launches an
  agent there.
- On-device voice input. Speak instead of type. Speech is transcribed entirely on your
  Mac (Apple Silicon) and no audio leaves the device. Settings shows a two-stage setup
  as the model downloads and optimizes on first use, plus a live engine status readout.
- Native approval cards. When an agent asks permission to run a command or make a
  change, you can approve or deny it inline from Reverie without switching into the
  terminal (Claude and Codex).
- A "where we left off" catch-up. When a session finishes a turn while you are away,
  Reverie writes a short summary once and shows it as a card above the session and as a
  one-line note on the dashboard, so you can see what the agent did or what it needs
  before diving back in.
- A home workspace dashboard. Home opens to a dashboard that groups sessions by what
  they need from you (working, needs attention, ready, idle), with count pills, session
  cards, and a calm "everything's quiet" state when nothing is waiting.
- Follow-up flags. Mark a resting session to come back to it and it surfaces in its own
  follow-up group until you reply.
- Per-CLI agent settings, including a Claude fullscreen toggle.
- Retro CRT boot and resume loading sequences with a motion handoff into the live
  session.

### Changed
- The terminal's scrollback, reflow, and renderer were reworked for cleaner history,
  more accurate reflow on resize, and steadier rendering.
- The left-nav session glyphs now fade by state and take their brand color only while
  active, so the nav reads more calmly at a glance.
- The quiet dashboard state has more room above the heading and below the list, so an
  idle workspace feels quiet rather than crowded.
- Reduced terminal and status overhead to keep idle sessions light.

### Fixed
- Agent cursors stay stable, and a stale cursor no longer flickers in after an agent
  hides its own.
- A session repaints correctly when you return to it, instead of staying blank until the
  next output.
- Changing the terminal font size while scrolled back keeps the same history rows in
  view.
- The re-entry catch-up now floats below the session tabs instead of behind them,
  generates for Claude and Cortex sessions rather than only Codex, and clears itself the
  moment a newer turn finishes so it can no longer linger with stale text.
- Voice capture is reliably cancelled when you dismiss the popup before recording starts,
  so the microphone never keeps listening in the background.
- The dispatch popup always opens on a connected display, so unplugging an external
  monitor can no longer strand it off-screen.
- The Home row stays pinned above the scrolling nav list.
- The ambient boot glow anchors to the window instead of clipping to the stage.
- The resume bloom's compact composition and pulse ring are restored.

## [0.5.1] - 2026-06-17

### Added
- Paste an image from the clipboard straight into a session. Reverie saves it to a
  temporary file and inserts the file path, so you can hand a screenshot to an agent
  without saving it yourself first.
- Install guidance for agent CLIs. When a CLI is not detected, the empty session
  picker and Settings → Agents now offer a copyable install command and a link to
  that CLI's setup instructions.
- Reverie now follows a project folder that is renamed, moved, or deleted. It flags a
  missing folder and lets you relocate it, and on macOS it auto-reconnects a moved
  folder through a saved security-scoped bookmark.
- Sessions remember their scroll position and whether they were tailing the latest
  output as you switch between them, so returning to a session lands where you left off.
- Dashboard session cards now have the same right-click context menu as the left-nav
  rows.
- An ambient green mark breathes up the left-nav rollup while an agent is working, so
  active work is visible even when its branch is collapsed.

### Changed
- The nav row's removal options are collapsed into a single Archive action with
  clearer icons.
- The macOS bundle identifier is now com.muselab.reverie (com.muselab.reverie.dev on
  the dev channel). Because macOS stores application data per identifier, an existing
  install starts from an empty workspace after updating; previous data remains on disk
  under the old identifier.

### Fixed
- The app no longer fails to launch with "reverie-desktop cannot be opened because of
  a problem." The 0.5.0 build packaged an empty copy of the terminal-core library, so
  macOS could not start the app; the build now always bundles the real library and
  refuses to ship without it.
- Sessions you have not scrolled stay pinned to the newest output, so the cursor and
  latest lines remain visible instead of resting above the bottom.
- Resolved a high-CPU regression: the libghostty-vt terminal core now ships as an
  optimized ReleaseFast build instead of a debug build, which had kept CPU usage high
  and could make sessions feel stuck.
- Resumed sessions render reliably. They repaint at their exact width, restore their
  own frame generation, keep a clean alternate-screen view instead of blanking, and
  fetch missing history rows correctly.
- The ambient terminal glow spans the whole window instead of clipping to a hard edge
  on tall or portrait windows.
- Codex session titles and live state bind correctly again, by backfilling the
  session's rollout path from its native id, and the active Codex goal state is
  mirrored accurately.
- Agents that redraw their UI in place (Ink) no longer leave stale blank rows behind.
- A session needing your attention now takes visual priority over the working "breath"
  on the nav rollup marks.

## [0.4.0] - 2026-06-15

### Added
- Rename sessions, topics, and projects from the left nav. Double-click a row, or
  pick Rename from its right-click menu, to edit the name inline. A renamed session
  keeps its title even as the agent changes its own terminal title.
- A right-click context menu on nav rows, with Rename and "Reveal folder in Finder"
  for a session's working directory or a project's folder.
- Resize the left navigation panel by dragging its edge; the chosen width persists
  across launches.
- Archive a session directly from the left nav.

### Changed
- The nav's new-topic and new-session controls are now a per-row hover "+" instead
  of standalone lines.

### Fixed
- Sessions you have already viewed no longer flood back into "Ready for you" after
  closing and reopening the app.
- A crashed session no longer shows as still running after you reopen the app.
  Unclean shutdowns are detected with a runtime-active marker, and the boot watcher
  no longer re-registers a dead session's last state and resurrects it.
- A session whose agent CLI restarts itself mid-turn (resetting its own activity
  counter) no longer gets stuck in a stale state; activity updates are now ordered
  by wall-clock time.
- Resumed sessions no longer flicker on launch.
- The terminal no longer churns through a burst of resizes when a session starts;
  it now spawns at the measured viewport size and coalesces the startup layout into
  a single commit.
- Codex session titles now derive from the first prompt.
- Long project titles truncate cleanly beside their git line counts.

## [0.3.0] - 2026-06-14

### Added
- Git awareness for projects that are repositories: the dashboard and the left nav
  show live repo status, a dirty-repo glyph in the nav expands on hover to reveal
  added and removed line counts, and a background poll keeps it current. Backed by a
  new gix-based repo status reader in the core, with pull and push available from the
  terminal. Reverie never requires git; this only lights up when a project folder
  happens to be a repository.
- An About section in Settings showing the app version, license, and a link to the
  project on GitHub.
- Support for the kitty keyboard protocol, so Shift+Enter inserts a newline in an
  agent prompt instead of submitting it.
- Keep the Mac awake while agent sessions are running, so long jobs are not
  interrupted by system sleep.

### Changed
- Reorganized Settings into General, Agents, and Archived tabs.
- Sharper session state cells (larger, crisper dots in the sidebar rows and tabs,
  rounded lattice corners), a velocity-driven animated segmented tab selector, and
  window and panel corner rounding tuned closer to native.
- Disabled the native WebView context menu in production builds.

### Fixed
- Toast notifications now anchor to the bottom-right corner.
- Fresh sessions show "Starting" rather than "Resuming" in the launch overlay.

## [0.2.0] - 2026-06-13

### Added
- In-app auto-updates via the Tauri v2 updater: silent background download, a
  toast and a persistent "Relaunch to update" affordance, a manual check plus
  auto-check/auto-download toggles in Settings, install-on-quit, and a relaunch
  that routes through the in-flight-work confirmation so live agent sessions are
  never torn down without consent. Production channel only.

### Fixed
- Reconcile the terminal grid on window focus, visibility change, and resize so a
  returning or resized window no longer shows a stale or misaligned grid.
- Stop trusting the webview for a session's launch program and working directory;
  the backend now resolves them, closing a session-launch trust gap.
- Re-point a session's native id on a CLI session-start boundary so resume and
  activity tracking follow the correct underlying session.

## [0.1.0] - 2026-06-07

First tagged release of Reverie, a local-first desktop workspace for running,
organizing, and resuming many terminal-based AI agent sessions in parallel.
Targets macOS (Apple Silicon).

### Added
- Local-first agentic workspace organized around the Workspace, Project, Focus,
  and Session model, with a left-nav map of agent work that survives reload and
  relaunch.
- Terminal pipeline backed by the libghostty-vt core with a WebGL2 renderer,
  scrollback, and resize reflow, painting many concurrent sessions at once.
- Agent CLI integration (Claude Code and Codex) with session launch, resume, and
  per-CLI lifecycle state tracking.
- Session lifecycle and curation: derived session states, plus archive, restore,
  and permanent delete across projects, focuses, and sessions.
- Inter-agent connection bridge that lets sibling agent sessions discover and
  coordinate with each other.
- Separate development and production channels so dev data, icon, and Dock
  identity never co-mingle with a real install.
- macOS packaging with the Ghostty dylib bundled via a baked rpath (no runtime
  `DYLD_LIBRARY_PATH`), wired for Developer ID signing and notarization.
- MIT license and open-source project documentation.
- Continuous integration and tag-triggered release build pipelines.
- Pre-commit linting/formatting (Biome, rustfmt) and Conventional Commit
  validation (commitlint) via Husky.

[Unreleased]: https://github.com/Craigtut/reverie/compare/v0.10.0...HEAD
[0.10.0]: https://github.com/Craigtut/reverie/compare/v0.9.4...v0.10.0
[0.9.4]: https://github.com/Craigtut/reverie/compare/v0.9.3...v0.9.4
[0.9.3]: https://github.com/Craigtut/reverie/compare/v0.9.2...v0.9.3
[0.9.2]: https://github.com/Craigtut/reverie/compare/v0.9.1...v0.9.2
[0.9.1]: https://github.com/Craigtut/reverie/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/Craigtut/reverie/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/Craigtut/reverie/compare/v0.7.1...v0.8.0
[0.7.1]: https://github.com/Craigtut/reverie/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/Craigtut/reverie/compare/v0.6.15...v0.7.0
[0.6.15]: https://github.com/Craigtut/reverie/compare/v0.6.14...v0.6.15
[0.6.12]: https://github.com/Craigtut/reverie/compare/v0.6.11...v0.6.12
[0.5.1]: https://github.com/Craigtut/reverie/compare/v0.4.0...v0.5.1
[0.4.0]: https://github.com/Craigtut/reverie/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/Craigtut/reverie/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/Craigtut/reverie/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/Craigtut/reverie/releases/tag/v0.1.0
