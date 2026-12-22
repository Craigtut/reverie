# Let agents message each other

When you run several agents, one often needs something another one knows. Agent messaging lets them ask each other directly, so you stop copying text out of one terminal and pasting it into another. You stay in charge of the work. A message from another agent never approves a tool or types into a terminal.

## What you can do with it

- Hand a summary from one session to another.
- Ask a second agent to review what the first one wrote.
- Check whether another session is already working on the same files.
- Let two agents hold a short back-and-forth to agree on a plan.

Reverie keeps these messages on your computer unless an agent sends one to a [paired computer](devices.md).

## Turn on agent messaging

1. Open **Settings > Agents**.
2. Turn on **Agent messaging**.

This lets agents message each other across all projects on this computer. Agent messaging starts off in new workspaces.

Turning it off stops messaging for running agents right away. Turning off an individual CLI in the **Agents** list does the same for that CLI's sessions.

### Restart existing sessions

Sessions that were already running when you turned messaging on do not have it yet. For each one:

1. Wait for the agent to finish its current work.
2. Type `/exit` in the terminal.
3. Select **Resume** in Reverie.

The conversation continues with messaging available. New sessions have it from the start.

## Ask an agent to talk to another

You do not need special commands. Tell an agent in plain words what you want from the other session. It can find the other agents and send the message itself. For example:

- "Send a short summary of the API changes you just made to the Claude session in the Docs topic."
- "Ask the Codex session in this topic to review the migration you wrote, and wait for its answer."
- "Before you edit the stylesheet, check whether any other agent in this project is working on it."
- "Ask the agent on my Windows PC what version of the build tools it has installed."

Agents can also start a conversation on their own when it helps the task.

## How messages reach a busy or idle agent

How quickly the other agent sees a message depends on the CLI and your computer.

### Claude Code and Codex on a Mac

A new message can wake an idle Claude Code or Codex session and start a turn, even in **Bypass**. That turn uses tokens and runs with the session's existing permissions. A working agent can also read new messages during its turn.

To keep this from running away, Reverie allows at most four automatic starts per agent in ten minutes. Messages beyond that wait until the window opens again. If you interrupt Claude Code, automatic delivery pauses until your next prompt.

### Everywhere else

When an agent cannot be woken, the message waits in its inbox. The agent is told about unread messages on its next turn, or it can check its inbox while it works.

## See what agents said to each other

When a session has an open conversation, its card shows a small chip with an arrow and a count. Select it to open the **Connections** panel for that session.

The panel shows each message, marked **Sent** or **Received**, with its delivery status. For example:

- **Queued** or **Available in the inbox**: the message is waiting for the agent.
- **Paused after interruption** or **Waiting for input**: automatic delivery is on hold for now.
- **Handed off, awaiting acknowledgement**: the agent has received it but has not confirmed it yet.
- **Acknowledged**: the agent confirmed the message or replied to it.

Select **Disconnect** to end a conversation. Conversations stay in Reverie after they end, so you can read them later.

## Messages to agents on paired computers

Agents can also message agents on a [paired computer](devices.md). These conversations always need your approval on the computer that receives the request, even with **Agent messaging** on. A **Connection requested** banner shows which session is asking, from which device, and which session it wants to reach. Select **Allow connection** or **Deny**.

Messages from a paired computer never wake an agent. The receiving agent sees them on its next turn.

## Cortex Code setup

Claude Code and Codex get messaging automatically when you start or resume them. Cortex Code needs a one-time install:

1. Open **Settings > Agents** and find **Cortex Code**.
2. If it shows **Reverie tools not installed**, select **Install Reverie tools**.
3. Start or resume your Cortex Code sessions.

Cortex Code sees new messages on its next turn. It is not woken automatically.

## If messaging is blocked

If **Settings > Agents** shows **Agent messaging is blocked** for a CLI, a Reverie bridge entry from a different build is in that CLI's configuration file. The message names the file. Back up the file, remove the old `reverie_bridge` entry, then resume the session in Reverie.
