# Real agents: contract

Step 2 of the [speed test](speed-test.md). It answers two questions: **do real agents work through our server and app, whichever agent it is, and does it stay fast?**

This page is the agreement between the server and the app. It adds to the contract of the speed test, and everything there still applies, above all the safety rules and the pass marks. If a part needs something different, change this page first.

The protocol is [ACP v1](https://agentclientprotocol.com). Reports [01](research/01-acp.md) and [07](research/07-chat-protocol.md) explain how the agents behave.

## Results

**Yes, real agents work, and the same code runs all of them.** Tested on 31 December 2026 on an Apple M4 Pro with macOS 26.5.1, through the real server, with small tasks in an empty folder. The three ran at the same time, so the times are only a guide.

| | Claude | Codex | OpenCode |
| --- | --- | --- | --- |
| Adapter or program | claude-agent-acp 0.120.1 | codex-acp 2.18.0 | installed version, `opencode acp` |
| Reads a file | Yes | Yes | Yes |
| Changes a file after approval | Yes | Yes | Yes |
| A refused file change doesn't happen | Yes | Yes | Yes |
| Shell command `touch` | Ran without asking | Blocked by its own sandbox | Asked, and was refused |
| Stops | 24 ms | 26 ms | 13 ms |
| Leaves no process behind | Yes | Yes | Yes |
| Continues after a restart | Yes | Yes | Yes |
| Lost or repeated events | 0 | 0 | 0 |
| Agent ready for the first task | 0.6 to 3.7 s | 6.2 s | 2.1 s |
| Memory of the agent's processes | 430 MB | 334 MB | 1,320 MB |

**What we learned**

- **The agent's own settings decide a lot.** Claude ran the command without asking because its settings allow commands inside its own sandbox. OpenCode asked only because the test folder held rules that tell it to.
- **Our part is small.** In later messages, the server needed 4 to 15 ms before the agent got the message, and 3 to 11 ms to save the first text. The rest is the agent.
- **Agents are heavy.** They need far more memory than ADE itself, so the limit of 4 at a time matters.
- **An agent can add its own text.** With Claude's Remote Control turned on in its settings, each session starts with a link to claude.ai, and the session can also be followed there.

Not tested with real agents: the app's own screens, several approvals at once, long sessions, and being signed out. The pretend agent covers the first two.

## Included

Start a session in a folder, send a task, read the answer as it arrives, see tool calls, approve or refuse, stop, and continue later.

**Left out for now:** questions from the agent, plans, images, model choice, a message queue, MCP servers, installing agents, and other machines.

## Agents

- `ade-daemon --agents <file>` turns agents on. Without it, no agent can start. It can't be used together with `--bench`.
- The file says how to start each agent. The app can't change it, or send a command of its own.

```json
{
  "claude": { "name": "Claude", "command": "node", "args": ["/path/to/claude-agent-acp/dist/index.js"], "askMode": "default" },
  "opencode": { "name": "OpenCode", "command": "opencode", "args": ["acp"] }
}
```

- **No code is written for one particular agent.** Everything that differs is in this file. `askMode` is the id of the agent's mode that asks for approval. It is optional, because some agents have no modes.
- `agents/` in this repository holds the pinned versions of the adapters that need one (Claude and Codex), with one lockfile. Install them with scripts turned off.
- `ADE_AGENTS` gives the path of the file to the desktop shell, which passes it on.
- The server starts one process for each session, when it is first needed, and at most 4 at a time. To make room, it ends the agent that was idle for the longest time. That session can continue later. It talks over standard input and output.
- `crates/ade-daemon/examples/fake_agent.rs` is a pretend agent that speaks ACP. All automatic tests use it. **No automatic test starts a real agent**, because that costs money and uses an account.

## Safety rules

- **The agent never gets our token.** Remove every `ADE_*` variable from its environment. Another program of the same user may be able to read the server's own environment, so the server refuses `ADE_TOKEN` together with `--agents`. It makes its own token and gives it to the app in the ready line, through a pipe that only the app reads. Give it no open files except its own three streams.
- **It asks first.** After the session is made, set the agent's mode to `askMode`, and check that it took effect. Do this before every message, because an answer such as "allow all edits" can change the mode. That answer therefore counts only until the next message. If it didn't, show a notice and send no task. Never use a mode that skips approvals. Without `askMode`, show the notice "<name> decides by itself when to ask" in the first turn.
- Say plainly in the documentation that approval rules saved in the agent's own settings still apply, and that the agent has the rights of the user's account.
- The folder must be an absolute path of an existing folder. Resolve links first. Refuse the home folder itself, and every folder that contains it.
- Everything from the agent is untrusted: text, titles, labels, paths. Show it as text. Make control characters and right-to-left marks visible in commands and paths.
- An approval always shows the full command or change. If it is too long to show at once, say so and offer the rest. Never cut it silently.
- Limit one message from the agent to 32 MiB, and what waits in memory. A broken or endless message ends that agent, not the server.
- Agent errors go to standard error, at most 64 KiB for each process, and never into the database.
- Stop ends the whole process group. When the server ends, for any reason that lets it act, no agent stays behind.
- Declare only what we support. No `fs`, `terminal`, `elicitation` or other capability, so the agent doesn't wait for something that never comes.

## HTTP

| Request | Answer |
| --- | --- |
| `GET /agents` | `{agents: {id: string; name: string}[]}`, from the file. Empty without `--agents` |
| `POST /sessions` | Body: `{agent, folder, text}`. Makes the session, starts the agent and sends `text`. Answers `{session}` at once. Later problems arrive as `notice` events. A bad folder or unknown agent is `400` with `{error}` in plain words |

The title is the first line of `text`, at most 80 characters. `project` is the name of the folder. `agent` is any id from the file, not a fixed list. `Session` gets one new field: `live: boolean`, true when it belongs to a real agent.

`GET /sessions/:id/rows/:rowId/output` also gives the full text of an `ask` row.

## WebSocket

| From the app | Meaning |
| --- | --- |
| `{type:"prompt", sessionId, text}` | As before. For a live session it is also sent to the agent. While the agent works or waits, the answer is an `error` and nothing is saved |
| `{type:"answer", sessionId, rowId, optionId}` | Answers an approval. Only an option that the agent offered counts, and only the first answer |
| `{type:"stop", sessionId}` | Cancels the turn. If the agent has not stopped after 10 seconds, its process group ends. Every open approval is answered with `cancelled` |

New events:

```ts
| { kind: "tool_update"; rowId: string; verb: string; target: string }
| { kind: "ask"; rowId: string; title: string; detail: string; detailBytes: number; options: Option[] }
| { kind: "ask_end"; rowId: string; answer: string | null } // the option's id. null: cancelled
| { kind: "notice"; rowId: string; level: "info" | "error"; text: string }

type Option = { id: string; name: string; kind: "allow_once" | "allow_always" | "reject_once" | "reject_always" }
```

New rows:

```ts
| { type: "ask"; title: string; detail: string; detailBytes: number; options: Option[]; state: "open" | "answered" | "cancelled"; answer: string | null }
| { type: "notice"; level: "info" | "error"; text: string }
```

- `detail` is the full command, or the change as a unified diff without line numbers. It holds at most 16 KiB. `detailBytes` is the size of the full text, so the app can tell when there is more.
- The heading of an approval (`title`) is made by the server from the kind of action and the path, such as "Run a command" or "Change src/main.rs". It is not the agent's own title.
- `verb` comes from the ACP kind: Read, Edit, Delete, Move, Search, Run, Think, Fetch, Use. `target` is the path inside the folder, the command, or the agent's title.
- Thinking is not shown or saved.
- Text from the agent can arrive in tiny pieces. The server joins what arrives within 8 ms into one event.

## A turn

1. The user's text becomes a `user` event, and the status becomes `running`.
2. Updates become events. An approval sets the status to `needs_you` until all approvals are answered.
3. At the end, all open text and tool rows are closed and the status becomes `done`.

| End | Notice |
| --- | --- |
| `end_turn` | None |
| `cancelled` | "Stopped" |
| `max_tokens` | "The reply was cut off. Send \"continue\" to go on" |
| `max_turn_requests` | "Step limit reached. Send \"continue\" to go on" |
| `refusal` | "The agent refused" |
| Error `-32000` | "<name> is not signed in". Part two adds the **Sign in** button |
| The process ended | "The agent stopped unexpectedly. Send a message to start it again" |

**Continuing.** A message to a session without a process starts the agent again and picks up its earlier session with `session/resume`, or with `session/load`, whose repeated updates are ignored. If the agent offers neither, say so in a notice.

**After the server restarts,** live sessions that were working get the notice "ADE stopped while the agent was working" and the status `done`. Open approvals become `cancelled`. Made-up sessions are left alone.

## App

- A **New session** button and a small form: agent, folder and task. The shell offers the system's folder picker through the preload script. The page can't read folders by itself.
- `ask` rows: heading, full detail in a fixed-width font, and one button for each option, with the agent's own labels, in a list that can hold long labels. Buttons stop working after a click, until the server answers or reports an error. No shortcut answers an approval.
- `notice` rows, and a **Stop** button while the agent works.
- The composer keeps the text when the server refuses a message.
- The session list shows which sessions need you.
- Test ids: `new-session`, `new-session-folder`, `new-session-text`, `new-session-start`, `stop`, and on each approval button `ask-option` with `data-option-id` and `data-option-kind`.

## Part two: signing in, for every agent

**Built after the parts above work.** One flow works for all agents, because it uses only what ACP defines ([authentication](https://agentclientprotocol.com/protocol/v1/authentication)). There is no code for one particular agent. All 41 agents that the ACP registry could check on 31 December 2026 offer at least one of these two types:

| Type | Examples | What ADE does |
| --- | --- | --- |
| `agent`, also when no type is given | Codex, Cursor, Gemini CLI, goose | Sends `authenticate` with the method's id. The agent runs its own login, usually in the browser |
| `terminal` | Claude, OpenCode, GitHub Copilot | Runs the same agent command with the method's `args` and `env`, in a terminal that the user sees. Exit code 0 means success. ADE then starts the agent again |

**The flow**

1. ADE starts the agent and reads `authMethods` from its answer to `initialize`. The buttons use the agent's own names and descriptions.
2. If the agent supports `auth/status`, ADE asks it. `unauthenticated` shows **Sign in**. `not_required` shows nothing. For any other answer, or none, ADE lets the user start, and shows **Sign in** when the agent answers with error `-32000`.
3. The user chooses a method, unless there is only one.
4. After success, ADE sends the message that was waiting.
5. **Sign out** appears only when the agent supports `logout`.

**Other computers.** The login runs on the computer that runs the agent, and the user sees its terminal through ADE. A browser login that returns to `localhost` can't finish from another computer. Codex offers a device code for that case, but only to an app that supports link requests (`elicitation.url`), so add those in this part. If an agent offers nothing that works from another computer, say so.

**Rules**

- ADE never reads, stores or sends an agent's credentials. It doesn't open the Keychain or credential files.
- Sign-in starts only after a click in the app.
- The method can't choose the program. ADE uses the command from its own agents file, passes `args` one by one, and never uses a shell.
- Show `args` and `env` before running a terminal method. Refuse variables that change how programs load or connect, such as `PATH`, `DYLD_*`, `LD_*`, `NODE_OPTIONS` and `HTTPS_PROXY`.
- What the user types in the sign-in terminal is never logged or saved, and neither is its output.
- Account names from `auth/status` are for display only. Never log them.
- Open a link only when it is `https`, and show its address first.
- One sign-in at a time for each agent. Cancel, 10 minutes without success, and closing the app stop the whole process group.
- `env_var` is not part of the standard any more. Ignore unknown types. API keys belong to the environment variables feature.
- Automatic tests use the pretend agent. They never sign in anywhere.

[T3 Code's flow for ACP agents](https://github.com/pingdotgg/t3code/blob/HEAD/packages/provider-acp-registry/src/server/auth.ts) works the same way and is MIT licensed. If we adapt its code, keep the licence notice.

## Checks

1. All earlier tests still pass, with and without the pretend agent.
2. With the pretend agent: a normal turn, approvals (allow, refuse, two at once, answered twice, an answer that was not offered), stop during text and during an approval, a crash, a message that is too large, invalid JSON, resume after a restart, no `ADE_*` variables in its environment, no process left behind, and the mode check.
3. A connection that drops during a real turn loses and repeats nothing.
4. The speed test still passes.
5. By hand, with real agents in an empty folder and small tasks, first Claude, then Codex and OpenCode: read a file, change a file with approval, refuse a command, stop, restart and continue.

**Honest numbers:** record the time from sending the task to the first text, split between our code and the agent, and the memory of the agent's process.
