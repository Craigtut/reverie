# Run your first agents

Run several agents at once, each on its own task, and let Reverie bring forward the ones that need you. This page covers adding a project, starting sessions and answering them from Home.

## Add a project

A project is any folder on your computer, not only a code repository. Sessions in a project run inside that folder and can work with its files.

1. In the sidebar, select **New project**. On a fresh install you can also select **Create project**.
2. Drop a folder onto the page, or select **Choose folder…**.
3. Select **Add project**.

To try an agent without a folder, select **New session** instead. Sessions outside a project go in **General**, which gives each one a scratch folder.

## Start sessions with different agents

Projects hold topics, and topics hold sessions. A topic keeps related sessions together, such as "Branding" or "Security updates".

1. Select the plus beside your project, or **New topic** inside it.
2. Type a name in **Name this topic**.
3. Under **Start with**, pick an agent. Your first session opens.

To add more sessions, select **New session** in the topic, or the plus in the tab bar, then pick an agent. You can mix agents in one topic, such as Claude Code on one task and Codex on another. Each session is the agent's own terminal, and you type into it as usual.

## Choose permissions and sandbox

Every session has two launch settings:

- **Permissions**
  - **Ask**: the agent asks you before running tools that need approval.
  - **Auto**: eligible approval requests are reviewed automatically instead of waiting for you.
  - **Bypass**: approval requests are skipped. The agent acts without asking.
- **Sandbox**: **Mode default**, **On** or **Off**. **Mode default** leaves the sandbox to the agent's own default for the permission mode you chose. In **Bypass**, Codex starts with its sandbox off unless you set **Sandbox** to **On**.

New workspaces start with **Auto** and **Mode default**. Change the defaults in **Settings > Agents > Session launch defaults**. Override them when you create a topic, or under **Options** when you start a session.

To change an existing session, select its permission setting in the tab bar, make your change and select **Apply**. If the agent is running, this restarts the session. Wait for a working agent to finish first.

## Read Home

Select the Home icon at the top of the sidebar. Home sorts sessions by what they need from you, most urgent first:

- **Errored**: the agent hit an error it cannot recover from.
- **Needs your input**: the agent is waiting for an approval, an answer or a decision.
- **Ready for you**: the agent finished a turn you have not looked at yet.
- **Follow up**: sessions you marked to come back to. Right-click a session and choose **Mark for follow-up**.
- **Your turn**: you have seen the result, but the next move is yours. A session leaves this group when the agent starts its next turn, when you choose **Done for now**, or after three days without a turn.
- **Working**: the agent is busy and needs nothing from you.

Idle sessions stay out of Home. Find them in the sidebar under **Projects** or **Recent**.

## Approve or deny from a card

When an agent asks permission to run a command or make a change, its card appears under **Needs your input** with a summary of the request. Select **Approve** or **Deny**, and the agent continues without you opening its terminal. The same request appears as a banner above the session's terminal.

Your answer applies to that one request. If the card can no longer answer, for example after the request times out, answer in the terminal.

## Get notifications

Reverie can send a system notification when a session needs you while you are in another app. Select it to jump to that session. Choose what you hear about in **Settings > Notifications**:

- **Notify me when a session needs me** turns all notifications on or off.
- **An agent calls for you**, **Permission requests**, **Questions and plan approvals** and **Errors** start on. **Finished turns** starts off.
- **Play a sound** uses your system's notification sound.

Select **Send a test notification** to check that it works. On a Mac, this is also when macOS asks for permission.

## Close the window or quit

Closing the window leaves your agents running. Reverie stays in the menu bar on a Mac or the system tray on Windows. Choose **Show Reverie** there to bring the window back.

**Quit Reverie** stops all local agents, including unfinished work. If agents are busy, Reverie asks first. Select **Stop agents and quit** to confirm.

On a Mac, **Settings > General > Keep tasks running while I'm away** keeps your Mac awake while a session is running.

## Resume a session

Reverie saves every session as you go. After you quit, or after an agent's CLI exits, select the session in the sidebar and select **Resume**. The agent picks up the same conversation. If it fails, select **Retry resume**.

## Next steps

- [Let agents message each other](agent-messaging.md)
- [Use Reverie on several computers](devices.md)
- [Voice input](voice.md)
