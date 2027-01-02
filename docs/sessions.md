# Sessions on one computer: contract

Step 2 of the [build order](README.md#build-order). The server and the app are built at the same time from this page. It adds to [speed-test.md](speed-test.md), [real-agent.md](real-agent.md) and [phone.md](phone.md). What those pages say still counts, unless this page says otherwise.

## Status

Built on 1 January 2027 and tested with the pretend agent: 141 server tests, 103 unit tests for the app, and the desktop, sign-in and phone suites. Questions, model choice and separate copies also [work with real agents](chat.md#status). **Not tested yet:** the question card on a real phone.

Different from the mockups: system fonts instead of Inter and JetBrains Mono, approvals stay in the chat, and an own answer is typed in the question card.

## Included

1. The layout from mockups 05, 06, 12 and 16: a rail on each side, a grouped session list, and one tool at a time beside the chat.
2. The real changes of a session, from Git.
3. A separate copy of the project for a task (a Git worktree).
4. Questions from the agent.
5. Choosing the model, and how hard it thinks.
6. Terminals that belong to a session and open in its folder.

The [next round](chat.md) added images, waiting messages, plans, folding, files and Settings.

**Only show what works.** A tool that doesn't exist yet gets no icon and no disabled button.

## Session

New fields:

```ts
type Session = {
  // as before, and:
  statusAt: number                 // ms, when the status last changed
  waiting: "approval" | "question" | null  // what a session with `needs_you` waits for
  settled: boolean
  folder: string | null            // the full path. null: a made-up session
  branch: string | null            // null: no Git, or no branch
  worktree: boolean                // ADE made a separate copy for it
  changes: { rev: number; files: number; added: number; removed: number } | null // null: no Git
  model: string | null             // the name for people
}
```

- `rev` grows when the content of the changes differs from the last look. Two different changes can have the same counts.
- An older database gets the new columns when the server starts. No session is lost.
- **Settled** is the user's decision that a session needs nothing more. `POST /sessions/:id/settle` with `{settled: boolean}` answers `{session}`. A session can be settled when its status is `done`. On the computer, also when its turn is over and only a value, a command or a text to send waits for the user: that is then cancelled. A phone can't do that. Any other gets `409` with `{error}`. A new message brings it back. Settling deletes nothing.

## Snooze

**Settled** says that a session needs nothing more. **Snooze** says "not now": the session leaves the list until a time.

- In the menu of a session, on the computer and the phone: one hour, this evening (18:00), tomorrow morning (9:00), next week (Monday, 9:00), or a time of your choice. The app works out the time, in the time zone of the app.
- It goes into the group **Snoozed**, which starts closed, with the time when it comes back. Those that come back first are first. It is in no count of what needs you.
- Work goes on in between, and it can also be snoozed while it needs you. Then what is open stays open.
- It comes back at that time, and earlier when
  - it newly needs you, or an agent that works for it does,
  - something fails. A limit that it [waits for](chat.md#after-a-limit) is no failure,
  - you write to it. An answer to something that is open is not that.
- **Wake** brings it back at once. **Settle** ends the sleep, too.
- While it sleeps, there is no notification, also not when its work is done. When its time comes there is one: what it needs, or that it is back.
- The server keeps the time. If it is off then, the session comes back when it runs again.
- Not for a side chat, for an agent that works for another session here, or for a settled one.

```ts
// Session. An older server doesn't say it, and then the app has no Snooze
snoozed?: { until: number; since: number } | null // ms
```

`POST /sessions/:id/snooze` with `{until: number | null}` answers `{session}`. `null` wakes it. The time is in the next 366 days, otherwise `400`. `409` when the session can't be snoozed. A phone may do it, and it works for another server of the group.

## Changes

`GET /sessions/:id/changes` answers:

```ts
{ git: false } | {
  git: true; rev: number; branch: string | null; base: string  // the short id of a commit, or "" when it compares with nothing
  files: { path: string; oldPath: string | null; status: "added" | "changed" | "deleted" | "renamed"
           added: number; removed: number; binary: boolean; cut: boolean; patch: string }[]
  more: number // files left out
}
```

- It compares the folder now with the commit that was current when the session started. So it holds commits, changes that are not committed, and new files that Git doesn't ignore. Without any commit at the start, it compares with nothing. A session from an older database has no start, so it starts at the first look.
- Only the folder of the session counts, and paths are relative to it. This matters when that folder is inside a repository.
- In a shared folder this can include changes from before the session or by someone else. The app says "Since this session started, in <folder>", and never "the agent changed".
- Limits: 500 files, 1 MiB for one patch, 8 MiB in total. What is over a limit has `cut` or counts in `more`. Nothing is left out silently. A cut patch ends after a whole hunk, or is empty.
- A new file over 8 MiB, a new link and a repository inside the folder are listed with `cut` and an empty patch. New files are read up to 64 MiB in total.
- The server looks again when a turn ends, when the agent waits for the user, and after a tool call that may have changed files, at most every 2 seconds for each session. It also looks when the app asks. One look at a time for each session, with a time limit of 10 seconds. It never delays the agent's events.
- Made-up sessions have `changes: null`. For these, the app keeps using `GET /diff/bench`, which stays.

### Running Git safely

An agent can change the settings of a repository, and some of them make Git run programs. ADE runs Git without asking, so it must not run those programs.

- Call `git` directly and never through a shell. Put `--` before paths. Remove all `GIT_*` and `ADE_*` variables. ADE needs Git 2.31 or newer, because older versions don't take settings from variables.
- Always: no pager, `--no-optional-locks`, `core.fsmonitor=false`, `core.hooksPath=/dev/null`, `log.showSignature=false`, `core.commitGraph=false`, `GIT_NO_REPLACE_OBJECTS=1`, `GIT_GRAFT_FILE=/dev/null`, `GIT_NO_LAZY_FETCH=1`, `GIT_ALLOW_PROTOCOL=none`, `GIT_TERMINAL_PROMPT=0`.
- For diffs: `--no-ext-diff`, `--no-textconv`, `--ignore-submodules=dirty`.
- Turn off every `filter.*` that the repository's own settings define (`git config --show-scope`). Filters from the user's own or the system's settings stay, because Git LFS needs them. The same goes for credential helpers, the SSH command, and the settings of Git LFS that name programs.
- Turn off every `hook.<name>`, from any settings. Since Git 2.54 these are hooks too, and `core.hooksPath` doesn't stop them.
- What stays open: an agent that changes the settings between the check and the run of Git, a few milliseconds later.
- Read new files without following links, and only regular files.
- Tests plant a program in each of these places, and check that it never runs.

## A separate copy

`POST /sessions` gets two optional fields: `worktree: boolean`, and `options` (see [Model](#model)).

- The copy is made at `<worktrees>/<project>/<name>`, on the new branch `ade/<name>`. `name` comes from the task: lower case letters, digits and hyphens, at most 40 characters, with a number added if it is taken.
- `--worktrees <folder>` sets the place. The default is `worktrees` in the data folder. The desktop shell passes `~/ade/worktrees`, or `ADE_WORKTREES` if it is set. Tests pass their own.
- It starts from the commit that is current in the chosen folder. Changes there that are not committed stay there, and are not in the copy.
- If the chosen folder is inside the repository, the agent works in the same folder of the copy.
- It can take a while for a large project, at most 120 seconds.
- If Git fails, no session is made, and the answer is `400` with the reason in plain words. Half a copy is cleaned up, but only when this request made it. ADE notes each copy while it is made, so when the server comes to a sudden end, the next one removes what was left.
- ADE never deletes a copy or a branch in this round.

`GET /folder?path=...` answers `{git: boolean, branch: string | null, dirty: boolean, commits: boolean}`, or `400` with `{error}`. The rules for folders in real-agent.md apply. The form uses it for "New worktree from main", and to say when changes that are not committed will be left behind.

## Questions

The server declares `elicitation` with forms only, in the exact shape of the pinned ACP version. Links inside a session are not declared.

```ts
type Field = { key: string; title: string; description: string; required: boolean } & (
  | { type: "text"; default: string | null; maxLength: number | null }
  | { type: "choice"; options: Pick[]; default: string | null; custom: string | null }
  | { type: "choices"; options: Pick[]; default: string[]; min: number | null; max: number | null; custom: string | null }
  | { type: "number"; integer: boolean; default: number | null; min: number | null; max: number | null }
  | { type: "yes_no"; default: boolean | null }
)
type Pick = { value: string; title: string; description: string }
type Content = Record<string, string | string[] | number | boolean>

// Events
| { kind: "question"; rowId: string; message: string; fields: Field[] }
| { kind: "question_end"; rowId: string; result: "answered" | "declined" | "cancelled"; content: Content | null }
// Row
| { type: "question"; message: string; fields: Field[]; state: "open" | "answered" | "declined" | "cancelled"; content: Content | null }
// From the app
| { type: "reply"; sessionId: string; rowId: string; result: "answered" | "declined"; content?: Content }
```

- `custom` is the key of a separate text field for the user's own answer. Adapters send it as a second field, right after the first, whose key ends in `_custom` (Claude) or `_note` (Codex). The server joins the two, and splits them again in the reply.
- **`Content` always has the joined form**, in replies, events and rows. For a `choice`, the value is the picked value or the user's own text. For `choices`, it is the list of picked values, with the user's own text as at most one extra item. The app never sends the `custom` key. Text that was not offered is an error when the field has no `custom`.
- The server checks every reply against the fields. A wrong one gets an `error`, and the question stays open. Only the first good reply counts. The server checks what a `Field` can say. Other limits of a form, such as a pattern, are for the agent to check.
- At most 20 fields, 50 options for each, and 256 KiB in total. A question that is larger, or has an unknown type of field, gets an error reply, and the chat gets a notice.
- An open question sets the status `needs_you`. Stop, the end of the turn and the end of the process cancel it.
- Questions work on the phone too. Its door lets `reply` through.

## Model

```ts
type AgentOption = { id: string; name: string; category: "model" | "thought_level"
                     value: string; choices: { value: string; name: string; description: string; group: string | null }[] }
```

- These come from the agent's own session options in ACP. Options of any other category, such as the mode, are not offered, because they can turn approvals off.
- `GET /sessions/:id/options` and `GET /agents/:id/options` answer `{options: AgentOption[]}`. The second gives the choices that this agent offered last time, or an empty list. The server never starts an agent to find out.
- `{type:"options", sessionId}` tells subscribed apps to ask again. It also comes once after `subscribe`, when the agent has offered something since the server started: the app may have asked before that.
- `{type:"set_option", sessionId, optionId, value}` saves the choice. When the agent rests, it is applied at once. Without a process, or while the agent works, it is applied before the next message. Only offered values count. Choosing a model drops the other choices, because they belonged to the model before.
- `POST /sessions` takes `options: Record<string, string>` for the first message.
- **Order before every message:** first the options, then `askMode` and its check. A model can bring its own modes.
- If the agent refuses a choice, show a notice, send no task, and drop the choice. The options then show what the agent really uses. Never work with another model silently.

## Terminals

- `term_open` takes an optional `sessionId`. The shell then starts in the folder of that session. An unknown session, or a folder that is gone, is an `error` with the `termId`. Without it, everything is as before. The phone's door still has no terminals.
- At most 16 terminals for one connection.
- In the app, each session has its own terminals, at most 4. Another session hides them, and they keep running. They end when the user closes them or the app ends.

## Agents

- `agents.json` takes an optional `icon`, the path of an SVG file of at most 64 KiB, relative to the folder of `agents.json`. `GET /agents` gives it as a `data:` address in `icon`, or `null`.
- The app draws it only inside an `<img>`, so nothing in it can run. The phone door's Content-Security-Policy allows `data:` for images only. Without an icon, it shows the first letter of the name.

## App

Match the mockups in colour, size and spacing.

- **Left rail:** Sessions, and at the bottom Phones. **Right rail:** Changes, Terminal, Files, Agents and Side chat ([beside-the-chat.md](beside-the-chat.md)). Each icon has a name for screen readers and a tooltip. A click on the open tool closes it. Each session remembers which tool was open. The width is shared, can be dragged and is remembered.
- **Session list:** first what needs the user, then what is done, then "Working", then "Snoozed" and "Settled", which start closed. Each row: project, status with its age ("Approve 2m", "Answer 2m", "Running 11m", "Done"), title, computer, counts, and the agent's icon. Ages change once a minute. Nothing in the list is animated.
- **Search** filters by title and project.
- **Header:** icon, title, "This Mac, <branch>", and a menu with Snooze, Settle and Copy folder path.
- **Changes:** the mockup's list of files and the diff, in the existing fast view. It asks again when `rev` changes, and keeps its place. Say so when there are no changes, no Git, or something was cut.
- **New session:** mockup 06, with one row of choices under the text: agent, model, folder, and "New worktree from <branch>" or "Work in this folder". The separate copy is the default when the folder has Git. One task can go to [several models](several-models.md).
- **Question card:** mockup 16, above the composer. One field at a time with tabs when there are several. "Let the agent decide" declines. The user's own answer is typed in the card. A card never takes the focus, and the click guard of approvals applies. Under a text field: "Don't type passwords or keys here. The answer is saved in the chat."
- **Model:** one button for the agent, its model and the effort, at the right in the composer and in the forms. It opens the picker: the agents at the left (in a session only its own one), the models with a search, the keys ⌘1 to ⌘9 and a star, and the efforts at the right. Models with a star stand in the first tab. They are saved in this app only. An agent says which models it has when it runs for the first time.
- **Composer:** from mockup 10 and pictures of the owner: a paperclip at the left, the picker and a round button at the right. Stop is red. What Send does at this moment is in its tip and its name for screen readers.
- **Keys:** `Cmd+N` new session, `Option+D` changes, `Option+T` terminal, `Option+F` files, `Option+B` browser, `Option+A` agents, `Option+S` side chat, `Cmd+Shift+A` the next session that needs the user. Option keys must not stop someone from typing a letter such as "∂" in a text field or a terminal, so they work only outside those.
- **Phone:** the same question card for a thumb, the groups in the list, and the ages. No changes, terminals, model or new sessions yet.
- Text from agents, file names, branch names and icons are untrusted. Show them as text.
- New test ids: `settle`, `search-sessions`, `group-working`, `group-settled`, `rail-sessions`, `rail-phones`, `question`, `question-option` with `data-value`, `question-submit`, `question-decline`, `model`, `worktree`. All earlier ids stay, and `open-diff` and `open-terminal` move to the right rail.

## Checks

- Each fact above that can break has one automatic test, with the pretend agent. No automatic test starts a real agent.
- All speed marks in speed-test.md still hold. Opening the changes of 10,000 lines takes at most 200 ms, without the time that Git needs.
- **Run only the tests that a change can affect, and run them once.** All suites run once at the end.
