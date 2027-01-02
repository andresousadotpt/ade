# Environment variables: contract

Step 3 of the [build order](README.md#build-order), on one machine. It adds to [chat.md](chat.md), [sessions.md](sessions.md), [real-agent.md](real-agent.md) and [phone.md](phone.md). What those pages say still counts, unless this page says otherwise. The reasons are in [report 19](research/19-environment-and-secrets.md).

## Status

Built on 1 January 2027. Tested with the pretend agent, on a Mac and, since the review, on Linux: 219 Rust tests, 180 unit tests for the app, and 60 checks in the variables suite.

**The security review** by an agent that didn't write the code is done. It found no way in which a whole secret leaves in the clear, and none in which an agent approves its own request. It found nine smaller faults: a stop that many calls could hold back, a long command whose end was easy to miss, a count of changed files that could be old, pieces of a key that an import took for names, output that was cut inside of a value, mixed ways to write a value, approvals that outlived a stop or a changed plain variable, and a secret that could be replaced with a plain one. A second look at the fixes found seven more small ones, such as a long word that ran out of the card, and line breaks inside of Base64 that were written as `%0A`. All are fixed. Two of the last fixes have no test of their own: that many calls at once don't delay an approval, and that a stop counts while the filter is slow.

**The warnings and `ade run` had a review of their own**, also by an agent that didn't write them. It found no way for a page, the phone's door or an agent to read a stored value or to answer a card. It found two ways to mislead the user at the approval: an agent could save a part of its command as a secret, so that the card hid that part, and it could add secrets with names that decide what a program runs. It also found a card that promised too much for short values, a secret of an agent that won over a later one of the user, a filter that could block the server for seconds, and seven smaller faults. A second look at the fixes found a way to guess weak values without a limit, a card that could allow a secret that an agent had put in the place of the shown one, and six smaller faults, such as a reader that stood still and held up the end of the server. All are fixed, and what was fixed is in the text below.

**Tried by hand:** real Claude asked for a made-up secret and used it. Not tried with other agents.

Known gaps:

- When the server is killed with `SIGKILL`, a command that runs lives on. So does a program that leaves its process group on purpose.
- Copies of a value in the buffers of an HTTP request and in the environment of a command can't be wiped.
- When Git can't look at the folder, because it gives an error or takes over 10 seconds, the last count of changed files stays on the card.
- OpenCode's calls of ADE's tools may still show a row of their own.

## The promise

**ADE never sends a secret to an agent. Commands that you approve can use it, and code that they run could reveal it.** Never write more than that in the app, and never "the agent can't see it".

Programs of the same user can look into each other, and an agent is such a program. A separate system user for secrets closes that gap. It is decided, and comes first on the VPS. Until then: test keys only.

## Included

1. Variables and secrets, for one project or for all, in an encrypted store.
2. A clean environment for agents.
3. An agent asks for a secret, and the user types it in the app.
4. An agent asks to run a command with secrets, and the user approves it. The server runs it and removes the values from its output.
5. A page with all variables and their recent use, and the import of a `.env` file.

6. A question before a message with a key in it is sent, and a warning when a known value is in a changed file. See [Warnings](#warnings).
7. `ade run` and `ade secret set` for the user's own terminal. See [In a terminal](#in-a-terminal).

**On several servers:** see [server-variables.md](server-variables.md).

**Later:** answering from the phone, production values, a keeper program of its own, the proxy for web keys.

## Measured with real agents

On 1 January 2027, with a made-up tool server given through ACP (`mcpServers` of `session/new`) and a clean environment:

| | Claude | Codex | OpenCode |
| --- | --- | --- | --- |
| Takes tools over HTTP, with a token | Yes | Yes | Yes |
| Still signed in with a clean environment | Yes | Yes | Yes |
| A tool call of 75 seconds | **Gives up after 60** | Waits | Waits |
| Asks for permission before a tool of ADE | Yes | Yes | No |
| How the tool is called in the request | `name` is `mcp__<server>__<tool>`, title `<server>: <tool>` | Only the id. The `tool_call` before it has the title `<server>: <tool>` and `rawInput` `{server, tool, arguments}` | – |

## Variables

```ts
type Environment = "development" | "staging"
type Variable = {
  id: string; name: string
  kind: "plain" | "secret"
  project: { key: string; name: string } | null   // null: all projects
  environment: Environment | null                 // null: both
  value: string | null                            // only for plain. Never for a secret
  createdAt: number; updatedAt: number
  valueAt: number                                 // since when there is this value, on any computer. 0: nobody knows
  usedAt: number | null                           // secrets only
  unseen: boolean                                 // it came from a terminal, and the user hasn't accepted it
}
```

- **Names:** `[A-Za-z_][A-Za-z0-9_]*`, at most 100 characters. Names that change how programs start or where they connect are refused, for everyone: `PATH`, `HOME`, `SHELL`, `USER`, `LOGNAME`, `TMPDIR`, `IFS`, `ENV`, `BASH_ENV`, `ZDOTDIR`, `NODE_OPTIONS`, `JAVA_TOOL_OPTIONS`, `RUBYOPT`, `PERL5OPT`, `PERL5LIB`, `PERL5DB`, `RUBYLIB`, `NODE_PATH`, `LUA_INIT`, `PHPRC`, `PHP_INI_SCAN_DIR`, `JDK_JAVA_OPTIONS`, `_JAVA_OPTIONS`, `DOTNET_STARTUP_HOOKS`, `MAKEFLAGS`, `GNUMAKEFLAGS`, `MFLAGS`, `RUSTC`, `RUSTDOC`, `RUSTC_WRAPPER`, `RUSTC_WORKSPACE_WRAPPER`, `PSQLRC`, `OPENSSL_CONF`, `OPENSSL_MODULES`, `OPENSSL_ENGINES`, `PROMPT_COMMAND`, `SSH_AUTH_SOCK`, `SSL_CERT_FILE`, `SSL_CERT_DIR`, `NODE_EXTRA_CA_CERTS`, everything that starts with `LD_`, `DYLD_`, `GIT_`, `PYTHON`, `npm_config_`, `XDG_` or `ADE_`, `__CF_USER_TEXT_ENCODING`, and the proxy names. Capital letters don't matter in this check. Such a list is never complete, so a secret that came from a terminal is also marked, see below.
- **Values:** 1 byte to 32 KiB of UTF-8, without a zero. New lines are allowed.
- **The most specific one wins:** project and environment, then project, then all projects with an environment, then all projects. The same name, project and environment exists only once.
- **The project's key** is the real path of the main repository, or of the folder when there is no Git. The server notes it when a session starts. A separate copy has the key of its project. Names don't count, because two folders can have the same one. Neither the agent nor a file in the project can choose the key.

### The store

- Each value is sealed with [`age`](https://crates.io/crates/age) for the key of this machine. The sealed text also holds the variable's id, name, kind, project and environment, and the server compares them after opening, so that swapped entries are noticed.
- The key is in `keys/variables.key` in the data folder, mode 0600, in a folder with mode 0700. It is made on first use, never overwritten, and never shown. If values exist and the key is gone or wrong, the server still starts. The variables are listed with "can't be opened", and only replacing or deleting them works.
- **Why not the Keychain yet:** macOS ties an entry to the signature of the program. Without an Apple account each new build would ask for the password again. So today the encryption helps against a copied database, and not against a program of the same user. The app's words must not promise more.
- In the program a secret is a type of its own that can't be printed, can't be turned into JSON, and is wiped from memory when dropped. No value and no part of one is in a log, an error, an event, a row or a crash message.

| Request | Answer |
| --- | --- |
| `GET /variables` | `{variables: Variable[]; projects: {key; name}[]; broken: string[]; uses: Use[]; programs: string}`. `projects` are those of the sessions. `broken` holds ids that can't be opened. `programs` is the folder of the program `ade` |
| `POST /variables` | `{variables: {name; kind; value; project: string \| null; environment: Environment \| null}[]; replace: boolean}`, 1 to 200, all or none. An entry that exists: `409` with `{error, names}`, unless `replace`. A secret can't be replaced with a plain one: `400` |
| `POST /variables/:id` | `{value?; kind?}`. A secret can't become plain: `400` |
| `POST /variables/:id/accept` | The user says that one from a terminal is right |
| `POST /variables/:id/remove` | `{ok: true}` |

- Each `POST` answers `{ok: true}`. Wrong input is `400` with `{error}`, and an unknown id `404`. An error never repeats what was sent, not even when the JSON is broken.
- `project` must be a key from `projects`, or one that a variable has already. Otherwise `400`.
- There is room for 1,000 variables.
- When one from a terminal that nobody accepted would win over a new one from the app, the answer is `400`. Otherwise an agent could add a value first, and the user's own would never be used.
- A key file with something else in it is kept under another name when the next value is saved, and ADE makes a new key.
- A broken variable counts as missing. ADE never takes a less specific one in its place without a word.

```ts
type Use = { at: number; sessionId: string; agent: string; command: string; names: string[]; exitCode: number | null }  // the last 50 in the answer, 500 in the store
```

After every change, and after every use, all connected desktop apps get `{type: "variables"}` and ask again. It holds no names. Phones don't get it.

## A clean environment for agents

Agents, sign-ins and approved commands no longer inherit the environment of the server. They get:

- `HOME`, `PATH`, `USER`, `LOGNAME`, `SHELL`, `LANG`, `LC_*`, `TMPDIR`, `TZ`, `TERM`, `COLORTERM`, `SSH_AUTH_SOCK`, `XDG_*`, the proxy names, `NODE_EXTRA_CA_CERTS`, `SSL_CERT_FILE`, `SSL_CERT_DIR`, and `__CF_USER_TEXT_ENCODING`.
- For an agent also the names in the new field `env: string[]` of its entry in the file of `--agents`, for someone who signs in with a variable such as an API key. Names that start with `ADE_` are refused there, and the server doesn't start. So Codex's API key method needs `"env": ["CODEX_API_KEY"]`.
- For a session, the **plain** variables of its project for `development`. A change counts from the next start of the agent.

Never a secret. The user's own terminals stay as they are, without the variables of ADE.

## The tools

Each agent that says `mcpCapabilities.http` gets one tool server in `session/new`, `session/load` and `session/resume`. An agent without it works as before.

- The address is `http://127.0.0.1:<port>/mcp` with `Authorization: Bearer <token>`. The token is new for each start of an agent, belongs to one session, and ends with the process. It opens **only** `/mcp`, and the app's token doesn't open `/mcp`. A request with an `Origin` or a wrong `Host` is refused. Not through the phone's door.
- The server's name is `ade_` and 6 random characters, and stays the same for the session. So a project can't bring a tool server with the same name.
- Plain JSON answers, no streams: `GET` is `405`. `initialize` takes the versions `2025-03-26` to `2025-11-25` and otherwise answers with the newest. `ping`, `tools/list`, `tools/call`. Everything else, `server/discover` too, is the error -32601. At most 1 MiB for each request.
- At most 16 calls wait until the session looks at them, in a queue of their own. So they never hold back a stop or an answer of the user. One more gets "ADE is busy. Call this again".
- **Every call answers within 45 seconds**, because Claude gives up after 60. The hidden option `--tool-seconds N` makes this shorter for tests, and never longer.

| Tool | Arguments | Answer, as text |
| --- | --- | --- |
| `list_variables` | `environment?` | The names that this project can use, with their kind. No values |
| `request_secret` | `name`, `reason`, `used_for?`, `environment?` | "DATABASE_URL is available", "The user declined DATABASE_URL", or that the user hasn't answered yet |
| `run_with_secrets` | `shell_command`, `names`, `environment?`, `folder?` | The end of the output with the exit code, "The user did not allow this command", or an id with "waiting" or "running" |
| `command_result` | `id` | The same, for that command. While it is open, this waits as well |

Two more tools, `propose_pull_request` and `propose_reply`, are in [issues.md](issues.md#what-an-agent-can-propose), and `show_page` is in [pages.md](pages.md).

`environment` is `development` when it is missing. The descriptions tell the agent: never ask for a secret in the chat, never print one, and use `run_with_secrets` for a command that needs one.

**When the user hasn't answered after 45 seconds**, the answer says: end your turn, ADE sends a message when there is an answer. The request stays open after the turn. When the user answers, ADE puts a message in the queue of the session: "DATABASE_URL is available", "The user declined DATABASE_URL", or "The command <id> has ended. Call command_result." In the chat it is a small line and not a message of the user. `Waiting`, the `user` row and the `user` event get `from?: "ade"`. It never has a value or output. A queue that is paused stays paused. After a turn that went wrong, the message waits in a paused queue. Each message is there once, and it goes away when the agent has found out with a tool before.

**Permission.** The user must not be asked twice. ADE answers `allow_once` by itself for a request of the agent only when all of this is true: the tool's `name` or title is exactly one of ADE's tools with this session's server name, as in the table above, in the request or in the `tool_call` with the same id; and every argument in `rawInput` is one of that tool. Every name, title and `rawInput` that the agent gave for this call must fit, there must be at least one `rawInput`, and there must be no change of a file. Anything else is a normal approval. The rule has no code for one agent. A `tool` row of such a call is not shown, because ADE's own row says more.

## Asking for a secret

```ts
type SecretRow = { type: "secret"; name: string; reason: string; usedFor: string | null; environment: Environment
                   project: string                   // the name of the session's project
                   state: "waiting" | "saved" | "session" | "declined" | "cancelled"
                   savedFor: { allProjects: boolean; environment: Environment | null } | null }   // only with "saved"
// Events
| { kind: "secret"; rowId: string; name: string; reason: string; usedFor: string | null; environment: Environment; project: string }
| { kind: "secret_end"; rowId: string; state: "saved" | "session" | "declined" | "cancelled"; savedFor: SecretRow["savedFor"] }
```

- If the secret is there already, the tool says so, and nobody is asked. The same request while one is open joins it.
- At most 3 open requests and commands for one session, also counting commands that run, and 30 in an hour.
- `reason`, `usedFor` and commands come from the agent: plain text, hidden characters made visible, at most 500 characters (a command 4,000, and a longer one is refused).
- While something is open the session is `needs_you`, with `waiting: "value"` or `"command"`, also after the turn.
- `RowsPage` gets `open: Row[]`: the rows of this session that wait for a value or an approval, also when they are older than the page. Otherwise a card could be missing after many new messages.
- After the turn, a message of the user starts a new turn at once, also while something is open.
- **Stop** cancels what is open and ends commands that run, and no message from ADE follows. What was allowed for the session must be allowed again. Until the next message, the agent can ask for nothing, also when it works in the background. So does settling the session, unless a turn works or a message waits. A restart of the server cancels too.

`POST /sessions/:id/secrets/:rowId` with `{result: "saved" | "session" | "declined"; value?; allProjects?: boolean; environment?: Environment | null}` answers `{ok: true}`. `409` when it isn't open any more. `404` for an unknown row, and `400` for a value that isn't allowed. No error repeats the value. Without `environment`, it is the one of the row. `null` means both, and the other environment is `400`. It is also `400` when a more specific variable would still win over the new one. With `saved`, an entry with the same name and place is replaced, because the user just typed the new value (it can be there as a plain variable, or as one that can't be opened). `session` keeps the value only in memory, until the session is settled or the server ends, and it wins over every other value. Values never travel over the WebSocket.

## Running a command

```ts
type CommandRow = { type: "command"; command: string; names: string[]; environment: Environment; folder: string   // relative, "" for the session's folder
                    state: "waiting" | "running" | "done" | "refused" | "cancelled"
                    exitCode: number | null; ms: number | null; hidden: number; cautions?: Cautions }
type Cautions = { unseen: string[]; short: string[] }   // names: from a terminal and not accepted, and too short to be removed or with a line that is
// Events. `state` is "running" when it was allowed before, for this session.
| { kind: "command"; rowId: string; command: string; names: string[]; environment: Environment; folder: string; state: "waiting" | "running"; cautions?: Cautions }
| { kind: "command_start"; rowId: string }        // the user allowed it
| { kind: "command_end"; rowId: string; state: "done" | "refused" | "cancelled"; exitCode: number | null; ms: number | null; hidden: number }
```

- A command with the value of any secret in it, in any form that the filter finds, is refused. The user couldn't see all of it. The refusal counts as a request, so that nobody can guess values without a limit.
- Every name must exist as a secret for this session. Otherwise the tool answers with the missing names, and nobody is asked.
- `POST /sessions/:id/commands/:rowId` with `{answer: "once" | "session" | "no"; changes?: number | null}`. `session` allows exactly the same command, names, environment and folder again, until the user stops the agent, the session is settled, the server ends, or one of the values changes, also a plain one.
- `changes` is the `rev` of the session's changed files that the user saw with the command, and `null` without Git. The server looks at the files when the agent asks, and again when the user allows it. When the `rev` isn't the same any more, the answer is `400`, and the row stays open. So a file that changes in the last moment is noticed. Git only knows what it follows: a file that it ignores, or that an agent hid from it, isn't counted. That's why the card always warns.
- When a value is missing by the time of the approval, the answer is `400`, and the row stays open.
- While an approved command runs after the turn, the session is `running`. **Stop** ends it.
- Only the app's token can answer. An agent's "always allow" never counts here.
- The server runs `/bin/sh -c <command>` in the folder, which is opened without following links out of the session's folder. Clean environment, the plain variables, and only the named secrets. No input. Its own process group, which always ends completely, like an agent's.
- At most 30 minutes, then it is ended. The output goes to the row's `outputs`, with the first 64 KiB and the last 960 KiB. The agent gets the last 30,000 characters. Before the command has ended, `GET …/output` is `404`.
- A folder in which a command runs can't be deleted.

**Removing values.** The output goes through a filter before it is stored, sent or given to the agent. It finds the value, and the value as Base64 (both alphabets, all three positions) and hex. In each of them, every character can also be written as in an address (`%2B`, `+` for a space) or as in a JSON text (`\n`, `\u002b`), in any mixture, and also split over two writes. It also finds Base64 and hex that are broken over lines. For a value with several lines it also finds each line. When the output was cut, because the command was stopped, crashed or took too long, the start of a value at its very end goes too, from 3 characters on. Every find becomes `[DATABASE_URL hidden]` and counts in `hidden`. Values and lines under 8 characters are not removed, because that would damage normal text. The app says so when such a secret is saved, and on the card of each command that gets one. The filter also goes over the command in the row and in `Use`.

**What this can't do.** A program that leaves its process group on purpose lives on, as with agents. When the server itself is killed with `SIGKILL`, a command that runs is not ended.

## Warnings

Both warnings prevent accidents. **They can miss a key**, and the app says so. Nothing stops an agent that wants to write a value somewhere.

### A key in a message

- Before a message goes out, the page looks for keys in it. That counts for the composer, the task of a new session, comments on images, and the user's own words in an answer to a question. Nothing leaves the page for this check.
- The rules are in `key-rules.ts`: a part of the rules of [gitleaks](https://github.com/gitleaks/gitleaks) (MIT) for the most common services, and three more: an address with a password in it, a line of a `.env` file whose name says that it is secret, and the same with "password is". A rule also asks for some disorder in the value, so that `sk_test_xxxxxxxxxxxx` and `your-api-key-here` are no keys.
- When something is found, a dialog asks: "This message seems to hold a key". It names the service, and never shows the value. **Save as a secret**, **Send as it is**, or go back.
- **Save as a secret** saves each value with a name that the user can change, and puts the name in the place of the value. Then the message goes out. It is there for the project of the session, or of the folder in the form.
- On a phone there is no way to save a secret, so the choices are **Send as it is** and **Go back**.
- Texts that are not sent are only in the memory of the page.

`POST /variables/found` with `{in: {session: string} | {folder: string}; secrets: {name; value}[]; allProjects: boolean; environment: Environment | null}` answers `{ok: true}`. The server finds the key of the project itself. All are saved, or none. An entry that exists with the same value counts as saved. With another value: `409` with `{error, names}`. It is `400` when a more specific variable with another value would still win. Not through the phone's door.

`GET /folder` also answers `project: string`, the name of the project.

### A known value in the changes

```ts
// In Session. Null: nothing was found
exposed: { files: { path: string; names: string[] }[]; more: number } | null   // at most 20 files
```

- After each look at the changes of a session that a real agent works in, the server searches the changed files for every secret that it can open, of all projects, and for the values that are only for this session. It looks for the same forms as the filter for output, so also for Base64 and hex. It looks at the whole file as it is now, and not only at the new lines.
- It looks again when a file or a secret changes. It reads only the files that changed since the last look. Without a change it reads nothing. With 50 secrets, 500 files of together 64 MiB took 6.9 s the first time on a Linux server, and 2 ms again without a change. One session is searched at a time.
- It doesn't see: values under 8 characters, files that Git ignores or doesn't count as changed, parts of a file after 8 MiB, more than 500 files or 64 MiB, and a value that was committed and then taken out. Without Git it sees nothing.
- The app shows it above the composer: "src/config.ts has the value of DATABASE_URL in it. Take it out before you commit or push." with **See changes** and **Hide**. **Hide** is for these files and names, and something new shows the warning again. The value is never shown by the warning. The phone shows the same, without **See changes**.

## In a terminal

```sh
ade secret set DATABASE_URL          # asks for the value, and hides what is typed
ade run -- pnpm db:migrate           # runs it with the secrets of this project
ade run --only DATABASE_URL --environment staging -- pnpm db:migrate
```

`ade` is a small script at `bin/ade` in the data folder. The server writes it when it starts. The page **Environment** shows the line that adds it to the end of the user's `PATH`. ADE changes no file of the user's shell.

**`ade run` only asks.** A program that an agent starts can also call it, and nothing can tell the two apart. So the server asks in the app each time, runs the command itself, and removes the values from the output. The program `ade` gets only that output. A value under 8 characters is not removed, and neither is such a line of a longer value. The card says so. Because of that:

- The command gets no input. Programs that ask questions don't work with it.
- It is not in the user's own shell. It gets the clean environment of the server, with its `PATH`, and the folder in which `ade` was started. Aliases and variables of that shell are not there.
- `ade` ends with the exit code of the command. When `ade` ends, for example with Ctrl+C, or its connection breaks, the command ends, too. There is no time limit. 8 can run at once.
- Output appears at once, except for its very last characters when they could be the start of a value.

**`ade secret set`** reads the value with the echo turned off, or from a pipe (`ade secret set NAME < file`, without the last new line). A value on the command line is refused, because shells keep it in their history. It is for this project and `development`, unless there is `--all-projects` or `--environment staging` or `both`. It only adds. When the project has a variable with this name already, also a less specific one, it refuses and points to the app. Otherwise an agent could put another value in the place of the user's.

**What came from a terminal is marked**, because an agent can add a secret, too, and some names change what a program does. The card names it, and the page **Environment** asks "Is this yours?" until the user says **Yes** or gives it a new value.

### The door for it

- The file `terminal.json` in the data folder has the port and a token, mode 0600. It is new at each start of the server. The token opens only `secret` and `run` below. They refuse the app's token, an `Origin` and a wrong `Host`. They are not on the phone's port.
- An agent works as the same user, so it can read this file. It can then ask, and it can add a secret with a new name. It can't read or replace a value, and it can't allow anything.
- `ade` waits 5 seconds for the server to show that it is the right one.

| Request | Answer |
| --- | --- |
| `POST /terminal/hello` | `{nonce}`. `{proof}`: HMAC-SHA256 with the token over `ade-terminal-1`, a new line and the nonce, as hex. No token is needed |
| `POST /terminal/secret` | `{folder, name, value, allProjects, environment}`. `{ok: true}`, or `400` with `{error}` |
| `POST /terminal/run` | `{folder, command: string[], only: string[], environment}`. Parts as they come: one byte for the kind, four bytes for the length (big-endian), and the content. Kinds: 1 a word for the user, 2 output, 3 errors, 4 the end as `{"code": number \| null}`, 5 not run, with the reason |

- After a crash, the file is still there, and another program can have the port. So `ade` first asks for the proof, and sends the token or a value only to a server that has the same token, on the same connection.
- At most 3 can wait for the user, and there can be 60 questions in an hour. Each command counts before the server looks for values in it, also one that is refused then. Otherwise someone could guess values without a limit. 60 secrets can be added in an hour. 100 can wait for a "Yes", or 512 KB.
- A command with a value in it is refused. When the value came from a terminal, the answer names the secret, because an agent could block `npm test` like this.
- Only what the card shows is allowed. When another secret in it came from a terminal in the meantime, or one is too short now, the command does not run, and the next card says so.
- When the reader is slow, the command waits, and nothing of its output is lost. After its end, the server waits for a program that left the group only until there was no output for 0.5 s, and at most 2 s or 1 MB. When the server stops, a reader that stands still has one second.
- Without `only`, it takes all secrets of the project and for all projects that fit the environment. At most 20. None, or one that can't be opened: it doesn't run, and says why.

### In the app

```ts
type TerminalRun = { id: string; at: number; command: string; folder: string; project: string; environment: Environment; names: string[]; cautions?: Cautions }
```

- `{type: "runs"}` tells desktop apps to ask again. Phones don't get it. `GET /runs` answers `{runs: TerminalRun[]; allowed: TerminalRun[]}`: what waits, and what may run again. `POST /runs/:id/forget` takes such a one back. `POST /runs/:id` with `{answer: "once" | "again" | "no"}` answers `{ok: true}`, or `409` when it isn't open any more.
- A card at the top right of the window, over everything except a dialog, with the same guards as the card for a command: "Run this with DATABASE_URL?", "A program in a terminal is asking. That can be you, or an agent", the whole command, the folder, the project whose secrets it gets, the environment, and the cautions. A first word with `=` in it is in quotes, because it is a program here and no variable. **Don't allow**, **Allow again**, **Allow once**.
- `again` allows exactly the same command, folder, names and environment until the server ends, one of the values changes, also a plain one, or the user clicks **Stop allowing** on the page **Environment**. It also counts when the files change that the command runs, and the card says so.
- "Recent use" shows it with "In a terminal". The notification says "A terminal: Needs your approval".

## The app

Mockups 31, 32 and 33.

- With several servers, the card for a value says on which one it is saved, and the card for a command which one asks.
- **The cards** take the place of the question card above the composer, with the same guards: no focus when they appear, and no click that was meant for what was there before.
  - Value: "Claude needs DATABASE_URL", "Claude wrote: …", `used_for` as code, a hidden field, a chip with "For acme-api, development" that can change the place, the note, **Save variable**, **Only for this session**, **Decline**.
  - Command: "Run this with DATABASE_URL?", the whole command, which must have been in view to its end before it can be allowed, the folder when it isn't the session's own, "The server runs it, not Claude", "The value is removed from the output". When files have changed: "4 files changed in this session. Code in them could reveal the value", with **See changes**. The count is the live one. Without Git: "Without Git, ADE can't tell which files changed. Code that it runs could reveal the value". Without changes: "Git shows no changed files. Code that it runs could reveal the value". **Don't allow**, **Allow in this session**, **Allow once**. Enter never allows.
- **The note:** "Claude is told only that the variable exists. Commands you approve can use the value, and code they run could reveal it, so use a test value."
- **In the chat**, one line each: "You added DATABASE_URL for acme-api, development", "You declined DATABASE_URL", "Ran pnpm db:migrate with DATABASE_URL", with time, exit code and "1 value hidden". A click shows the output. These rows stay visible when a turn is folded.
- **Session list:** "Needs value" with a key, and "Approve" for a command. Notification: "Needs a value", without the name.
- **The page** is **Environment** in Servers, with the variables of all servers. With several, [server-variables.md](server-variables.md) says what is different. The search of Settings knows the way. The filters are All and the projects. Secrets have **Replace**, plain ones show their value and have **Edit**. Delete asks first. Below is "Recent use" with **Open session**.
- **Add:** name, value, secret or plain, project, environment. It starts as a secret.
- **Checks before saving**, in the app: a value that starts with `sk_live_` or `rk_live_` ("This looks like a live key"), spaces or a new line at the ends, and under 8 characters.
- **Import:** choose, drop or paste a `.env` file. It is read in the page. For a chosen or dropped one, the dialog says its name and its folder. A table with name, secret or plain, and a tick. Values stay hidden. It starts as a secret, except for a few harmless names such as `PORT`, `LOG_LEVEL` and `NODE_ENV`. It says which names exist already. Of lines that it doesn't understand, it shows only the number. Those are also all lines of a key without quotes, and lines that look like the end of one, because their text could be a part of a secret. Afterwards: "Agents can still open the file. Delete it when you no longer need it." ADE doesn't delete it.
- **A typed value** lives only in its field. It is never in the page's stores, drafts, `localStorage`, the cache of sessions or an error, and the field is emptied after saving, and when the card goes away. No spelling check, no autofill. `data-1p-ignore` and the like keep password managers from saving it.
- **The phone** shows the lines, and for an open card: "Answer this on your computer". Its door gets no new request. It warns about a key in a message, and about a value in the changes.

## Test ids

`secret-card`, `secret-value`, `secret-place`, `secret-save`, `secret-session`, `secret-decline`, `command-card`, `command-text`, `command-once`, `command-session`, `command-no`, `command-changes`, `command-long`, `variables-page`, `variable` with `data-name`, `variable-add`, `variable-name`, `variable-value`, `variable-kind`, `variable-project`, `variable-environment`, `variable-save`, `variable-replace`, `variable-remove`, `variable-import`, `import-row`, `import-save`, `variable-use`. For the warnings: `secret-anyway`, `secret-another`, `variable-anyway`, `variable-another`, `variable-remove-sure`, `variable-keep`. For a key in a message: `key-warning`, `key-found`, `key-name`, `key-place`, `key-save`, `key-send`, `key-back`. For the rest: `exposed`, `exposed-changes`, `exposed-hide`, `terminal-run`, `run-command`, `run-once`, `run-again`, `run-no`, `terminal-help`, `allowed-run`, `allowed-stop`, `variable-accept`.

## Checks

- After a run through everything with a known test value, a search in the whole data folder, in the server's standard error, in every WebSocket message, in every HTTP answer and in what the pretend agent received finds no form of it.
- The pretend agent's `printenv` shows no secret and nothing from the server's own environment that isn't in the list above.
- The filter: each form, split at every position, two secrets of which one is a part of the other, and values with several lines.
- The agent's token opens nothing but `/mcp`, and no other session. It ends with the process.
- The speed test's numbers must not change: made-up sessions have no such rows.
