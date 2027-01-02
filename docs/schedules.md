# Schedules: contract

A schedule starts a [saved setup](setups.md) at set times, also when no app is open. Reports [17](research/17-bots.md) and [19](research/19-environment-and-secrets.md), mockup 26.

## Status

Built on 1 January 2027, and tested with the pretend agent and a pretend clock: a computer that slept, summer time in both directions, a run that still goes, and a server that was off. **Not tested yet:** a real agent at night, and a computer that really sleeps.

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
```

`zone` is the time zone of the computer where you made it, such as `Europe/Lisbon`. The hour is always the one on the clock there.

- **The clock goes forward:** a time that doesn't exist comes as much later as the clock jumped. When another one is at the same moment, it is one run.
- **The clock goes back:** a time that comes twice counts the first time only.

The timer looks at the clock every 30 seconds while there is a schedule that isn't paused. A start can be late by that. Each planned time has one record, saved before anything starts, so a server that starts again never does the same one twice.

**Missed times.** The server was off, or asleep, for more than 5 minutes after a planned time. Then `missed` counts:

- `skip`: nothing runs. The history says how many were missed.
- `once`: the last one of them runs now.

**The last run still goes:** the new one is skipped, and the history says so. At most 3 scheduled runs work at once on a server. Others wait for a place. They begin with the schedule as it is then, and one that was paused in between is skipped. A run that works already keeps what it began with.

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
- **After 3 runs in a row that failed or needed you, it pauses by itself.** **Resume** counts from zero. A run in which the server ended counts as failed, with the time that it had worked.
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

The agent gets one more tool, `finish_run`, with `nothing_new` or `news` and a line of at most 300 characters. The task says that nobody is there, and has the line of the last run with a result. **"Nothing new" is only what the agent says.** So the history shows how long it worked, and the session stays to read. The line of the last run is marked as information. That is no wall: one run that went wrong can mislead the next one with it.

A run with nothing new is settled, sends no notification, and its copy is deleted when nothing has changed in it. All others are in the list of sessions, with a small clock. `news`, `needs_you` and `failed` send a notification, as other sessions do.

The history keeps the last 500 lines of a schedule. Deleting a schedule deletes its history and no session.

## For the app

| Request | Answer |
| --- | --- |
| `GET /schedules` | `{checkedAt, now, schedules: Scheduled[]}`. The timer looked at the clock last at `checkedAt`, and `null` means that it has nothing to do |
| `POST /schedules` | `{id: string \| null, schedule: Schedule}` saves it. `{id}`. Wrong input, or something missing on this server, is `400` with `{error}` |
| `POST /schedules/next` | `{when, zone}`. `{next: number[]}`, the next 3 times |
| `POST /schedules/:id/pause` | `{paused: boolean}`. `{ok: true, changed: boolean}`: `changed` is false when it was so already |
| `POST /schedules/:id/run` | `{ok: true}`. `409` when one still works |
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
  week: { runs: number; quiet: number; ms: number }   // of the last 7 days: with a result, with nothing new, and the time of their work
}
type Run = {
  id: number
  planned: number              // for one that you started, when that was
  byHand: boolean
  state: "working" | "nothing_new" | "news" | "needs_you" | "failed" | "skipped" | "missed"
  ms: number | null            // how long it worked
  session: string | null
  note: string                 // for people
  count: number                // of missed times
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
- **New schedule** takes a setup, a server, the times, what to do after a missed time, the commands, and the limits. It shows the next times, and says that a computer that sleeps misses them. Everything that is missing on that server stands there, and nothing is saved.
- After the first save, the page says to try it once now, because that shows what it asks for.
- A session of a schedule has a small clock in the list. Above its field for messages stands that it works alone, or that it stopped because it needs you.
- **On a phone** you can read these sessions, write in them, and get their notifications. It has no page for schedules, and can't make, change or start one.

Schedules are not in the [backup](backup.md), because they belong to one server.
