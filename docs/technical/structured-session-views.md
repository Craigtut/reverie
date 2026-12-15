# Two views of one agent session

Research note, December 12, 2026. Tested on macOS with Codex CLI 0.177.3 and Claude Code 2.1.346. This is a feasibility study. It changes no launch defaults.

Reverie can offer a **Conversation / Terminal** switch for both agents. Keep one running conversation and the real CLI terminal available throughout. Changing views should only change what the user sees and where input goes. Neither view should start another agent turn.

The biggest difference is the composer. Codex accepts a prompt addressed to a thread. Claude Code can stream text out of the interactive terminal through hooks, but its ordinary interactive text input still goes through the terminal editor. That editor can contain an unsent draft.

## What the two views can share

| Reverie component | Codex on a shared app server | Claude Code in its normal terminal |
| --- | --- | --- |
| User message | Typed input items with text and attachments | `UserPromptSubmit` and transcript records. A submitted prompt can still be blocked. |
| Assistant message | Text deltas, message phase when provided, completed item | `MessageDisplay` batches of completed lines. A long paragraph can arrive all at once. |
| Command or tool card | Command, live output, exit code, duration, MCP progress and results | `PreToolUse`, `PostToolUse`, failure events, tool-specific arguments and results. No general live stdout feed through these hooks. |
| Changes and plans | Per-file patches, aggregate turn diff, plan text and step updates | Edit arguments, tool-specific results and `ExitPlanMode` plan. Show a proposed edit separately from a confirmed change. No equivalent general turn diff assumed. |
| Permission or question | Server requests with IDs and resolution events | Permission hooks and supported question tools. Keep unfamiliar dialogs in Terminal. |
| Follow-up, interruption | Start, steer or interrupt by ID | Normal terminal controls. Print mode offers structured input in a different process mode. |
| Earlier turns | Paged turn and item APIs | Read the native conversation transcript for the exact session. Handle incomplete records and conversation switches. |

The table combines documented capabilities with the checks below. Both agents can supply text that Reverie renders as Markdown, code blocks and tables. A tool call, its result and a question have more structure than ordinary prose. Neither interface promises a component for every future terminal feature. Leave slash-command menus, authentication, interactive programs and unrecognized controls available in Terminal.

## What worked locally

I used the installed binaries with isolated temporary homes, synthetic prompts and loopback servers that returned scripted model events. A pseudo-terminal ran each real terminal UI. The tests exercised the clients, tool loop and transport without using a live model account, project data or the Reverie UI.

### Codex

1. Started `codex app-server --listen unix://<absolute-socket-path>` in a private directory. A separate client connected with a WebSocket upgrade over that Unix socket, sent `initialize` and `initialized`, then called `thread/start` and `turn/start`.
2. Opened `codex --remote unix://<absolute-socket-path> resume <thread-id>` in a terminal. It showed the earlier reply. Text entered in the terminal produced a structured user message and assistant deltas for the client. A later prompt sent by the client appeared in that same terminal.
3. A fresh client called `thread/resume` with `excludeTurns: true` between two chunks. It joined the active thread and saw the second chunk. The first chunk was absent from that response. The completed item contained both. Keep the subscription across view switches and replace partial text with the completed item. Load paged history after a gap.
4. In Plan mode the terminal displayed a multiple-choice question. The client answered `item/tool/requestUserInput` and received `serverRequest/resolved`, then the turn completed. This test opted into experimental APIs. The same tool was unavailable in Default mode on this installation.

The server that owns the live thread matters. A matching saved ID on a different server can load history without joining the running agent. [Earlier Reverie checks](activity-ingestion.md#cli-signals-verified-in-october-2026) found independently launched sessions marked `notLoaded` by the shared daemon. For a pilot, bind both clients to a known local server from launch. Do not resume a second writer just to inspect a legacy tab. Use `thread/read` for metadata and `thread/turns/list` and `thread/items/list` for history.

The [app-server reference](https://learn.chatgpt.com/docs/app-server) covers the protocol, events and approvals. The [CLI reference](https://learn.chatgpt.com/docs/cli/reference) documents `--remote`. Inspect the installed contract with `codex app-server generate-ts --out <temporary-directory>`. The CLI labels app-server experimental. Check capabilities on upgrade and keep a terminal-only launch path. `codex exec --json` is useful for bounded jobs but does not provide this shared interactive terminal.

### Claude Code

1. Added local HTTP hooks through `--settings` on an interactive launch. For one reply the hook received the following fields, shown with IDs omitted. The terminal rendered the same text while the hook returned an empty JSON object.

   ```json
   [
     {"index":0,"final":false,"delta":"Lemon\n"},
     {"index":1,"final":false,"delta":"Lime\n"},
     {"index":2,"final":true,"delta":"Grape"}
   ]
   ```

2. A real `Read` of a temporary text file produced matching pre/post tool IDs, a path and a structured file result. A scripted answer to `AskUserQuestion` returned the original questions and the chosen answer in `PreToolUse.updatedInput` with the allow decision. The terminal showed the selection and Claude continued. In a product this response must come from the user.
3. Bracketed paste followed by Enter worked on an empty prompt. With `UnsentDraft` already in the editor, submitting `FruitCheck` sent `UnsentDraftFruitCheck`. An exact-match `UserPromptSubmit` guard blocked that combined prompt on a repeat run. This guard only runs when a prompt is submitted. It cannot protect a dialog that consumes Enter or guarantee delivery if hooks are unavailable.
4. Separately, a single `claude --bare -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --replay-user-messages` process served two prompts with the same session ID, partial text, completed messages and results. The test used `--bare` for isolation. It skips normal customizations and is unsuitable for the interactive hook path.

Anthropic added [MessageDisplay in 2.1.152](https://code.claude.com/docs/en/changelog). The [hook contract](https://code.claude.com/docs/en/hooks#messagedisplay) has two consequences. Claude waits for each batch, so acknowledge immediately and process it off the terminal path. Track `session_id`, `turn_id`, `message_id` and `index`. Honor `final` even for an empty delta. The display ID differs from the API message ID. Reconcile completed turns against a transcript window instead of appending both copies. Respect any display filtering in effect before exposing original text.

The [hook reference](https://code.claude.com/docs/en/hooks#pretooluse) describes tool inputs and answers. [Agent view](https://code.claude.com/docs/en/agent-view#list-sessions-as-json) supplies status and waiting reasons. Idle status alone cannot certify an empty editor. [Resuming a running background session](https://code.claude.com/docs/en/sessions#resume-a-running-background-session) can send a positional prompt and attach in a terminal, but redirected I/O and output-format flags prevent that path. It is a different launch model from Reverie's foreground terminal.

For a future dedicated structured mode, the [CLI flags](https://code.claude.com/docs/en/cli-reference), [streaming input](https://code.claude.com/docs/en/agent-sdk/streaming-vs-single-mode) and [approval callbacks](https://code.claude.com/docs/en/agent-sdk/user-input) cover a rich client. The [TypeScript SDK](https://code.claude.com/docs/en/agent-sdk/typescript) can use an installed executable. I found no documented way to turn that stream into the native interactive terminal mid-turn. Changing to that mode would require a separate handoff. Keep sign-in in the unmodified CLI and review [Anthropic's product and credential terms](https://code.claude.com/docs/en/legal-and-compliance) before shipping an SDK integration. Do not assume a third-party client can reuse subscription tokens.

## Fit with Reverie

- Keep the [terminal host](runtime/terminal-activity.md) draining the PTY and preserving the last valid grid. Render Conversation beside the existing canvas boundary. Keep drafts independent and preserve each view's scroll position. A view change never submits text.
- Add a bounded, in-memory conversation model in the runtime. Bind events to a run and native conversation before exposing them. Preserve message, tool and request IDs. Track partial text, completion, failure and interruption separately. Give unknown items a neutral label and an Open terminal action.
- Reuse [Claude hook registration](../../packages/reverie-core/src/hook_config.rs) and the [native session bindings](activity-ingestion.md). Route display batches separately from persisted activity. The [Claude](../../packages/reverie-core/src/agents.rs) and [Codex](../../packages/reverie-core/src/codex_rollout.rs) re-entry readers already identify useful content, but flatten it for summaries. Extract richer records before that step. Avoid another durable transcript or raw payloads in diagnostics.
- Give each interaction one owner. Keep the [approval registry](../../packages/reverie-core/src/approval.rs) for intercepted hooks. Do not also answer a Codex request through a second path. A resolved, expired or disconnected request must stop accepting clicks. History can show a past question but cannot reactivate it.

## Pilot and release criteria

Start with live messages and tool cards on both agents. Enable direct composer submission for Codex on the shared server. On Claude, offer a draft and reveal the live editor for review when its state is uncertain. Keep the draft intact. Treat reliable one-click Claude submission as a separate acceptance test. If identical structured input is essential, evaluate the print-mode tradeoff explicitly.

Before shipping, test real authenticated sessions with the user's ordinary configuration, especially Codex hook trust, sandbox policy, MCP and session-specific environment under the shared server. Switch mid-answer, during a permission wait and with a partial terminal draft. Exercise cancellation, missing hooks, a server disconnect, Claude `/clear` and `/resume`, long output and an unknown tool. Verify one active conversation, no duplicate answers, no unintended input and a working terminal on every fallback. Measure hook latency under load. These product and compatibility checks remain open.
