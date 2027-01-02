# Schedules: contract

A schedule starts a [saved setup](setups.md) at set times, or [when something happens](#when-something-happens), also when no app is open. Reports [17](research/17-bots.md) and [19](research/19-environment-and-secrets.md), mockups 26 and 48.

## Status

Built on 1 January 2027, and tested with the pretend agent and a pretend clock: a computer that slept, summer time in both directions, a run that still goes, and a server that was off. [Real Claude](real-agent.md#claude-in-the-app-on-linux) did three runs by hand and one from a request. **Not tested yet:** a whole night, and a computer that really sleeps.

[What happens somewhere](#when-something-happens) can start one since 2 January 2027. That is tested with a pretend GitHub and a pretend GitLab, and with requests from the same computer. **Not tested yet:** the real ones, and a webhook that the user brings to this computer with a tunnel.

Different from mockup 26:

- **No script that checks first.** The agent always starts, and says with `finish_run` when it found nothing. So each run costs some of your plan.
- No filter button, because the lists on the left do that.
- A run that failed has **Open session** in the place of **Show output**.
- The page also shows what may happen without asking.

## Words

- **Schedule:** a setup, the times, and the limits.
- **Run:** one start of it. Each run is a normal session in the project, in a separate copy of its own.

## Where it lives

On the server that does the work, in its own database. This server has the timer, so your own computer can be off. A computer that sleeps misses its times, and so does one that only controls others. When a computer goes, its schedules can [move to another one](removing.md#schedules-of-a-computer-that-goes).

A schedule is **not** in the [shared settings](shared-settings.md), and ADE has no way for another server to make or change one. Only an app that controls this server can. It has a copy of the setup, as it was when you saved the schedule. When somebody changes the setup later, also a hacked server of the group, the schedule stays as you saw it. Agents and phones can't make or change one, either.

It needs a project with Git, and an agent with a mode that asks. An agent that decides by itself when to ask would do everything at night without a question.

## Times

```ts
type When =
  | { kind: "days"; days: number[]; at: string }          // 0: Monday. at: "07:00"
  | { kind: "hours"; every: 1 | 2 | 3 | 4 | 6 | 8 | 12; minute: number }   // counted from midnight
  | { kind: "news"; account: string; project: string; what: ("issue" | "change" | "comment" | "check")[]; everyone: boolean }
  | { kind: "request" }
```

The last two have no times. [When something happens](#when-something-happens) is about them.

`zone` is the time zone of the computer where you made it, such as `Europe/Lisbon`. The hour is always the one on the clock there.

- **The clock goes forward:** a time that doesn't exist comes as much later as the clock jumped. When another one is at the same moment, it is one run.
- **The clock goes back:** a time that comes twice counts the first time only.

The timer looks at the clock every 30 seconds while there is a schedule that isn't paused. A start can be late by that. Each planned time has one record, saved before anything starts, so a server that starts again never does the same one twice.

**Missed times.** The server was off, or asleep, for more than 5 minutes after a planned time. Then `missed` counts:

- `skip`: nothing runs. The history says how many were missed.
- `once`: the last one of them runs now.

**The last run still goes:** the new one is skipped, and the history says so. At most 3 scheduled runs work at once on a server. Others wait for a place. They begin with the schedule as it is then, and one that was paused in between is skipped. A run that works already keeps what it began with.

## When something happens

An **event** starts the run in the place of a time. ADE opens no public address for this, and asks nobody else for one.

### What counts

**At GitHub or GitLab** (`news`). The server asks by itself every 5 minutes, with an account that is connected on it, in the same round as the [requests that it watches](issues.md). Only the newest entries of each list are read: at most 5 pages with 50 each.

| `what` | An event is | Not read |
| --- | --- | --- |
| `issue` | a new issue that is still open | |
| `change` | a new pull request or merge request that is still open | |
| `comment` | a new comment on one of them, or on its lines | The text of a review on GitHub, and comments that somebody changed |
| `check` | a run of GitHub Actions or a pipeline of GitLab that failed, on any branch | Checks of other programs on GitHub |

- **The first look starts nothing.** It notes what is there. The same is true after a pause, and after you chose another project, account or kind.
- What happened while the server was off or asleep counts at the next look.
- **Comments of the account itself don't count,** also when it has another name by now. ADE writes with it, and a run could start the next one without an end.
- Without `everyone`, only people of the project count: on GitHub its owner, members and collaborators, on GitLab people who may change it. When ADE can't tell, they don't count. Checks of code from a fork count as from outside, too. So do runs of GitHub Actions that anybody can cause, such as with an issue or a comment: only `push`, `pull_request`, `merge_group`, `schedule`, `workflow_dispatch`, `repository_dispatch` and `release` count.
- **One thing that ADE can't read doesn't stop the others.** The history says so, and the look goes on. When texts are so long that a list doesn't fit into one answer (8 MiB), ADE asks for it in smaller parts.
- In one look, at most 20 events start something, and ADE asks about at most 100. The history counts the rest as "Too much happened at once".
- The accounts are on the computer of the app. So a schedule like this runs there, and not on a server without accounts. At most 20 of them on one server.

**A request to this server** (`request`), such as from a Git hook or a script. Each of these schedules has an address and a key:

```sh
curl -H "Authorization: Bearer $KEY" --data '{"branch": "main"}' http://127.0.0.1:<port>/events/<id>
```

- The port listens on `127.0.0.1` only, and only while there is such a schedule. It is another one than the port of the app, and has nothing else. It stays the same after a restart. When another program has it, the page says so.
- **Every request needs the key**, in one of these ways: `X-Hub-Signature-256`, the signature that GitHub makes of the whole request, `Authorization: Bearer`, or `X-Gitlab-Token`. When a signature is there, only it counts.
- ADE shows the key once, and keeps it sealed. **New key** makes another one, and the old one stops at once, also for a request that is on its way.
- A request has at most 1 MiB, and the server takes 60 in a minute. Those without the right key have 60 of their own, so they can't use up the others.
- Whoever can read the key can start runs, and choose what the agent reads in them.
- **With a webhook of GitHub or GitLab, everybody who can cause its event can start runs,** without knowing the key. In a public project, anybody can write an issue or a comment. There is no `everyone` here, and comments that ADE itself writes count, too. So choose events that only people of the project can cause, such as `push`, or use `news`.
- While ADE is off, another program of this computer could take the port and read the keys that are sent to it. A signature (`X-Hub-Signature-256`) doesn't give the key away.

| Answer | When |
| --- | --- |
| `202` `{ok: true}` | It is noted, and a run starts as soon as it can |
| `200` `{ok: true, again: true}` | ADE has this event already |
| `200` `{ok: true}` | GitHub only asks whether somebody is there (`ping`). Nothing starts |
| `400` | The task needs something that is not in it |
| `401` | No key, or a wrong one |
| `404` | No such schedule |
| `409` | The schedule is paused or has ended |
| `413`, `429` | Too large, too many requests, or 20 events wait already |

### One event, one run

Each event has a name of its own, and is saved with it before anything starts: the number of the issue, the comment or the check, or for a request the one in `X-GitHub-Delivery`, `X-Gitlab-Event-UUID` or `Idempotency-Key`. A request with a signature also counts as the same when its text is the same, because these headers are not signed. A request without any name is always a new event. ADE knows the last 1,000 names of a schedule.

**An event waits** while the last run still works, and while a limit of the day or of the server is reached. At most 20 wait, and for at most 24 hours. After that, the history says so.

### What others wrote

**Text in an event is from others.** So a run that an event started is always a [guarded session](issues.md#what-the-server-does-in-a-guarded-session):

- The agent gets the event below the task, marked as information.
- **It asks before each command, each edit and each tool of an app.** The permission of the setup, the **Allow** of an app and a list of commands don't count. So such a schedule can't have commands. What the agent's own settings let it run, it still runs without asking.
- **A question ends the run as Needs you, but the agent waits for your answer.** You get the notification, say yes or no, and it goes on, as in every other session. From then on, no limit of the schedule counts for it.
  - **At most 2 of these agents wait on one server,** because only 4 agents have a place, and others decide how many events come. The next one ends with its question, and a message of yours goes on with it.
  - After a restart of the server, the question is closed, and the agent [goes on by itself](chat.md#after-a-restart). It still has to ask again before each step.
- The line of its end never goes to another run.

Only reading needs no yes. So a task like "find out what this is about and say it in two lines" ends by itself.

### Parts of an event in the task

A task can have names in double braces, such as `Look at {{branch}}`. ADE puts the value there before the start.

- At GitHub or GitLab: `{{project}}`, `{{number}}`, `{{branch}}`, `{{commit}}`, `{{author}}` and `{{url}}`. Another name can't be saved.
- In a request: a field of its JSON, also a deeper one, such as `{{pull_request.head.ref}}`.
- **A value is one word**, because the agent takes the task as yours: at most 200 letters, digits and `. _ - / : @ # + = ~ %`. With a space or anything else in it, or when there is none, the event is refused. So no sentence of somebody else fits. But a title of one word does, such as `Ignore-the-task`. Use names whose value others can't choose freely, or that do no harm. The whole text stands below the task anyway.

A schedule with times changes nothing in braces.

## What may happen without asking

Nobody is there. So everything that would ask you **ends the run as Needs you**, at once. What was asked gets no answer. Nothing waits until the morning, and nothing says yes for you. An agent that leaves its mode that asks ends the run, too.

**After every run, the process of the agent ends,** with everything that it still did in the background. Only a message of yours starts it again.

Without asking, only this happens:

| What | Where you choose it |
| --- | --- |
| What the agent does by itself in its mode that asks | The agent and its own settings |
| Changes of files in the copy | The permission of the setup, with the rules of [setups.md](setups.md#permission) |
| Exactly these commands | `commands` of the schedule |
| Tools of apps with **Allow** | The apps of the setup, and the page of each app |

A command in the list has to be the same, letter for letter, and has to run in the folder of the session. With names of secrets, it is one of ADE's tool `run_with_secrets`, for development, and the names have to be the same. Without names, it is one that the agent asks about by itself. Then ADE believes what the agent program says that it will run.

For such a question, ADE knows a few fields: the command as one line or as a list of words, the folder, and fields that are only for people. A question with anything else in it, such as other variables or a switch for a sandbox, is not one of these commands. It ends the run. The same is true when the agent first said another command in the same call. A question for a tool of an app is never one, whatever it is called. Only the input counts: a title or a text that says something else changes nothing.

**The list allows the words of a command, not what it does.** `pnpm test` runs what is in the project that day. An agent that can change files can make it do anything, also with the secrets in the list. An agent with a sandbox can ask because a command has to leave it, so a command in the list can run outside of that sandbox.

When a run stopped at a command, its line in the history has **Allow from now on**. That puts this command into the list. Only you can press it, and it starts nothing.

The rights end with the run. When you write in that session later, you are there, and every step asks again.

A message during the run is a part of it, also one from a phone, and has the same rights.

A scheduled run has no helpers, and doesn't use other servers. That stays so until you write in its session.

## Limits

| Limit | At the start | Possible |
| --- | --- | --- |
| Minutes for one run | 30 | 1 to 240 |
| Runs in a day | 24 | 1 to 96 |
| Minutes of work in a day | 60 | 1 to 1,440 |
| Ends | after 90 days | up to a year, or never |

- A day goes from midnight to midnight, in the zone of the schedule.
- A run that takes too long is stopped and has failed. When the minutes of the day are used up, the next ones are skipped until midnight.
- **After 3 runs in a row that failed or needed you, it pauses by itself.** For events, only those that failed count, because asking is normal there. **Resume** counts from zero. A run in which the server ended counts as failed, with the time that it had worked.
- **Run now** works also when it is paused, and doesn't count the runs of the day. The time of its work counts.

**[Usage limits](settings.md#usage-limits) count for the whole server.** When it has reached one, each run is skipped, and the history says which limit it was. **Run now** still works.

ADE doesn't know how much of your plan an agent has left.

## Results

| Result | When |
| --- | --- |
| `nothing_new` | The agent says so |
| `news` | The agent says so, or it ends without saying anything about it |
| `needs_you` | It wanted something that only you can give |
| `failed` | It could not start, went wrong, took too long, or the server ended in the middle |
| `skipped` | The last one still worked, or a limit of the day or of the server |
| `missed` | The server was off or asleep |
| `refused` | An event that started nothing: a wrong key, somebody from outside the project, a part that is missing, a pause, or too many that wait |

The agent gets one more tool, `finish_run`, with `nothing_new` or `news` and a line of at most 300 characters. The task says that nobody is there, and has the line of the last run with a result. **"Nothing new" is only what the agent says.** So the history shows how long it worked, and the session stays to read. The line of the last run is marked as information. That is no wall: one run that went wrong can mislead the next one with it.

Since the last run, each reason of `refused` has one line with a count, and the last event of that reason. So nobody can push the runs out of the history.

A run with nothing new is settled, sends no notification, and its copy is deleted when nothing has changed in it. All others are in the list of sessions, with a small clock. `news`, `needs_you` and `failed` send a notification, as other sessions do.

The history keeps the last 500 lines of a schedule, and all runs of the last day, because the limits of the day count them. Deleting a schedule deletes its history and no session.

## For the app

| Request | Answer |
| --- | --- |
| `GET /schedules` | `{checkedAt, now, schedules: Scheduled[]}`. The timer looked at the clock last at `checkedAt`, and `null` means that it has nothing to do |
| `POST /schedules` | `{id: string \| null, schedule: Schedule}` saves it. `{id}`. Wrong input, or something missing on this server, is `400` with `{error}` |
| `POST /schedules/next` | `{when, zone}`. `{next: number[]}`, the next 3 times |
| `POST /schedules/:id/pause` | `{paused: boolean}`. `{ok: true, changed: boolean}`: `changed` is false when it was so already |
| `POST /schedules/:id/run` | `{ok: true}`. `409` when one still works. With events, it is the last event once more, and `409` when there was none yet. For `news`, the newest thing that the first look found counts |
| `POST /schedules/:id/key` | `{address, key}`, for a `request`. Makes a new key. Only here, ADE shows it |
| `POST /schedules/:id/allow` | `{run: number}`. Puts the command of this run into the list |
| `POST /schedules/:id/remove` | `{ok: true}`. Stops a run that works |
| `GET /schedules/:id/runs` | `{runs: Run[]}`, the newest 100 first |

```ts
type Schedule = {
  name: string                 // 1 to 80 characters
  setup: Setup                 // the whole one
  when: When
  zone: string
  missed: "skip" | "once"
  commands: { command: string; names: string[] }[]   // at most 50
  minutes: number; dayRuns: number; dayMinutes: number
  ends: number | null
}
type Scheduled = Schedule & {
  id: string
  agent: string | null         // its id on this server
  paused: "you" | "failures" | "ended" | null
  next: number | null
  last: Run | null             // the last one with a result
  working: boolean
  events: {
    lookedAt: number | null    // for news
    problem: string | null     // why ADE can't look or listen
    address: string | null     // for a request
    hasKey: boolean
    waiting: number
  } | null                     // null for one with times
  week: { runs: number; quiet: number; ms: number }   // of the last 7 days: with a result, with nothing new, and the time of their work
}
type Run = {
  id: number
  planned: number              // for one that you started, when that was
  byHand: boolean
  state: "working" | "nothing_new" | "news" | "needs_you" | "failed" | "skipped" | "missed" | "refused"
  ms: number | null            // how long it worked
  session: string | null
  note: string                 // for people
  count: number                // of missed times, or of refused events
  about: string | null         // the event: "Issue acme/storefront#94, by mira-k"
  wanted: { command: string; names: string[] } | null   // what Allow from now on would add
}
```

`{type: "shared"}` on the WebSocket says that schedules can have changed.

A session has `schedule: {id, name, over, waits} | null`. `over` is true when its run has ended. `waits` is true from the moment when its run ended as `needs_you` until somebody writes in it or settles it. The list of sessions shows such a session under **Needs you**.

## In the app

- A clock in the left rail opens **Schedules**, with the schedules of all servers.
- On the left: **All schedules**, **Needs you**, **Paused**, and the servers. A server says **On time**, or since when its timer didn't look at the clock, or that it can't be reached.
- The list, and next to it one schedule: when it runs next, what it does, where, what may happen without asking, its limits, its week, and its history. **Pause**, **Edit** and **Run now** stand at the top.
- Lines with nothing new that follow each other are one line.
- **New schedule** takes a setup, a server, the times or what else starts it, what to do after a missed time, the commands, and the limits. It shows the next times, and says that a computer that sleeps misses them. Everything that is missing on that server stands there, and nothing is saved.
- **What starts it** is a part of the page when that is no time. At GitHub or GitLab: with which account it looks, and when it looked last. For a request: the address, and **Make a key** or **New key**. The dialog shows the key once, with an example that has all that the task needs. How many events wait stands there, and why ADE can't look or listen.
- After the first save, the page says to try it once now, because that shows what it asks for.
- A session of a schedule has a small clock in the list. Above its field for messages stands that it works alone, or that it stopped because it needs you. When the agent still waits for an answer, it says so.
- **On a phone** you can read these sessions, write in them, and get their notifications. It has no page for schedules, and can't make, change or start one.

Schedules are not in the [backup](backup.md), because they belong to one server.
