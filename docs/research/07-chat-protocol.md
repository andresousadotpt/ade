# What the chat UI must render and answer (ACP v1)

Snapshot date: 2026-12-31. Read [01-acp.md](01-acp.md) first for the registry, sign-in, sessions and MCP servers. This report covers only what happens inside a chat.

How to read this report:

- Statements with a source link come from that source. "Claude", "Codex" and "OpenCode" mean their ACP adapters, not the products' own apps.
- **[Inference]** marks my own conclusion.
- Status words: **stable** (in the default v1 schema), **draft** (only in the unstable schema, can change), **extension** (not in ACP, sent under `_meta` or a `_` method).
- No agent was installed or run. Everything comes from specs, docs and source code on the main branches. Section 11 lists what I could not verify.

| Repo | Commit read (2026-12-31) |
| --- | --- |
| [agent-client-protocol](https://github.com/agentclientprotocol/agent-client-protocol) | `be49d122` |
| [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp) | `02127c53` |
| [codex-acp](https://github.com/agentclientprotocol/codex-acp) | `558cc0e2` |
| [opencode](https://github.com/anomalyco/opencode), `packages/cli/src/acp` | `8c8b6698` |
| [t3code](https://github.com/pingdotgg/t3code) | `67949218` |

## 0. Summary

1. **What the app declares decides what it gets.** Questions, live plans, compaction, notices and child agents are sent in their proper form only to a client that declares support in `initialize`. Without `elicitation.form`, Claude's question tool is switched off. Section 2 has the list to declare.
2. **Permission buttons belong to the agent.** The agent sends 2 to 5 options with its own labels. Show the labels word for word, in any number. Do not design a fixed "Allow / Always / Deny" row, and do not add your own promise about how long "always" lasts.
3. **A permission answer has no text field.** "No, and tell it what to do" means: reject, then send a message.
4. **Questions are real forms.** ACP has a stable method for them. One request can hold several questions with single choice, multiple choice, free text, numbers and yes/no. Declining and dismissing are different answers.
5. **A question can outlive its turn, or expire.** Codex can ask while it keeps working, and can also withdraw a question after a time limit.
6. **Plan approval is a permission request**, not its own message. Claude and Codex both send the plan text with it. OpenCode sends no plans at all.
7. **Images come back in three ways:** as image data, as a file path only, or hidden in raw tool output. On a remote server a path means the app must fetch the file from that server.
8. **Output can arrive when no turn is running.** Background agents and late answers do this. "Idle" cannot mean "nothing will change".
9. **Keep the message queue in the app.** The three agents treat a second message differently: Claude and Codex hold it, OpenCode returns an error. Steering a running turn works in all three, through a shared extension.
10. **Editing an earlier message is not in v1.** The draft way is to fork the session just before that message. It does not undo file changes.
11. **Child agents are stable in ACP**, with their own transcript, but the user can only watch, answer their requests and stop them. OpenCode uses its own extension instead.
12. **Our own `delegate_task` tool is feasible [Inference].** The parent agent sees a normal tool call. The app has to draw the link to the child chat. T3 Code ships this pattern.

## 1. What the UI must handle

Agents: **C** = Claude, **X** = Codex, **O** = OpenCode. "Needs" is the capability the client must declare.

| Item | ACP message | Status | Who sends it | Fallback when it is missing |
| --- | --- | --- | --- | --- |
| Permission request | `session/request_permission` | Stable | C, X, O | None needed. An agent that never asks simply acts. |
| Permission withdrawn by the agent | `$/cancel_request` | Stable, optional | C, X | Also clear cards when the turn ends |
| Question form | `elicitation/create`, `mode: form` | Stable. Needs `elicitation.form` | C, X, O | C asks in plain text. X gets empty answers. O is told the question could not be shown. For other agents: own `ask_user` tool |
| Open this page / sign in | `elicitation/create`, `mode: url`, then `elicitation/complete` | Stable. Needs `elicitation.url` | C, X | X falls back to a permission request. Otherwise a link in the text |
| To-do list | `plan` | Stable | C, X | Nothing to show |
| Several plans, or a written plan | `plan_update`, `plan_removed` | Stable. Needs `plan` | C, X | X sends the plan as a normal message |
| Plan approval | `session/request_permission` with kind `switch_mode` | Stable | C, X | Switch the mode by hand, then send a message |
| Reply text | `agent_message_chunk` | Stable | C, X, O | |
| Thinking | `agent_thought_chunk` | Stable | C, X, O (often absent) | Show "Working" only |
| Tool call | `tool_call`, `tool_call_update` | Stable | C, X, O | |
| File diff | Tool content `diff` | Stable | C, X, O | Show the path only |
| Command output, live | `_meta.terminal_output` or `terminal_output_delta` | Extension | X live, C at the end | Text in the tool content (C, O) |
| Image from the agent | `image` content block | Stable | C, X, O | `resource_link`, or a path in the text |
| Usage and context | `usage_update` | Stable | C, X, O | Hide the meter |
| Notice | `notice` | Stable. Needs `session.notices` | C, X | C and X put it in the transcript as text |
| Compaction | `compaction_update`, `compaction_summary_chunk` | Stable. Needs `session.compaction` | C, X (no summary), O | A fake tool call (C, X) or `_meta` marker (O) |
| Retry in progress | `session_info_update` with `_meta` | Extension | O, X | Keep the spinner |
| Turn end | `session/prompt` response, `stopReason` | Stable | C, X, O | |
| Turn failure | JSON-RPC error on `session/prompt` | Stable | C, X, O | |
| Steer | `_session/steering` | Extension | C, X, O | Queue, or stop and send |
| Fork | `session/fork` | Draft | C, X, O | New session with a copied summary |
| Edit an earlier message | `session/rewind` | Draft, v2 only | C, X | Fork before that message |
| Child agent | `subagent_update` and the child's own updates | Stable. Needs `subagents` | C, X | Normal tool calls. O: own extension |
| Commands menu | `available_commands_update` | Stable | C, X, O | No menu |
| Suggested next prompt | `prompt_suggestions_update` | Draft | C, X | None |

## 2. What to declare in `initialize`

**[Inference]** Recommended set for v1. Everything outside `_meta` is in the [stable schema](https://agentclientprotocol.com/protocol/v1/schema).

```json
{
  "clientCapabilities": {
    "elicitation": { "form": {}, "url": {} },
    "plan": {},
    "subagents": {},
    "session": { "compaction": {}, "notices": {}, "configOptions": { "boolean": {} } },
    "_meta": {
      "terminal_output": true,
      "terminal_output_delta": true,
      "opencode/child-session-updates": true
    }
  }
}
```

- Declare a capability only when the UI for it exists. A declared form that never gets an answer blocks the agent.
- `configOptions.boolean` lets agents send on/off settings, such as a fast mode. Without it they must not.
- `elicitation: {}` means no mode at all. Name each mode ([elicitation](https://agentclientprotocol.com/protocol/v1/elicitation)).
- Leave out `fs` and `terminal`. I found no use of the `terminal/*` client methods in the three agents, and ACP v2 removes them.
- Drafts to add behind a flag: `session.cursors` (fork at a message) and `session.tokenUsage`.
- The adapters also have many extensions for JetBrains AIR. They are sent only to that client. Do not depend on them, and do not claim to be AIR.

## 3. Permission requests

Source: [tool calls](https://agentclientprotocol.com/protocol/v1/tool-calls), [security](https://agentclientprotocol.com/protocol/v1/security).

### Fields

| Direction | Content |
| --- | --- |
| Agent to client | `sessionId`, `toolCall` (an update for a tool call: `toolCallId` plus any of `title`, `kind`, `status`, `content`, `locations`, `rawInput`), `options[]` of `{optionId, name, kind}` |
| Client to agent | `outcome: selected` with one of the offered `optionId`s, or `outcome: cancelled` |

Option kinds are `allow_once`, `allow_always`, `reject_once` and `reject_always`. The kind is a hint for icon and colour. It does not define the scope.

There is no feedback text, time limit, default option or reason field in v1. ACP v2 adds a title and description.

### Labels

The agent writes every label.

| Agent | Labels |
| --- | --- |
| Claude | "Yes", "Yes, and don't ask again for npm test commands", "Yes, allow all edits during this session", "No". The middle option is missing when Claude cannot describe its whole effect. |
| Codex, command | "Yes, proceed", "Yes, and don't ask again for this command in this session", "Yes, and don't ask again for commands that start with ...", "No, continue without running it", "No, and tell Codex what to do differently" |
| Codex, network | "Yes, and allow this host for this conversation", "... in the future", "No, and block this host in the future" |
| Codex, files | "Yes, proceed", "Yes, and don't ask again for these files", "No, and tell Codex what to do differently" |
| Codex, sandbox access | Four options, **two of them `allow_once`**: this turn, this turn with strict review, this session, or continue without |
| OpenCode | "Allow once", "Always allow" (only when it can be saved), "Reject" |

Sources: Claude [options](https://github.com/agentclientprotocol/claude-agent-acp/tree/main/src/permissions), Codex [options.ts](https://github.com/agentclientprotocol/codex-acp/blob/main/src/permissions/options.ts), OpenCode [permission.ts](https://github.com/anomalyco/opencode/blob/HEAD/packages/cli/src/acp/permission.ts).

So the design needs a vertical list or wrapping buttons that take long labels, not one button per kind.

### What is shown with the request

| Agent | Command | Diff | Reason |
| --- | --- | --- | --- |
| Claude | Full command in `title` and `rawInput` | In the request | Not sent to an ordinary v1 client |
| Codex | `rawInput.command` and `cwd` | **Not in the request.** Only paths. The diff is in the earlier `tool_call` with the same `toolCallId` | Not sent to an ordinary v1 client |
| OpenCode | In the tool call | In the request, when it can build a preview | Optional text |

The card must therefore merge the request with the stored tool call. Codex skips the diff of a very large file ([FileChangeReporter.ts](https://github.com/agentclientprotocol/codex-acp/blob/main/src/tool-calls/reporters/FileChangeReporter.ts)), so a card with only a path is a real state.

### What the UI may promise

- The agent runs the action and honours the answer. ACP calls permission requests [advisory](https://agentclientprotocol.com/protocol/v1/security). The app can say "you allowed this". It cannot say "this is blocked".
- Saved "always" rules live in the agent. ACP has no way to list or remove them, so do not offer a "manage saved approvals" screen for them **[Inference]**.
- Treat the title as text written by the agent. Build the heading from the kind, paths and content, and show commands in full.
- Reveal hidden and right-to-left characters in commands and paths.
- The app may answer by itself, following the user's settings. It must not decide on the title or label alone.
- Requests can still arrive in "bypass permissions" mode. Claude keeps some safety checks.

### Cancel

- On Stop, the client sends `session/cancel` and **must** answer every open request with `cancelled`.
- There is no `cancelled` tool status on the wire. The client marks unfinished calls itself.
- Keep accepting updates until the prompt returns `stopReason: cancelled` ([prompt turn](https://agentclientprotocol.com/protocol/v1/prompt-turn)).
- Rejecting and dismissing differ. In Claude, "No" lets the turn go on, and `cancelled` aborts the tool. In Codex, "No, continue without running it" goes on, and "No, and tell Codex what to do differently" stops the operation.

## 4. Questions to the user

### The message

`elicitation/create` is stable since 2026-07-24 ([spec](https://agentclientprotocol.com/protocol/v1/elicitation), [RFD](https://agentclientprotocol.com/rfds/elicitation)).

| Part | Content |
| --- | --- |
| Scope | `sessionId` and optional `toolCallId`, or `requestId` for something outside a session, such as sign-in |
| Form | `message` and `requestedSchema`, a flat object |
| Field types | Text (length, pattern, format, default), single choice (value, title, description), multiple choice (min and max items), number, integer, yes/no |
| Per field | `title`, `description`, and whether it is required |
| Link | `url`, `elicitationId`, `message` |
| Answer | `accept` with content, `decline`, or `cancel` (dismissed) |

Rules for the UI:

- Say which agent asks. Always show a way to decline and a way to close.
- Let the user review all answers before sending.
- Forms must not ask for secrets. There is no password field.
- Answers cannot contain images or files. T3 Code saves attachments and sends their paths as text.
- An unknown field type needs an error reply, not a blank form.

### What each agent does

| | Claude | Codex, blocking | Codex, async | OpenCode |
| --- | --- | --- | --- | --- |
| Source tool | `AskUserQuestion` | `request_user_input` (Plan mode) | `request_user_input_async` | Question tool |
| Agent waits | Yes | Yes | **No** | Yes |
| Required fields | None | All | None | As the question says |
| "Other" answer | Extra text field `question_<n>_custom` | "None of the above" plus a note field | Free text accepted | Extra field `<key>_custom` |
| Decline | Counts as skipped, work goes on | Empty answers | Told to a running turn, ignored later | Question cancelled |
| Close | Stops the tool | Empty answers | Same as decline | Question cancelled |
| No form support | Tool switched off, asks in text | **Empty answers, silently** | Questions as a normal message | Model told to go on without an answer |

Sources: Claude [elicitation.ts](https://github.com/agentclientprotocol/claude-agent-acp/blob/main/src/elicitation.ts), Codex [CodexElicitationHandler.ts](https://github.com/agentclientprotocol/codex-acp/blob/main/src/CodexElicitationHandler.ts) and [async questions](https://github.com/agentclientprotocol/codex-acp/blob/main/docs/async-questions.md), OpenCode [ACP docs](https://opencode.ai/docs/cli/acp).

Details that change the design:

- **The "Other" field arrives as a separate text field.** Without special handling, a question with four choices shows as two unrelated fields. The key ending in `_custom` is the only sign for an ordinary client, and this is a habit of the adapters, not a rule in ACP **[Inference]**.
- **Time limit.** A Codex question can carry `_meta.codex.autoResolutionMs`. After that time Codex goes on without an answer. Show a countdown and an "expired" state.
- **Async question.** The same text also appears as a normal message, so avoid showing it twice. The form stays open after the turn ends. A late answer can start new work that no message of the user started.
- **Option previews.** Claude can attach a preview to a choice, but only under `_meta`.
- **Claude also uses forms for other things:** a refused request ("Retry with another model?") and questions from MCP servers.

### Link requests

- The UI must show the full address and the host, get consent, and open the page in a normal browser. It must not load the page before that.
- `accept` means "the user agreed to open it", not "done". `elicitation/complete` may follow. Design a "waiting for you in the browser" state with a manual way out.
- Claude uses this for MCP server sign-in. Codex passes on requests from MCP servers. OpenCode does not support it.
- If an agent on a remote server starts a sign-in that returns to `localhost`, the browser on the laptop cannot reach it. 02-connections.md, section 7, covers this.

### Agents without questions

**[Inference]** Two fallbacks, in this order:

1. The agent asks in plain text and the user replies. This works everywhere and needs no UI.
2. An `ask_user` tool on our own gateway. The app sees the call at its own gateway and draws the same question card.

Limits of the second one:

- The agent shows it as a normal tool call, which the app should hide or link to the card.
- Some agents ask permission before the call. That gives two cards for one question.
- A slow answer can hit the agent's time limit for tools. I did not test this. A safer form returns at once and sends the answer later as a message.
- Do not offer it to agents that have their own question tool.

## 5. Plans

Source: [agent plan](https://agentclientprotocol.com/protocol/v1/agent-plan).

| Message | Content | Rule |
| --- | --- | --- |
| `plan` | `entries[]` of `{content, priority, status}`. Status: `pending`, `in_progress`, `completed` | Each update replaces the whole list |
| `plan_update` | `planId` plus either `entries` or markdown `content` with an optional `path` | Several plans can exist. Each update replaces that plan |
| `plan_removed` | `planId` | Remove it |

| | Claude | Codex | OpenCode |
| --- | --- | --- | --- |
| To-do list | Yes. One more per child agent | Yes. Priority is always medium | **No plan messages in the code I read** |
| Written plan | Markdown, after approval | Markdown, streamed while written | No |
| Approval | "Approve Plan" | "Implement this plan?" | No. Plan is only a mode |
| Plan text in the request | In `content` | In `rawInput.plan` | |
| Yes options | "Yes, and use auto mode", "Yes, auto-accept edits", "Yes, manually approve edits", sometimes "Yes, and bypass permissions" | "Yes, implement this plan" | |
| No option | "No, keep planning". The turn then ends | "No, and tell Codex what to do differently" | |

Sources: Claude [plans.ts](https://github.com/agentclientprotocol/claude-agent-acp/blob/main/src/plans.ts) and [interaction.ts](https://github.com/agentclientprotocol/claude-agent-acp/blob/main/src/tool-calls/reporters/interaction.ts), Codex [plans](https://github.com/agentclientprotocol/codex-acp/blob/main/docs/plans.md) and [PlanReviewReporter.ts](https://github.com/agentclientprotocol/codex-acp/blob/main/src/tool-calls/reporters/PlanReviewReporter.ts).

- Claude's "Yes" also picks the permission mode for the work that follows. The mode shown in the composer must change after the answer.
- "Change the plan" has no field. Design it as: reject, then focus the composer **[Inference]**.
- Hide priority. It carries little information **[Inference]**.

## 6. Images, files and other media

Source: [content](https://agentclientprotocol.com/protocol/v1/content). The same blocks are used in prompts, replies and tool results: `text`, `image` (base64 data, type, optional `uri`), `audio`, `resource` (embedded text or bytes), `resource_link` (address, name, size).

### From the user

The agent declares `promptCapabilities` with `image`, `audio` and `embeddedContext`. Text and links always work.

| | Claude | Codex | OpenCode |
| --- | --- | --- | --- |
| Images | Yes | Yes, but an error if the current model reads only text | Yes |
| Audio | Error | Dropped | Ignored |
| PDF as bytes | Yes | Sent as raw base64 text, so not useful | Passed on to the model as a file |
| Link to a file | Becomes a text link. The agent must open the file itself | Same idea | Attached when it can read the file |

- A path works only if the file is on the machine where the agent runs. For a remote agent, upload first **[Inference]**.
- Check the image against the current **model**, not only the agent.

### From the agent

| Case | What arrives |
| --- | --- |
| Claude reads an image file, or an MCP tool returns one | Image data in the tool result |
| Claude reads a PDF | Text such as `[document: application/pdf, 2.4 MB]` |
| Codex looks at an image | **Only a link whose address is a bare path**, no data |
| Codex generates an image | Image data plus the rewritten prompt. If there is no data, only `rawOutput.savedPath` |
| Codex gets an image from an MCP tool | **No `content` at all.** The whole MCP result is in `rawOutput.result` |
| OpenCode tool returns an image | Image data. Other media is dropped |

Sources: Codex [ImageViewReporter.ts](https://github.com/agentclientprotocol/codex-acp/blob/main/src/tool-calls/reporters/ImageViewReporter.ts), [ImageGenerationReporter.ts](https://github.com/agentclientprotocol/codex-acp/blob/main/src/tool-calls/reporters/ImageGenerationReporter.ts), [McpToolReporter.ts](https://github.com/agentclientprotocol/codex-acp/blob/main/src/tool-calls/reporters/McpToolReporter.ts), OpenCode [tool.ts](https://github.com/anomalyco/opencode/blob/HEAD/packages/cli/src/acp/tool.ts).

**Screenshots.** There is no "screenshot" message. A screenshot reaches the chat as an image only when the tool returns the image. If a script saves `shot.png`, the chat gets a path in text. The app can turn paths inside the project into previews, and must fetch them from the server for remote agents **[Inference]**.

**Loading rules** ([security](https://agentclientprotocol.com/protocol/v1/security#uris-and-remote-resources)):

- Show images from `data`. Do not load a web address without a user action, because the request itself can leak data. This also covers images in Markdown.
- Do not run scripts in SVG files.
- Do not read files outside the session's folders without a user action.
- So the image component needs a "not loaded, click to load" state.

**Size limits.** I found none in the v1 docs or the proposals. T3 Code sets its own: 10 MiB per image, 80 MiB of images per message, 100 files, 50 MiB for other files ([composer.md](https://github.com/pingdotgg/t3code/blob/main/docs/user/composer.md)).

## 7. Streaming and the shape of a turn

A turn is one `session/prompt` request. Updates stream in, and the response ends it ([prompt turn](https://agentclientprotocol.com/protocol/v1/prompt-turn)).

| `stopReason` | What to show |
| --- | --- |
| `end_turn` | Nothing |
| `cancelled` | "Stopped" |
| `max_tokens` | "Reply cut off", with Continue |
| `max_turn_requests` | "Step limit reached", with Continue |
| `refusal` | "The agent refused". Mark that message as not part of the context any more |

I found `refusal`, `max_tokens` and `max_turn_requests` in Claude. In the Codex code I found only `end_turn` and `cancelled` being set on v1. Its other failures arrive as errors.

### Text and thinking

- Text is Markdown. Turn off raw HTML, and do not run diagrams automatically.
- `messageId` on chunks is optional. The same ID means the same message.
- Do not reserve space for thinking. Recent Claude models often send none.

### Tool calls

- Kinds: `read`, `edit`, `delete`, `move`, `search`, `execute`, `think`, `fetch`, `switch_mode`, `other`. MCP tools are often `other` or `execute`, so show a generic row well.
- Statuses: `pending`, `in_progress`, `completed`, `failed`. Add your own "waiting for you" and "stopped" **[Inference]**.
- `content` in an update replaces the whole earlier list.

### Diffs

A diff is `{path, oldText, newText}`. There are no line numbers.

- Claude's edit diffs hold only the changed snippet. A new file starts as "all added" and is replaced by the real diff afterwards.
- Codex sends one diff per changed block, so one file can have several.
- OpenCode sends whole files when the tool ends.

So do not print line numbers from this data. For a true "all changes" view, use Git in the working folder **[Inference]**.

### Command output

The standard `terminal/*` methods make the **client** run the command. None of the three uses them. They run commands themselves and stream output through an extension in `_meta`: `terminal_info`, `terminal_output` or `terminal_output_delta`, and `terminal_exit`.

| Agent | Behaviour for an ordinary client |
| --- | --- |
| Codex | Streams live. **It uses the extension even if the client did not ask for it**, so a client that ignores it shows commands with no output ([ClientCapabilities.ts](https://github.com/agentclientprotocol/codex-acp/blob/main/src/tool-calls/ClientCapabilities.ts), [AcpToolCallRenderer.ts](https://github.com/agentclientprotocol/codex-acp/blob/main/src/tool-calls/AcpToolCallRenderer.ts)) |
| Claude | Output comes once, at the end. Without the extension it is a code block |
| OpenCode | Text in the tool content |

The terminal view is read-only. The user cannot type into it.

### Usage, notices, errors and retry

- **Context:** `usage_update` has `used`, `size` and an optional `cost`. Claude and OpenCode send cost, Codex does not. The parent's cost already includes its children, so do not add them up.
- **Tokens per turn:** a deprecated `usage` field on the prompt response, still sent by all three. The replacement, `token_usage`, is a [draft](https://agentclientprotocol.com/rfds/token-usage).
- **Account limits:** [`quota/status`](https://agentclientprotocol.com/rfds/quotas-and-limits) is a draft from December 2026. Claude and Codex advertise it. The draft lists OpenCode as having no structured quota.
- **Notices:** `{severity, title, description}`. They are live only and missing after a reload.
- **Errors:** a failed turn is an error on the prompt: `-32000` sign-in needed, `-32002` not found, `-32603` internal, and draft `-32003` quota reached. Map sign-in to a "Sign in" button and quota to the reset time.
- **Retry:** no standard message. OpenCode sends the attempt number, the time of the next one and the error in `_meta["opencode/retry"]` ([docs](https://opencode.ai/docs/cli/acp)). Codex sends an error with `willRetry` in its own `_meta`. Claude gives typed retries only to AIR.

### Output outside a turn

Background child agents, background commands and late answers to Codex can all send updates after the turn has ended. V1 has no "the main session is running again" message. The chat needs a quiet "background activity" state, separate from the turn spinner **[Inference]**.

## 8. Queue, steer, stop, edit, fork, compact

### Queue and steer

V1 says to send the next prompt after the turn ends. A second prompt during a turn gives:

| Claude | Codex | OpenCode |
| --- | --- | --- |
| Queued in the agent | Waits until the first one ends ([source](https://github.com/agentclientprotocol/codex-acp/blob/main/src/CodexAcpServer.ts)) | Error: "Session already has an active ACP prompt" ([turn.ts](https://github.com/anomalyco/opencode/blob/HEAD/packages/cli/src/acp/turn.ts)) |

**[Inference]** Keep the queue in the app and send one prompt at a time. Then every agent behaves the same, and the user can edit, reorder and remove queued messages. A message already given to the agent cannot be taken back.

**Steer** adds a message to the running turn. It is the extension `_session/steering`, advertised at `initialize._meta.steering.supported`. All three support it ([Codex steering](https://github.com/agentclientprotocol/codex-acp/blob/main/docs/steering.md)).

- The reply is `injected`, `startedNewTurn` or `promptRequired` (no turn was running, send it normally). Set `idleBehavior: "promptRequired"` so that the app stays in control.
- Claude reads the message at the next tool step, and not while a permission or question is open. Show "will be read at the next step".
- Hide the Steer option for agents that do not advertise it. Their alternative is stop and send.

### Stop

- Stop is a request. Show "Stopping" until the prompt returns.
- Background work can go on after Stop, in Claude and in Codex. Offer to stop it separately where the agent allows it.

### Edit an earlier message, and fork

| Way | Status | Notes |
| --- | --- | --- |
| [`session/rewind`](https://agentclientprotocol.com/rfds/session-rewind) | Draft, v2 only | Same session, history removed. Leaves files unchanged |
| [`session/fork`](https://agentclientprotocol.com/protocol/v1/draft/session-fork) with a [cursor](https://agentclientprotocol.com/rfds/session-cursors) | Draft, works on v1 | New session. Claude and Codex offer cursors. There is none for the first message |
| `session/fork` of the whole session | Draft | All three. The only option in OpenCode |
| New session with copied text | Always | Loses the agent's own context |

- On v1, "edit" creates a second session. The UI should show one chat with versions, or say that a new chat starts **[Inference]**.
- **Files are never restored by the agent.** If the app offers "also undo file changes", it needs its own Git checkpoints.

### Compaction

Started by the agent, or by the user with `/compact` where it is offered. `compaction_update` has `in_progress`, `completed`, `failed` or `cancelled`. Claude and OpenCode add a summary and Codex does not. Draw it as a divider in the chat with an optional "Show summary". Claude can also compact an idle session.

## 9. Child agents and delegation

### Child agents that belong to the agent

Stable since 2026-11-20, for clients that declare `subagents` ([spec](https://agentclientprotocol.com/protocol/v1/subagents)).

| Message | Content |
| --- | --- |
| `subagent_update` on the parent | Child `sessionId`, `title`, `description`, `cwd`, whether it can be cancelled, and its state |
| State | `running`, `requires_action`, `idle` (with stop reason or error), `unknown` |
| Updates with the child's `sessionId` | Its own transcript, tool calls, plan and usage |
| Permissions and questions with the child's `sessionId` | Must be answered by the user |
| `session_message` | What parent and child said to each other |

Rules:

- The user cannot send a prompt to a child, or change its model. They can stop it, only if it says so.
- Children can have children.
- A child can run after the parent's turn ends.
- Never show `unknown` as running.
- `session/list` leaves children out, so they do not belong in the sidebar.

| Claude | Codex | OpenCode |
| --- | --- | --- |
| Full support ([docs](https://github.com/agentclientprotocol/claude-agent-acp/blob/main/docs/subagent-sessions.md)) | Full support ([docs](https://github.com/agentclientprotocol/codex-acp/blob/main/docs/subagent-sessions.md)) | Not supported. Child updates are mixed into the parent, marked with `_meta["opencode/child-session"]`. With `opencode/child-session-updates` declared, they come as a separate notification |

An approval from a child must be visible in the parent chat, with the child's name. Otherwise the work stops and the user does not see why.

### Our own `delegate_task`

**[Inference]** Yes, a client can offer this. No ACP feature is needed:

1. The app passes its own MCP server in `session/new`, as 02-connections.md plans.
2. The agent calls `delegate_task` with a task, and optionally an agent, model and machine.
3. The app starts a normal ACP session on that machine.
4. The tool returns a task ID at once. The parent reads the result later with a second tool, or the app sends the parent a message when the child ends.

| | Child agent of the agent | Our delegated chat |
| --- | --- | --- |
| Agent and model | Same agent | Any |
| Machine | Same machine | Any connected server |
| User can write to it | No | Yes |
| Who draws the link | ACP gives it | The app must join the tool call to the chat |
| Files | Shared, or a worktree made by the agent | On another machine: only what Git has. Uncommitted changes stay behind |

Risks: long calls can time out, a child can delegate again without end, and a child must not get more rights than its parent. The app must enforce these limits itself.

T3 Code ships this. Its [tool](https://github.com/pingdotgg/t3code/blob/main/apps/server/src/mcp/toolkits/orchestrator/tools.ts) returns a `taskId`, with `task_status` and `task_cancel` next to it. The agent is told not to poll, because the end of the child wakes it.

## 10. T3 Code as a worked example

Facts from its docs and source, for ideas only.

| Topic | What it does | Source |
| --- | --- | --- |
| Protocol | Tries v2 first, then v1 | [providers-acp.md](https://github.com/pingdotgg/t3code/blob/main/docs/user/providers-acp.md) |
| Permissions | One app-wide mode per chat (Supervised, Auto-accept edits, Auto, Full access). For registry agents the app answers requests by that mode | [permission-modes.md](https://github.com/pingdotgg/t3code/blob/main/docs/user/permission-modes.md) |
| Approval card | One main "decline" and one main "accept" button, the rest in a "more" menu. Uses the provider's labels when there are any | `ComposerPendingApprovalActions.tsx` |
| Feedback | With Claude, a reply during an approval declines it and passes on the text | permission-modes.md |
| Dead requests | "Provider process is gone. Interrupt or restart the run to respond." | `TimelinePendingApprovalRow.tsx` |
| Follow-ups | A setting for Queue or Steer. Queued messages have Edit, Remove and Send now | [composer.md](https://github.com/pingdotgg/t3code/blob/main/docs/user/composer.md) |
| Edit from here | "Revert and keep changes" or "Revert files too". For ACP agents the next turn starts a fresh session with the kept history | composer.md, providers-acp.md |
| Quiet mode | Hides tool calls. Approvals, questions and errors stay visible | composer.md |
| Children | Delegated chats accept messages. The agent's own children are read-only | [subagents.md](https://github.com/pingdotgg/t3code/blob/main/docs/user/subagents.md) |

Ideas worth taking **[Inference]**: the dead-request state, never hiding approvals in a quiet mode, and different treatment for the two kinds of children. Putting extra options behind a menu is weaker for us, because Codex has options there that change the meaning.

### States the mockups need

| Component | States |
| --- | --- |
| Permission card | Command, diff, path only, network, sandbox access. Long labels, 5 options. From a child. Answered, withdrawn, agent gone |
| Question card | One choice, several, free text, choice plus "Other", 3 questions at once. Countdown, expired, skipped, still open after the turn |
| Link card | Ask to open, waiting, done, failed |
| Plan | To-do list, written plan while streaming, approval, approved, rejected |
| Tool row | Pending, running, waiting for you, done, failed, stopped. No output |
| Image | Loaded, path on a remote server, blocked web address, missing file |
| Turn | Working, thinking, retrying in N seconds, stopping, stopped, cut off, refused, failed, sign-in needed, limit reached |
| Composer | Idle, running with queue or steer, queued items, image not supported by the model |
| Child agent | Running, needs you, done, failed, unknown. Read-only, or can be written to |
| Chat | Background activity, compacting, compacted, notice |

## 11. Not verified

- **No agent was run.** Real payloads, order and timing can differ from the code.
- **Released versions.** I read the main branches. The registry versions may lack recent changes.
- **OpenCode builds.** The repo has a TypeScript and a Rust ACP server. I read the TypeScript one and did not check which one the registry binary contains.
- **Cursor, Gemini CLI and all other agents.** I did not read their ACP code. Assume only the baseline for them: text, tool calls and permissions. Test each one.
- **Time limits for long MCP tool calls** in each agent. This decides whether `ask_user` can block.
- **Whether agents ask permission before calling `ask_user` or `delegate_task`**, and whether it can be allowed in advance.
- **Image and message size limits** of each agent. I found none in ACP.
- **Codex stop reasons** other than `end_turn` and `cancelled` on v1. I searched the code, but did not follow every path.
- **Which models accept the PDFs** and other binary files that OpenCode passes on.
- **Late output.** I did not observe how often updates arrive after a turn ends.
