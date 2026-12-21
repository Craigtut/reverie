# Reliable delivery to running agents

Research from December 20, 2026, against `8171d7b`. This records the original investigation. See the [current bridge contract](inter-agent-connections.md#how-automatic-delivery-works) for the implementation.

Have Reverie register a listener when a participating session starts. Keep the existing SQLite mailbox and MCP tools for history, replies and acknowledgements. Use a Claude Code plugin monitor and Codex external messages to reach the running conversation. Give each message a durable record of what happened after storage, including why it is still waiting.

## Why the same send gave different results before the change

| Condition | Behavior at the research revision |
| --- | --- |
| A new Codex session uses 0.179.0 | The [version check](https://github.com/Craigtut/reverie/blob/8171d7bb30a1a2fc008c12aa35ec2c38db1149be/apps/desktop/src-tauri/src/codex_session.rs#L38) accepts 0.177.x and 0.178.x. The [host](https://github.com/Craigtut/reverie/blob/8171d7bb30a1a2fc008c12aa35ec2c38db1149be/apps/desktop/src-tauri/src/terminal/host/server.rs#L156) discards the startup error and launches an ordinary terminal. The MCP tools can work without automatic wake. |
| Claude receives a prompt, then the user interrupts it | [Prompt submission](https://github.com/Craigtut/reverie/blob/8171d7bb30a1a2fc008c12aa35ec2c38db1149be/packages/reverie-core/src/connection_service.rs#L1279) disarms the waiter. The [hook settings](https://github.com/Craigtut/reverie/blob/8171d7bb30a1a2fc008c12aa35ec2c38db1149be/packages/reverie-core/src/hook_config.rs#L118) arm it on SessionStart and Stop. In a local interrupt test, Claude fired Interrupt without Stop. The existing listener can stay absent after that. |
| The Claude waiter loses its runtime connection | The [helper](https://github.com/Craigtut/reverie/blob/8171d7bb30a1a2fc008c12aa35ec2c38db1149be/apps/reverie-bridge/src/preturn_hook.rs#L34) exits successfully on a wait error. A later lifecycle hook has to start another waiter. A prior [mailbox call](https://github.com/Craigtut/reverie/blob/8171d7bb30a1a2fc008c12aa35ec2c38db1149be/packages/reverie-core/src/connection_service/inbox.rs#L23) can still count as ready. |
| Four attempts happen inside ten minutes | The [scheduler](https://github.com/Craigtut/reverie/blob/8171d7bb30a1a2fc008c12aa35ec2c38db1149be/packages/reverie-core/src/connection_service/wake.rs#L114) skips scheduling the next arrival. Time passing alone does not reschedule it. |
| A preflight call fails, or the runtime restarts | The [dispatch loop](https://github.com/Craigtut/reverie/blob/8171d7bb30a1a2fc008c12aa35ec2c38db1149be/packages/reverie-core/src/connection_service/wake.rs#L245) requeues only Busy. A failed preflight can lose the same in-memory work as a start with an unknown outcome. The latter is unsafe to repeat blindly. SQLite still has the mail. |

These paths explain intermittent behavior. They do not identify which path a particular past message took. Today's `automatic` is a capability estimate. A stored message, a wake attempt, and a recipient acknowledgement are separate facts.

## What worked with the installed CLIs

I used temporary homes, synthetic content and loopback endpoints that recorded model requests and returned scripted streaming responses. No live inference or user conversations were involved. These tests cover the harness boundary on macOS. They do not cover the full desktop launch, real model behavior, Windows, or paired devices.

### Codex CLI 0.179.0

I opened two clients on one private test app server. The first created a read-only thread and completed a user turn. The second sent this shape to `turn/start`, with the existing thread ID.

```json
{
  "threadId": "<bound thread>",
  "input": [],
  "toolOutput": {
    "name": "peer_mail",
    "output": "<serialized peer message with ID and sender>",
    "retain": true
  }
}
```

- While idle, the thread started a turn. The next model request contained a function call output. Saved history showed `functionCallOutput`.
- While the first client's response was held open, the second send returned the same active turn ID. The next request in that turn contained the new content. There was no additional user message.

This is the wire form of the [OpenAI SDK's ExternalMessage](https://github.com/openai/codex/blob/main/sdk/python/docs/api-reference.md#externalmessage). It gives peer content tool authority. Keep the existing thread identity and policy checks. Qualify the remote TUI, draft preservation, resume and approval handling on new versions. A successful standalone RPC test covers only part of that contract. Surface the reason when a version cannot be used.

### Claude Code 2.1.353

I loaded an isolated plugin with `--plugin-dir` into an interactive terminal. Its [monitor](https://code.claude.com/docs/en/plugins/components#monitors) ran a synthetic event source at session start. A shipped plugin could use this [manifest format](https://code.claude.com/docs/en/plugins/manifest-reference#monitors) with a bundled helper.

```json
{
  "name": "reverie-mail",
  "version": "1.0.0",
  "experimental": {
    "monitors": [{
      "name": "mail",
      "description": "Incoming peer messages",
      "command": "\"${CLAUDE_PLUGIN_ROOT}/bin/mail-watch\"",
      "when": "always"
    }]
  }
}
```

- A blank session received its first event without a user prompt. Three spaced events produced three model requests. The requests labeled the events as background notifications and explicitly denied user approval.
- With the first reply held for four seconds, two more events reached the next request together. A separate burst of eight short lines reached one request.
- With one line per second, the 128-character test payload arrived intact. At 512 characters and above Claude truncated the line at about 500 characters including the prefix. A burst of long lines also lost the last marker. Send one short, escaped record per batch. Put the ID first, inline a small complete message when it fits, and flag any preview. Keep full bodies available through `inbox`.
- Escape during a delayed reply produced Interrupt without Stop in a control session. With the monitor active, later events could start work again. Pause automatic delivery on explicit interruption. Monitor events themselves fired UserPromptSubmit, so that hook alone cannot prove a human resumed work.

Plugin monitors run outside the sandbox and do not start in print mode. Use a fixed trusted command, never interpolate peer text into it, and check authorization in the runtime before emitting each batch. Stop delivery on revocation even if a monitor remains alive. A [mod's prompt.submit](https://code.claude.com/docs/en/plugins/mods/api#start-a-turn-from-a-background-job) also worked idle and busy, but produced plugin-attributed prompts in the user role.

## Can MCP own the subscription?

The [beta Events extension](https://github.com/modelcontextprotocol/ext-events/blob/main/specification/beta/events/events.mdx) supports client-initiated streaming, polling and webhooks. A client still has to turn events into model work.

- [Claude's MCP Events beta](https://code.claude.com/docs/en/mcp#subscribe-to-events-from-an-mcp-server) supports local stdio with protocol 2026-07-28. It requires opt-in and approval, eligible accounts and modes, and Code Mode off. Bypass and dontAsk are excluded. Clear or exit ends the subscription. Responses pause after 20 without human input. [Custom Channels](https://code.claude.com/docs/en/channels-reference) have a separate preview allowlist.
- Codex 0.179.0 rejected a local server on `mcpServer/event/stream/start` with error -32600. The [upstream handler](https://github.com/openai/codex/blob/26dd19ef478cfa294406413bafedb84b49f93ea4/codex-rs/app-server/src/request_processors/mcp_event_stream.rs) restricts subscriptions to hosted apps.
- [Gossip](https://github.com/Yogitmeister/gossip) uses a Claude Monitor watch and distinguishes an armed listener from next-activity delivery. [codex-channels](https://github.com/CO0Ki3/codex-channels) routes work through the app server and distinguishes tasks from passive notes. Its user-input route is avoidable with external messages.

## Proposed delivery contract

1. Commit a pending delivery record with each eligible local message. Keep it scoped to the intended session and run. Reconcile pending records on listener registration, reconnect and budget expiry. Never wake from the entire unread history, restart a stopped agent, or turn paired mail into automatic work.
2. Let the host track the current listener, last contact and supported method. Use one active delivery per recipient. Coalesce by message IDs and recheck conversation, policy, run identity and pending approvals before handing off.
3. Retry known pre-handoff failures with backoff. Keep the exchange cap and show the next eligible time. Distinguish a paused conversation from a missing listener. After ambiguous handoff, check for a matching saved item or acknowledgement before retrying. If there is no proof, show the uncertainty. A monitor write alone proves neither model receipt nor processing.
4. Show the sender what happened for this message. Examples include “Waiting for Claude to reconnect”, “Paused after interruption”, “Handed to Codex”, and “Acknowledged”. Keep acknowledgement tied to an explicit ack or a stored reply. Log IDs, times and reasons without bodies or credentials.

Before rollout, exercise both directions through the real host with an unsent draft, a pending permission prompt, a broken listener, desktop reconnection, a fifth wake inside the budget window, and revocation during a wait. Assert that every message ID is acknowledged or has a visible reason for waiting. Check for duplicate turns after a lost response.
