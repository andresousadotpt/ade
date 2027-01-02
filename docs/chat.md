# Chat, files and Settings: contract

The second round of step 2 in the [build order](README.md#build-order). It adds to [sessions.md](sessions.md), [real-agent.md](real-agent.md), [phone.md](phone.md) and [speed-test.md](speed-test.md). What those pages say still counts, unless this page says otherwise.

## Status

Built on 1 January 2027 and tested with the pretend agent: 169 server tests, 144 unit tests for the app, and the chat, Settings, smoke, agent, sign-in and phone suites.

Tried once with each real agent on 1 January 2027, with small tasks in a temporary project:

| | Claude | Codex | OpenCode |
| --- | --- | --- | --- |
| Works in a separate copy, and the project stays as it was | Yes | Yes | Yes |
| Offers models | 15 | 2 | 141 |
| Uses another model after a choice | Yes | Yes | Not tried |
| Sees an image | Yes | Yes | Yes |
| Asks a question, and gets the answer | Yes | No question tool in its normal mode | Yes |
| Reads a message in the middle of a turn | Yes | Yes | Yes |
| Sends a plan | No planning tool in that session | The same | The same |
| Leaves no process behind | Yes | Yes | Yes |

**Not tested yet:** a plan from a real agent, the camera of a real phone, notifications on a real screen, and the speed test with the new layout.

## Included

1. Images, from you and from the agent, with a viewer.
2. Messages that wait while the agent works.
3. The agent's plan.
4. Folding the work of a finished turn.
5. A panel with the files of a session.
6. Settings with search, the list of separate copies, and notifications.
7. `@` for files and `/` for commands in the composer.
8. A quote of an answer, a text that is put aside, and earlier messages, in [the message box](#the-message-box).

**Later:** pull requests. Since then, [finding text](find.md), and [comments on images and comparing two](image-comments.md) were added.

**Only show what works**, as in sessions.md.

## Images

```ts
type Image = { id: string; type: "image/png" | "image/jpeg" | "image/gif" | "image/webp"
               width: number; height: number; bytes: number; name: string }
```

| Request | Answer |
| --- | --- |
| `POST /images?name=...` | The body is the file. Answers `{image}`. Not one of the four types, over 10 MiB, or over 50 million pixels: `400` with `{error}` |
| `GET /images/:id` | The file, with its type, `nosniff`, and a long private cache |
| `GET /sessions/:id/images` | `{images: {row: number; image: Image}[]}`: every image in the chat, in order, with the index of its row |

- `id` is the SHA-256 of the content. The server finds the type and the size in the file itself and never trusts a name or a type that came with it. It reads only the header and doesn't decode pixels. Width and height are as people see the image: a photo that its camera stored on its side is counted as turned. No SVG.
- Files are kept in `images` in the data folder. One that no message uses is deleted after a day, when the server starts.
- `prompt` and `POST /sessions` take `images?: string[]`, at most 10. An unknown id is an error and nothing is sent. Text may be empty when there is an image.
- `Session` and each agent in `GET /agents` get `seesImages: boolean | null`: whether the agent says that it can take images. `null` until it has started once. If it can, it gets the image data. Otherwise it gets the path of the file as text, and the app says so before sending: "<name> can't see images. It gets the path of the file."
- From the agent: image data in messages and tool results. A link to a file counts only when it is a regular image file inside the session's folder, reached without links. Nothing is ever loaded from the web. What can't be shown becomes a line with its name.
- New fields and rows: `user` and `tool` rows, and the events `user` and `tool_end`, get `images?: Image[]`. An image in a message makes the row `{type: "images"; images: Image[]}` through the event `{kind: "image"; rowId; index; image}`. `index` is the index of the row. Images that follow each other share one row: a second event with the same `rowId` adds to it.
- Limits for one turn: 100 images and 200 MiB. After that, a notice says that the rest is left out.

**App.** It fetches an image with its credentials and shows it from a `blob:` address, so the policies allow `blob:` for images. Space is reserved from `width` and `height`, so nothing jumps. Thumbnails are made small in the page, and large ones are let go when they are out of view.

- In the chat: the sizes in [08-chat-experience.md](research/08-chat-experience.md#recommendation-thumbnails).
- In the composer: paste, drop or the paperclip. 56 px tiles with a remove button and progress.
- The viewer is mockup 19, and [image-comments.md](image-comments.md) says how comments and comparing work: the whole session's images, a strip at the bottom, zoom, fit, 1:1, copy, save, and the keys from the same report. Escape closes it and gives the focus back.
- The phone shows images and can attach them, also from the camera. Its viewer has pinch zoom and swipe.

## Waiting messages

A message that is sent while the agent works no longer fails. It waits on the server, so every device sees the same.

```ts
type Waiting = { id: string; text: string; images: Image[]; when: "next_step" | "after_turn" }
// To the app, after `subscribe` and after each change
| { type: "waiting"; sessionId: string; paused: boolean; messages: Waiting[] }
// From the app
| { type: "prompt"; sessionId; text; images?; when?: "next_step" | "after_turn" } // after_turn if missing
| { type: "waiting_remove"; sessionId; id }
| { type: "waiting_now"; sessionId; id }    // read it at the next step, or stop the turn and send it
| { type: "waiting_resume"; sessionId }
```

- `waiting` comes after every `subscribe` to a live session, also with no messages. A message that leaves the queue for the chat comes as a `user` event first, and then as a `waiting` without it. A refused `prompt` gives an `error` with the `sessionId`.
- `Session` gets `steers: boolean`: the agent can read a message in the middle of a turn. `false` until it has started once. The agent announces it with `_meta.steering.supported` in its answer to `initialize`, and gets the message with `_session/steering`: `{sessionId, prompt, _meta: {steering: {idleBehavior: "promptRequired"}}}`. `injected` means that it has the message. After `promptRequired` the message goes the normal way, and after `failed` or an error it waits for the end of the turn. When the turn ends and no answer comes within 10 seconds, the message stays and the queue is paused, because nobody knows whether the agent has it.
- With `next_step` and an agent that can't do it, the message waits for the end of the turn.
- `waiting_now` puts a message first. An agent with `steers` reads it at the next step. For another agent the turn stops, and the message follows. Without a turn it starts one.
- When a turn ends well (`end_turn`), the next message starts a new turn, with everything that is checked before any message: the options, then `askMode`.
- **Nothing starts by itself after something went wrong.** Stop, an error, a refusal and a missing sign-in set `paused`. A restart of the server does, too, unless the session [goes on after it](#after-a-restart). A limit can end, and then a session [that waits for that](#after-a-limit) goes on. So does every other end, such as a step limit. `paused` is only true while messages wait. `waiting_resume`, `waiting_now` and `retry` go on. So does a message that the user sends by hand: it goes first, and the others follow.
- A message becomes a `user` row at the moment when the agent gets it. Until then it is not part of the chat.
- At most 20 messages for one session. They survive a restart.
- A session with waiting messages can't be settled.

**App.** Rows of 36 px between the chat and the composer, with the time in words: "Reads this at the next step" or "Reads this when the turn ends", and Edit, Remove and **Send now**. Edit removes it and puts it back in the composer, and never overwrites text that is there. Two rows, then "3 more". Paused: "Paused because you stopped", with **Send** and Remove.

Enter sends with `next_step` when the agent can, and otherwise with `after_turn`. The button says which. Cmd+Enter does the other one: `after_turn`, or stop and send.

**Edit from here.** An earlier message of yours can go back into the message box, and the chat continues from there. If you want, the files go back, too. It has [its own page](going-back.md).

## The message box

Three small things on a computer. The phone has none of them yet: its keyboard has no such keys, and the system shows its own menu over a selection.

**Reply to this.** Select a part of an answer with the mouse, and a button with these words stands beside it. It puts the part into the message box as a quote, below what is there, and the cursor behind it. You write the rest and send it.

- Only inside one answer, in the chat or in the side chat. There, it goes into the field of the side chat. Not for tools, notices and your own messages.
- The quote is the text that you see: without the signs of Markdown, and with hidden characters made visible. Each line begins with `> `.
- The button goes along when the chat moves, and it goes away with the selection. A session without a message box has no button.

**Put aside.** **Cmd+S** on a Mac and **Ctrl+S** elsewhere, in the message box, put away all that is in it: the text with what was chosen with `@`, and the images with their comments. The same key in an empty box brings it back.

- A line above the box shows what is put aside, with **Bring back** and **Remove**. So nobody forgets it. **Bring back** also works when something is in the box. That stays, below it.
- The key in a box with something in it puts that on top of what is aside already. The last one comes back first. The line shows that one, and how many there are.
- Each session has its own. Like all text that is not sent, it is only in the open app: it is gone when the app closes.
- While a message is on its way to the server, the key does nothing.

**Earlier messages.** The **up** key in an empty box brings back what you wrote before in this session, the last one first. Up again goes further back, and **down** comes forward again. After the last message, the box is empty again.

- As soon as you change the text or move the cursor in it, the keys do what they always do. Undo takes the message out again.
- The same message twice in a row comes once. Images and comments don't come back, only the text with what was chosen with `@`. Messages that still [wait](#waiting-messages) are not in it, they have **Edit**. Neither are those of ADE or of another agent.

`GET /sessions/:id/written?before=12` answers with what the user wrote in the rows before that one, the newest first. Without `before` it begins at the end.

```ts
{ messages: { row: number; text: string; files?: string[]; named?: Named[] }[]; more: boolean }
```

- At most 20 messages, and no further one after 256 KB of text. In a session with 20,997 rows it takes 21 ms in the middle and 39 ms at worst, 30 runs on a virtual Linux computer. Not for the phone yet: its door refuses the request.

## Plan

- The event `{kind: "plan"; rowId; index; entries: {text: string; status: "pending" | "in_progress" | "completed"}[]}` makes or replaces the row `{type: "plan"; entries}`. One row for each turn, at most 100 entries.
- `RowsPage` gets `plan: Entry[] | null`, the plan of the running turn. `null` also when the plan is empty.
- While the agent works, one line above the composer says "Step 3 of 5: Write the migration". A click opens the whole list. In the chat it is a small list.

## Folding

The server notes each turn of a live session:

```ts
type Turn = { start: number; end: number | null     // indexes of the first and the last row. null: still running
              startedAt: number; endedAt: number | null
              steps: number; images: number           // tool rows, and images from the agent
              changed: boolean                        // files changed since it started
              keep: number[]                         // rows that stay visible when it is folded
              small?: { start: number; end: number; ms: number; thoughts?: number }[] }   // small steps, by their first and last row, and how many are thoughts
// GET /sessions/:id/turns answers {turns: Turn[]}. To subscribed apps, when one starts, ends or changes, and the last one after `subscribe`:
| { type: "turn"; sessionId: string; turn: Turn }
```

- `keep`: the user's messages, questions, refused or cancelled approvals, error notices, images that the agent shows in a message, the last text, and a notice at the end that says how the turn ended.
- `start` tells turns apart, so a turn that comes again replaces the one before. That happens when the look at the files after its end finds changes. A turn without any row has `end` one before `start`.
- A finished turn with more than 3 hidden rows is folded into one line: "Worked for 21 min", and at the right "64 steps, 8 images". A click opens it, and each session remembers what is open.
- A turn that the user watches folds only when they come back to the session or send the next message, so that nothing moves while they read.
- **Small steps** are one line, also while the agent works: "7 tool calls", and at the right "14 s". They are 3 or more steps in a row that only read, searched or thought, that ended well and have no images. A step with a command or a change is none of them, whatever the agent calls it. A page from the web is none either, because its address can carry something out. The newest row is never part of them, so one sees what goes on. A click opens them. They are shown while a turn runs, and in a finished one that isn't folded. The server sends the turn again when they change.
- Somebody who opens a fold at the end of the chat and closes it again follows the end as before.
- The virtual list gives hidden rows no height and never draws them. Opening or closing a fold keeps the clicked line in its place. Made-up sessions have no turns, so the speed test doesn't change.
- After the last text of the latest turn, when it changed files or ran checks: a card with "4 files changed +31 −58", **See changes**, **Create pull request**, and the checks. With GitLab it is **Create merge request**, and **Push** when the session has a request already.

### Lines of tools

```ts
// `tool_start`, `tool_update` and the `tool` row get `app?: { account: string; name: string; tool: string }`
// `tool_end` and the `tool` row get `ms?: number`. `ask` and its row get `tool?: string`, the row of the tool that waits
```

- A step that is over says what it did: "Edited", "Ran", "Searched". One that runs or failed says "Edit" or "Search". A command says "Ran" in both cases, and its exit code.
- "Wrote" is for a whole file. Agents say the same of a new file and of one that they replace, so ADE doesn't say "Created".
- A command, a page from the web and the tool of an app say how long they took, from 0.1 s on. The wait for your answer doesn't count. When an agent calls the same tool of an app twice at once, ADE can't tell which one waits, and then it does count.
- The tool of a connected app has the logo and the name of the app. A command or a change never has them. On the phone it has a sign for tools.
- While a tool waits for your answer, its line says "Waiting for you". The question names the server, for a file before its name: "On hetzner-1: change src/limits.ts?" It stands in the chat where it was asked. The mockups 05 and 11 have it above the field.
- ACP has no field for a recommended answer. Agents write "(Recommended)" at its end, and the app shows that at the right. It is the word of the agent, and not of ADE.

### Checks

```ts
type Check = { row: number                          // the row of the command
               kinds: ("tests" | "types" | "lint" | "build" | "check")[]   // "check" for a script with such a name
               command: string; state: "passed" | "failed" | "unknown"
               exitCode: number | null; changedSince: boolean }            // the agent changed a file after it
// `Turn` gets `checks?: Check[]`, the last 20. `tool_end` and the `tool` row get `exitCode?: number`
```

- The server knows checks by their command: the usual test, type, lint and build programs, scripts of a package, targets of `make` and the like, and files such as `scripts/check.sh`. It looks at no output and at no words of the agent. A command that it doesn't know isn't in the list.
- **Only an exit code counts, and only when it is certainly the one of the check.** `pnpm test | tail`, `pnpm test; echo done` and `pnpm test || true` end with the code of another command, so their result is unknown. `cd web && pnpm test` is fine. After `pnpm install && pnpm test`, only 0 says something. 126 and 127 mean that the program couldn't run, so they say nothing about the check. The same is true after `exit`, `exec`, `trap` and the like. Without an exit code from the agent, the result is unknown, also when the agent calls the command failed.
- "after the last edit" stands beside a check that passed, when the turn changed files and no tool did so later.
- The same command again replaces the one before, also when its result is then unknown. Commands with other words are other checks.
- `changedSince`: the agent edited, moved or deleted a file with a tool after the check. A command that changes files isn't noticed.
- **App.** What failed comes first, then what is unknown. Five lines, and a button for more. A click opens the turn and goes to the command. Without any check: "ADE saw no tests or other checks".

### What the agent thinks

Many agents say what they think while they work (`agent_thought_chunk` in ACP). The chat has a quiet line for it where it happened: **Thought for 12 s**. It is closed at first, and a click shows the text. While the text arrives, the line says **Thinking**, and it can be opened then, too.

- **Agents decide what they send.** Some send all of it, some a summary, and some nothing. Without text, there is no line. See [real-agent.md](real-agent.md#thinking).
- **The row** is a `tool` row with the verb `Think`, an empty `target`, and `thought: true` in `tool_start` and in the row. So an app from before shows an ordinary line.
- **The time** counts from the last thing that the agent did before, until something else comes: a summary can arrive in one piece when the thinking is over. So it has the time in it that the model needed to begin.
- **It costs the app two small events.** The server collects the pieces and writes the text once, when something else follows. The text comes with the click, from `GET /sessions/:id/rows/:row/output`. That also answers while the agent still thinks, with what is there, and an open line asks for it once a second. An older text in the same answer is never lost by that, because each answer has the whole text.
- **At most 256 KiB** for each line. After that, the text ends with "[ADE keeps the first 256 KiB of this]".
- It is a small step: three in a row with searches and files that were read become one line. It is not counted as a tool call.
- **It stays here.** It doesn't go to an agent that asked for a helper, nor into a [side chat](beside-the-chat.md), a notification or the list of sessions. The [search](find.md) leaves it out, and marks the words only in a line that is open.
- What a turn was cut off in by a restart is lost, and its line has no text.
- It is the agent's own text, like an answer. It can repeat what the agent read, also a secret. It is saved with the chat, and a clean-up deletes it with the session.

**Setting:** Settings > Appearance > **What the agent thinks**: `"closed"` or `"open"`. It is a [personal setting](settings.md#personal-settings) with the name `thoughts`. With `"open"`, each line begins open, and one can still close it. A phone always begins with closed lines.

### After a restart

The server of this computer ends with the app. It also ends with an update, a crash, or a restart of the computer. The turns that run then are cut off. **When the server starts again, those sessions go on by themselves.** Apart from the end of [a limit](#after-a-limit), this is the only time when a turn starts after something went wrong.

**What the agent gets:**

| The agent | It gets |
| --- | --- |
| has shown or asked something in this session, and has this message | A message from ADE. It says that the turn was cut off, and that the agent should look before it does a step twice |
| may have this message, because the server ended just when it went to the agent | The same, with the message after it |
| has not got the last message yet, or has shown nothing in its first turn | That message again, with those that the user sent into the turn. The chat has a line: "ADE stopped before the agent was at work, so it sends this message again" |

The message from ADE is a `user` row with `from: "ade"`, which the app draws as one line. A click on such a line shows all of it. The turn after that is a turn like any other. When it ends well, the messages that waited go. When one of them was on its way into the turn, nobody knows whether the agent has it. Then all of them stay paused, and the user decides.

**Only one agent for each session.** After a crash, an agent can still run for a moment. The server notes the number and the start of each process, and ends what is left before anything goes on.

**Nothing happens without a yes that needed one.** An approval or a question that was open is closed as `cancelled`. The agent has to ask again. What the user allowed "for this session" counts no more. The agent starts with the rules that count now: its mode, the setup, and the shared rule for edits. So does a session with text that other people wrote.

**A session does not go on when**

- the user had stopped the turn,
- nothing happened in it for 7 days,
- the agent can't continue an earlier session, or is gone,
- the [usage limit](settings.md#usage-limits) of the server is reached,
- it was cut off twice in a row, each time less than 5 minutes after it went on. So a session that brings the server down doesn't do that for ever. Only a new message of the user begins the count again, and not one of ADE, such as the news of a helper. After a crash, the time of the last event counts as the end,
- the data is a copy, or was moved: the file of the database is not the one from before. Otherwise an old copy would repeat what is done, or work beside the first one,
- it has text that other people wrote, and the agent doesn't ask any more,
- this computer [only controls others](first-run.md) now,
- the setting says so.

Then it is `done`, and has a notice: "ADE stopped while the agent was working". For a limit, and after the second time, the notice says why. A message of the user goes on with it, as always.

**What else was open:**

| | After the restart |
| --- | --- |
| A [helper](helpers.md) on this server | It doesn't go on. Its asker does, also when it had ended its turn and waited for the helper. It hears that helpers have ended, and can ask again |
| A helper or a command on [another server](links.md) | That server gets a stop. The agent here goes on, as above |
| Work here for an agent of another server | It doesn't go on. That agent hears that this server doesn't know the task |
| A [side chat](beside-the-chat.md) | It doesn't go on. Ask again |
| A run of a [schedule](schedules.md) | It counts as failed, and the next time comes as planned. Once the user has written in it, it is a session like any other |
| A value or a command that the agent [asked for](variables.md) | The request is closed. An agent that had ended its turn before doesn't go on |
| A command that ran | It ended with the server, or soon after it. The message says that it may still run |

**Setting:** Settings > Agents and approvals > **Go on after a restart**. It is `setting/after-restart`, and counts for all servers of the group: `"go-on"` or `"wait"`. Without it, it is `"go-on"`. Content that is something else counts as `"wait"`.

**Order.** All of them are `running` before an app can connect. The first agent starts at once, and each other one a second after the one before. The latest session goes first. Stop works at any time, also while one waits for its second. Agents that run at the same time are limited as always. When a start of the server fails, the next one still knows which sessions were cut off.

**Before you quit** while agents work on this computer, the app asks. It says how many work, and if they go on the next time. It doesn't ask when the computer shuts down, or when the server was [installed](install.md) and so goes on without the app.

### After a limit

When a plan or a budget is used up, the agent ends the turn with an error. ADE knows it by the code `-32003` of the [draft for limits](https://agentclientprotocol.com/rfds/quotas-and-limits) in ACP. The error can say in `data.resetsAt` when the limit ends. Nothing here is for one agent only. Another error stays an error, whatever its text says.

The chat has a notice: "Claude reached a limit: 5-hour limit reached". Above the message box there is a line with what the user can do:

| | The line | Buttons |
| --- | --- | --- |
| The agent said when it ends | The limit ends at 14:30 | **Try again**, **Continue at 14:30** |
| The agent said nothing, or a time that is over | The agent didn't say when the limit ends | **Try again** |
| It waits | Continues at 14:30 | **Try again**, **Don't continue** |

- **ADE doesn't guess a time.** It takes none out of the text of the error.
- The list says "Until 14:30" for a session that waits, and it is with those that work. Without that, it says "Limit reached", and it is with those that are done.
- At that time the turn goes on as it does [after a restart](#after-a-restart): the agent gets a message from ADE, or the last message again when it may not have it. Sessions that wait for the same time begin a second apart. What the user allowed "for this session" doesn't count any more.
- When 4 agents work already, or the agent gets another model just then, the session keeps waiting, and ADE tries again every 5 seconds.
- A message of the user, a stop and **Settle** end the wait. Messages that waited go after the turn, as always.
- It is saved. When the server is off or the computer sleeps at that time, it goes on as soon as the server runs again, up to 7 days later. A copy of the data doesn't wait, so the work isn't done twice. A backup that is written back into the same file is not known as a copy: what waited in it goes on again.
- There is no such line for a helper, a side chat, a run of a schedule, or work for another server: whoever asked for them hears of the error. There is also none when the agent can't continue an earlier session.

**Setting:** Settings > Agents and approvals > **Go on after a limit**. It is `setting/after-limit`, and counts for all servers of the group: `"go-on"` or `"wait"`. Without it, it is `"wait"`. With `"go-on"`, a session waits by itself when the agent said a time. Without the user it stops doing so:

- when a limit ends the turn twice in a row, each time less than 5 minutes after it went on. The time until the limit ends doesn't count;
- after it went on 10 times since the user last did something in it;
- when the limit ends in 35 days or later.

With the setting off again, the waits that it began end too, at most 30 seconds later. Those that the user chose stay.

**The [usage limits](settings.md#usage-limits) of ADE** get the same line when they keep a session from going on after a restart, or at the time that it waits for. ADE knows when enough of the work is old enough to count no more. That time moves when other sessions work meanwhile. **Try again** and a message go on at once, because these limits never stop the user.

```ts
// Session
limit?: { until: number | null /* when it ends, in ms */; waits: boolean /* it goes on at that time */
          chosen?: boolean /* by the user, not by the setting */; since?: number /* when it ended the turn */ } | null
// From the app
{ type: "after_limit", sessionId, then: "wait" | "now" | "rest" /* Don't continue */ }   // also from a phone
```

**Not tried:** a real limit. The adapter of Claude sends the code and the time in the version that was looked at (0.120.1), and the one of Codex says so in its description.

### Compacting

From the mockup [44](design/mockups/ade-44-compaction.png). When the context of a model is nearly full, the agent makes it smaller: it writes a summary and goes on with that. ADE says in `initialize` that it can show this, and the agent tells it with the updates `compaction_update` and `compaction_summary_chunk` of ACP.

```ts
type Compaction = { before?: number; after?: number     // tokens in the context
                    stopped?: true }
// `tool_start`, `tool_end` and the `tool` row get `compaction?: Compaction`
```

- It is a `tool` row with the verb `Compact`. So an older app shows an ordinary line, such as "Compact context 367K → 19.9K". `state` says whether it runs, worked or failed, `result` has the reason of the agent, and `ms` the time.
- The summary is the output of the row, at most 1 MiB. The app loads it with the first click on **Show summary**.
- While it goes on, the words "Compacting context" shimmer at the end of the chat, with the time. Then a line across the chat says how it ended. Nothing moves when the system asks for less motion.
- The sizes come from `usage_update`: the last one before, and the first one after. ADE shows them only when it knows both, and when the second one is smaller. The first one after can come with the next answer, and then it has that in it.
- An agent can also do this between turns. Then the session counts as running, and **Stop** works.
- `tool_end` can come more than once for such a row, when more of the summary or the size comes later. A turn that ends in the middle, a stop and the end of the agent close the row with "Compacting was stopped". When the agent says later that it worked, that counts.
- It is no step, and it stays visible when its turn is folded. A side chat doesn't hear of it.
- Not every agent says anything about this. Then ADE can't show it.

## Files

| Request | Answer |
| --- | --- |
| `GET /sessions/:id/files?path=src` | `{entries: {name; kind: "folder" \| "file" \| "link"; bytes: number}[]; more: number}`. Folders first, at most 2,000. No `path` means the session's folder |
| `GET /sessions/:id/file?path=src/a.ts` | `{text: string; bytes: number; cut: boolean; binary: boolean; image: Image \| null}`. At most 1 MiB of text |
| `GET /sessions/:id/find?q=orders` | `{paths: string[]; more: boolean}`, at most 100, best matches first |

- Paths are relative, without `..`. Every part is opened without following links, one after the other, so that nobody can swap a folder for a link in between. Only regular files are read. `.git` is never listed or read.
- `find` uses `git ls-files` and new files that are not ignored, through the safe Git of sessions.md. Without Git it walks at most 50,000 entries.
- An unknown session, or something that isn't there, is `404`. Everything else that can't be opened is `400`. Both with `{error}`.
- Not through the phone's door in this round.

**App.** The third tool in the right rail (`Option+F`), from mockup 12: "Changed" and "All files", search, and a file view with line numbers that draws only what is visible. No editing. A click on a path in the chat opens the file when it is inside the session's folder.

## `@` and `/` in the composer

Mockup 10. `$` for skills is not built. The marketplace has no skills.

```ts
type AgentCommand = { name: string; description: string; hint: string | null }   // all three are the agent's own text
// A model, an agent or a server. `text` stands in the message after the `@`. Without a server it is the one of the
// session, and without an agent the server itself is meant
type Named = { text: string; agent?: string; model?: string; server?: string }
// From the app. `files` are paths in the session's folder. At most 20 files, and 20 names
| { type: "prompt"; sessionId; text; images?; files?: string[]; named?: Named[]; when? }
// To subscribed apps, when the commands changed. They ask again, as with options
| { type: "commands"; sessionId: string }
```

| Request | Answer |
| --- | --- |
| `GET /sessions/:id/find?q=` | With an empty `q`: the files that changed last, newest first. At most 20,000 files are looked at |
| `GET /sessions/:id/commands` | `{commands: AgentCommand[]}`: what the agent announced last, also after a restart. Empty for a made-up session |
| `GET /sessions/:id/helpers` | `{agents, servers}`: whom the agent of this session can give work to. An agent is `{id, name, models: {value, name}[]}`. A server is `{machine, name, agents}`, where `agents` says whether its agents can be asked for, and the first one is the server of the session, without a name. Both are empty for a helper that can't start another one, for the session of a link, and for the run of a schedule. Without Git there are no agents, because a helper needs a copy of the code |
| `GET /sessions/:id/helpers?server=` | `{agents}` of a server that a link leads to, which has to answer first |

- **Files.** The text keeps `@src/a.ts`, or `@"my notes.md"` when the path has a space. `files` says which of these the user chose from the list. The agent gets a `resource_link` in that place, and the text around it. A path in `files` that isn't in the text comes at the end. An `@` that nobody chose stays plain text.
- A path that leads out of the folder, goes through a link, or isn't a regular file is an error, and nothing is sent. ADE sends only the address, never the content.
- **Models, agents and servers.** The text keeps `@DeepSeek V4.1 Flash`, without quotes. After the message, the agent gets a text from ADE with the values for `start_helper`: `agent "opencode", model "deepseek-v4.1-flash"`. So it is the agent of the session that gives out the work, as the user says it. It can also decide otherwise.
- A name has to stand in the text, and two can't have the same words. So the agent hears nothing that the chat doesn't show. The name is in quotes in the text from ADE, because another server or an agent can have chosen it.
- When a file is called like a name in the message, the file has quotes: `@Codex` is the agent, and `@"Codex"` the file.
- A name gives no rights. What a helper, a link and a question for you allow stays as in [helpers.md](helpers.md). The list has only agents that may work for this one: when the agent of the session asks you first, those that never ask are left out.
- When one of them is gone, or its model is not offered any more, nothing is sent and the error names it. What another server has is not asked again: then the agent hears it when it starts the helper.
- `Waiting`, the `user` row and the `user` event get `files?: string[]` and `named?: Named[]`.
- **Commands** come from `available_commands_update`. There is no list in ADE. At most 200, with names up to 100 characters without spaces, and descriptions up to 300. They count only at the start of a message, and go to the agent as plain text.

**App.** The field stays a plain text field, so that typing, accents and undo work as always. Chips are drawn behind its text, in the same place, and an icon covers each `@`. The field has the short name of a file, and the message its path. A second file with the same name has its path in the field, too. An agent or a model on another server has the server in its name: `@Codex on mac-mini`. When something is typed right behind a chip, it is no chip any more, and the message still has the whole path. One Backspace after a chip removes all of it.

- What is copied from the field has the whole paths. Pasted in the same session, the chips come back. Anywhere else it is plain text.
- ADE looks for keys in the text with the whole paths. When the user takes a key out, a file or a name with it doesn't go along.
- An answer to a question is only text. On a phone, where the field takes the answer, the names stand in it without their values.
- The list stands above the composer, with 6 rows in view. `@` counts at the start or after a space or a bracket, and `/` only at the start of the message.
- Up and Down choose, Enter and Tab take it, Escape closes the list for this word. When a whole command is there, Enter sends it. Without a match, the list goes away and Enter sends.
- While an answer is on its way, the last list stays, without what doesn't fit any more. Each key starts at most one request, and a late answer is thrown away.
- `@` alone lists files. With letters, the list begins with the agents, servers and models that have a word with this start. A model needs two letters. ADE asks for them when the first `@` is typed, and again after a minute.
- A server that can't be reached now is pale. It can still be chosen. This server is only in the list when there is another one.
- In the chat, a file, a model, an agent or a server of a message is a chip with its name. A click on a file opens it.
- Each `/` command has the same icon. Commands are the agent's own, so ADE doesn't know what they do. The mockup shows an icon for each.
- The phone has the same lists.

## Settings

Mockups 40 and 41: a gear at the bottom of the left rail, pages at the left, and one search over all of them that finds names and descriptions. Phones moves into it.

| Page | Content |
| --- | --- |
| This computer | Where sessions and copies are kept, with their sizes. **Separate copies:** each one with project, branch, size, session, and whether it has changes that are not committed |
| Agents | Name, icon, and **Sign in**, which opens the dialog that exists. Nothing starts an agent without a click |
| Phones | What the dialog shows now |
| Appearance | Text size: small, normal or large |
| Notifications | On or off |
| Shortcuts | The list, to read |
| About | Version and licences |

`GET /computer` answers `{data: string; dataBytes: number | null; worktrees: string; copies: Copy[]}`:

```ts
type Copy = { path: string; project: string; branch: string | null; bytes: number | null
              sessionId: string | null; dirty: boolean | null   // null: Git gave no answer
              lost: { files: number; names: string[] } | null } // what isn't committed, with the first 20 names
```

`dataBytes` leaves out the copies. Sizes are `null` when counting takes longer than 10 seconds. Files that Git ignores don't count as changes, and they go with the copy.

`POST /copies/remove` with `{path: string; lose: boolean}` deletes one copy and answers `{ok: true}`. An unknown path is `404`, and a copy that has to stay is `409`, with `{error}`:

- Only one that ADE made and that is in its list. The server compares paths after resolving links.
- Not while its session works or has a terminal open.
- With changes that are not committed, or when that is unknown, only with `lose: true`. The app asks first and says how many files are lost.
- Also with `lose: true`, it stays when it has commits that are on no branch, when Git has a lock on it, or when its folder is not the copy that ADE made any more.
- **The branch always stays**, and the app says so. Commits are never lost.
- The session stays readable. A new message in it says that its folder is gone.

**Notifications.** The desktop app shows one when a session starts to need the user or finishes, and its window is not in front. Text: the session's title and "Needs your approval", "Has a question" or "Done". Never a command or other content. A click opens the session. At most one every 5 seconds, which then says how many. On by default, and always off in tests and with `ADE_BENCH`.

## The phone's door

A phone also gets `POST /images`, `GET /images/:id`, `GET /sessions/:id/images`, `GET /sessions/:id/turns`, `GET /sessions/:id/find`, `GET /sessions/:id/commands`, and the messages `waiting_remove`, `waiting_now` and `waiting_resume`. Nothing else from this page. Its policy allows `blob:` for images.

## New test ids

`attach`, `suggest`, `suggestion`, `chip`, `image`, `viewer`, `waiting`, `waiting-remove`, `waiting-edit`, `waiting-now`, `reply-to`, `aside`, `aside-back`, `aside-remove`, `plan`, `fold`, `result`, `compacting`, `compaction`, `summary`, `summary-toggle`, `open-files`, `files-search`, `file`, `rail-settings`, `settings-search`, `settings-<page>`, `copy-remove`. `rail-phones` goes away, and `open-phones` opens Settings at Phones.

## Checks

As in sessions.md: one automatic test for each fact that can break, with the pretend agent, and **each suite runs once at the end**.
