# Install Reverie

Reverie is a free desktop app that runs your terminal AI agents side by side and shows you which ones need you. You install the app, install at least one agent, and you are ready to start. No account is needed, and your agents run on your own computer.

## System requirements

- A Mac with Apple Silicon, or a Windows PC with an x64 processor.
- At least one supported agent CLI: Claude Code, Codex CLI or Cortex Code.

The iPhone, iPad and Android apps are viewers for a paired computer. They do not run agents. See [Mobile apps](mobile.md).

## Download Reverie

Go to the [latest release](https://github.com/Craigtut/reverie/releases/latest) and pick the file for your computer.

### Install on a Mac

1. Download the `.dmg` file.
2. Open it and drag Reverie into your Applications folder.
3. Open Reverie from Applications.

### Install on Windows

1. Download the x64 `setup.exe` file.
2. Run it and follow the installer's steps.
3. Open Reverie.

## Get past the Windows unknown publisher warning

The Windows installer does not carry an Authenticode signature, so Windows may say the publisher is unknown. This is expected for the current release.

- If you see **Windows protected your PC**, select **More info**, then **Run anyway**.
- If User Account Control asks whether to allow an app from an unknown publisher, select **Yes**.

Only do this with an installer you downloaded from the official release page. Once Reverie is installed, it checks every automatic update against Reverie's own updater key before installing it.

## Install an agent CLI

Reverie runs the command-line agents you already use. It does not include one, so install at least one on the computer where you want to run sessions. Follow the official instructions for each:

- **Claude Code**: [Claude Code documentation](https://docs.anthropic.com/en/docs/claude-code)
- **Codex CLI**: [Codex CLI documentation](https://developers.openai.com/codex/cli)
- **Cortex Code**: [Cortex Code on GitHub](https://github.com/Craigtut/cortex)

If you open Reverie before installing an agent, it shows **Install an agent to begin**, with a copyable install command and an **Installation guide** link for each CLI.

## How Reverie finds your agents

Reverie looks for each supported CLI on your computer and lights up the ones it finds. You do not need to restart Reverie after installing one. It picks up the new CLI automatically.

To see what Reverie found, open **Settings > Agents**. Each CLI shows one of these:

- **Detected**: Reverie found it. Use the switch to turn it on or off. A CLI you turn off is hidden everywhere you create sessions, and Reverie stays out of its config files.
- **Not detected**: Reverie could not find it. The row shows an install command and a link to the guide. Hover over the row to see where Reverie looked.
- **Update required**: Reverie found it, but this version cannot be used. For example, Cortex Code needs version 0.8.0 or later so Reverie can enforce the permission setting you choose.

Under **Session defaults** on the same tab, **Default agent** sets which CLI new sessions start with.

## Keep Reverie up to date

Reverie updates itself on both Mac and Windows. Open **Settings > General** and find **Software update**:

- **Check automatically** looks for new versions while Reverie runs.
- **Download automatically** downloads a new version in the background, so it is ready when you relaunch.
- **Check for updates** checks right now.
- **Relaunch to update** appears once an update is ready.

The Reverie icon in the menu bar (Mac) or system tray (Windows) also shows **Relaunch to update** when an update is staged. An update that is ready also installs when you quit Reverie.

Reverie keeps your running agents going through an update when it can. If it has to stop them, it asks first. Select **Stop agents and update** to go ahead, or **Cancel** to keep working and update later. You can resume saved conversations when Reverie reopens.

Some releases ask you to finish active work and quit Reverie before you install them. The [release notes](https://github.com/Craigtut/reverie/releases/latest) say so when that applies.

If you pair computers or use a mobile app, every device must run the same Reverie version. Update them together. See [Use Reverie on several computers](devices.md).

## Next step

[Run your first agents](first-session.md).
