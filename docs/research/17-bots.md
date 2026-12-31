# OpenBot's bots: what the ADE should take

Research date: 31 December 2026. Source: `openbot-hub/openbot` at commit `c5527c0`, the same as [06-openbot.md](06-openbot.md), version 0.98.1 in `package.json`. Also `openbot.run` and public GitHub issues.

**How to read this.** Linked statements come from OpenBot's docs, source or issues. **[Inference]** marks my own reasoning. Section 6 and the mockups are proposals. I installed and ran nothing, so this describes documents and code, not observed behaviour. Issue texts are users' reports, not proven facts. Gaps are in [Not verified](#not-verified).

**Licence.** OpenBot is PolyForm Noncommercial (see report 06). This report describes ideas in its own words. Do not copy OpenBot's code, texts or artwork.

## Summary

**The ADE does not need bots.** It needs two small things: a **setup** (a saved way to start a session) and a **schedule** (when to start one). Each run opens a normal session in a project.

**Why not bots.** An OpenBot bot is a long-lived character with one main chat, its own folder, its own memory and its own settings. That suits a mixed team that chats with assistants about everything. The ADE has one user, and its work already has a home: the project, its Git history and its instruction files. A bot would be a second home for the same knowledge **[Inference]**. OpenBot's own problems point the same way: memories that contradict the instruction file, chats that grow for days, and agents that restart each other.

**Take these, in this order**

| | Idea | Why |
| --- | --- | --- |
| 1 | **Setups** | Gives the useful half of a bot: name, agent, model, instructions, skills, apps, permissions, machine |
| 2 | **Schedules with a quiet result** | A run with no news leaves one line, not a message |
| 3 | **Check first, then wake the agent** | Most scheduled looks find nothing. A script can find that out without a model |
| 4 | **Brakes for unattended runs** | Time, count and failure limits held by the daemon, not by the prompt |
| 5 | **A desktop loan that suits an absent user** | Borrow late, return early, stop cleanly at a sign-in |
| 6 | **Show it once** (later) | You do a task on the agent's desktop, and it becomes draft steps |

**With computer use.** OpenBot uses Cua Driver too. But all its agents on a server share *one* desktop, and nothing reserves it. The ADE's pool of desktops with loans is the better design. Keep it, and attach the loan to the session, never to a setup.

**Leave out:** faces and characters, automatic memory, agent-to-agent chat, group chats, a workflow canvas, agents that write to you first, chat-app channels, and password filling in the first version.

**Think again about bots if** you want to talk to the same helper from a chat app, or need knowledge that belongs to no project. Neither is in the current plan.

**Screens:** Schedules, New schedule, and a scheduled session that needs you.

## 1. What a bot is

OpenBot now says **agent** in the product. Its glossary tells developers [not to use "bot" in new code](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/glossary.md?plain=1#L20). An agent is a saved thing with a permanent identity, not a running process.

| Part | How it works |
| --- | --- |
| **Identity** | Name, title, short description, and a drawn face. The create form has only [name, model, "what should this agent help with", and a face](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/packages/ui/src/features/agents/FirstAgentSetup.tsx#L221) |
| **Instructions** | A standing file in the agent's folder, [`AGENTS.md`, or `CLAUDE.md` if only that exists](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L4086). The agent can change its own file. The chat then shows a line with View and Undo |
| **Memory** | Short facts in a database: [64 by default, 500 characters each](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/packages/contracts/src/input-limits.ts#L23). "Essential" ones are in every prompt, up to [8,192 bytes](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/packages/contracts/src/agent-memory-context.ts#L3). The rest are searched. A background review adds facts by itself, [every 20 turns by default](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/servers.md?plain=1#L2488) |
| **Model** | One model per agent, with backup models. [A routine](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L453) or [a thread](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L491) can use another one |
| **Skills** | Assigned per agent. Background reviews can [write and install new skills without asking](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/servers.md?plain=1#L2495) by default |
| **Apps** | Every agent gets each connected app unless you limit it (report 06) |
| **Folder** | Its own folder under [`~/OpenBot/Agents`](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/glossary.md?plain=1#L7), plus one shared folder. You add project folders to it. Several threads of one agent [share the folder without locks](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L2370) |
| **Browser** | One browser profile per agent: [shared with all agents (default) or a named one](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/browser.md?plain=1#L833) |
| **Computer** | A Computer Use switch per agent, [on for a new agent](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/src/backend/agent-store.ts#L1843) unless it is limited to its workspace. There is no computer *per agent* |
| **Machine** | It lives on one OpenBot server. Its commands can run on [another computer of the owner, a "runner"](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/runners.md?plain=1#L1), but [without Computer Use](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/runners.md?plain=1#L46) |
| **Permission** | Full access, Ask first, or Workspace only. [Full access is the default](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/README.md?plain=1#L25) |

**Agent, chat, thread.** An agent has [one main chat that never ends, plus side threads](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L2128). Each thread has its own conversation and queue, but shares the agent's identity, folder and settings. In the ADE's terms, an agent is a folder of sessions with a character on top **[Inference]**.

**Copies.** An agent can be published as a [template](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L4323): name, instructions, skills and routines, but no files and no memories. That list is close to what the ADE should call a setup.

## 2. How bots work by themselves

| Way to start | How it works |
| --- | --- |
| **Schedule** | A "routine" is one instruction with one trigger. [Hourly, daily, weekdays, weekly, monthly, interval or custom](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/packages/contracts/src/ipc-routines.ts#L16), [at least 3 minutes apart](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/packages/contracts/src/ipc-routines.ts#L7). All runs of a routine use [one background thread](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L1129). The report goes to the chat that created it |
| **Webhook** | A [signed request to a public address](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/events.md?plain=1#L1) that OpenBot's cloud passes on. The event is treated as data, and it [cannot skip approvals](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/events.md?plain=1#L374) |
| **Message** | Slack, Discord, Telegram and WhatsApp. In Slack, an [orchestrator agent passes work to the best match](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/messaging.md?plain=1#L40) |
| **Waiting for something** | An agent can register a wait and be woken by the event. A temporary routine can have [an end time and end itself](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L526) |
| **On its own idea** | "Proactivity" is [on by default](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/README.md?plain=1#L33). It reads chats for deadlines and [offers help later](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L564) |

**Long goals.** There is no separate "goal" object in the docs I read. The agent keeps a plan, and a second model checks whether the work is really finished. If not, the app [starts another turn](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L2573), up to [30 times](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/src/backend/agent/plan-continuation.ts#L20), or 3 times in a scheduled run. Many of the rules in this section of the docs are repairs for wrong decisions by that check, so it is costly to get right **[Inference]**.

**Handing over work.** Agents message each other, and a request can expect an answer. The answer starts a new turn. A teammate's work [does not mark your chat as unread](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L281); only the answer to you does. Bigger processes use [flows](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L1450) or a drawn [workflow](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L1518) with approvals.

**Group chats.** A channel has several agents and a lead. If you name nobody, [a model call by the lead decides who answers](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/channels-and-messaging.md?plain=1#L470). Limits are [8 automatic handovers per request and 2 jobs at a time](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/channels-and-messaging.md?plain=1#L555) by default. OpenBot itself says a channel [does not make one hard problem go faster](https://openbot.run/news/channels-put-agents-in-one-room).

**Reporting back.** This is the best part.

- A run can say "nothing new". It then [leaves no message, no sound and no unread mark](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L122), but stays in the history.
- A run that did steps and ended without a report [counts as failed](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L189).
- An agent can [report its own failure with a reason](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L334), so "the turn ended" is not taken for "the job worked".

**Stopping.** You can stop one run by its number, pause the routine, or let it run out. Repeated failures [slow a routine down and then pause it](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L1249), with different patience for a missing sign-in and for a network error. A [check script](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L404) can end a run before any model starts.

## 3. Computer and browser use

**It uses both.** For the desktop: [Cua Driver, a pinned copy inside the app](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/computer-use.md?plain=1#L452), version [0.88.0](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/native-runtime.lock.json#L244). For websites: its own browser inside the app, driven through [Chromium's debugging protocol](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/browser.md?plain=1#L131). The browser is the first choice.

### The desktop

| Question | Answer |
| --- | --- |
| **Which screen** | On your computer, your own desktop. On a server, [one virtual display for all agents](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/computer-use.md?plain=1#L1581) |
| **Several agents at once** | Allowed. [Typing is queued across agents, up to 30 seconds](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/computer-use.md?plain=1#L1126). I found no lock or booking for the desktop as a whole. The docs say that threads [can drive the screen at the same time](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L2370) |
| **Showing it** | On your computer, a frame around the target window and [a named, coloured pointer per agent](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/computer-use.md?plain=1#L1014). On a server display there is [no frame and no pointer](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/computer-use.md?plain=1#L1627) |
| **Permission** | Per agent. With Full access, tool requests are [accepted without asking](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/computer-use.md?plain=1#L1996). [Your signed-in Chrome profiles](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/computer-use.md?plain=1#L959) are open to agents with Computer Use by default, once you turn on remote debugging in Chrome |
| **Stop** | ["Stop" with the agent's name in the menu bar](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/computer-use.md?plain=1#L1136). It ends desktop access, not the turn. The agent gets a refusal and goes on without it |
| **Another person's or your other computer** | Off by default. Then ask each time, or full access. Scheduled work needs [a separate choice](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/integrations.md?plain=1#L1621), and work that began outside, such as an email or webhook, [is always refused](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/integrations.md?plain=1#L1629) |
| **Watching a server** | A video stream of the whole display, also on the phone, where it [asks for Face ID first](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/computer-use.md?plain=1#L1972) |

### The browser

- **Sharing.** Tabs belong to a chat. A tab in use shows a hint to other chats of that agent, but [it is not locked](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/browser.md?plain=1#L140).
- **Sign-ins.** They stay in the browser profile. All agents share one profile by default, so [they share sign-ins](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/browser.md?plain=1#L833).
- **Taking over.** You press "Take over", or [just click in the full view](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/browser.md?plain=1#L1120). The agent's calls [wait up to 10 minutes](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/browser.md?plain=1#L149).
- **Asking for you.** The agent can request a takeover. The card can stay open and [your late answer still reaches it](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/browser.md?plain=1#L1413). In a scheduled run the card [waits until the next run](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L1175).
- **Passwords.** The agent asks the app to fill a saved login and never receives the value. While it is on the page, [pictures, page text and recording are blocked](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/browser.md?plain=1#L1398) for the agent. This needs many special cases.
- **Recording.** The agent can record a tab. You can also ["teach a task"](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/browser.md?plain=1#L472): you do it, and it records pages and named controls, never typed values, for up to 200 steps or 10 minutes. The agent turns that into a skill.
- **Limits.** Unused tabs [freeze after 2 minutes, unload after 15, and close after an hour](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/browser.md?plain=1#L1019).

### Compared with the ADE's plan

| | OpenBot | ADE plan (reports [12](12-virtual-desktops.md), [13](13-computer-use-experience.md)) |
| --- | --- | --- |
| Desktops per server | One, shared | A pool that grows and shrinks |
| Who holds it | Nobody | One session, through a loan |
| After use | The same desktop goes on | Destroyed on Linux |
| Sign-ins | Kept in profiles | Gone after each loan. Saving per project comes later |

The ADE is stronger on separation and weaker on staying signed in. That second point matters most for scheduled runs.

## 4. The interface

**The list.** The sidebar shows agents, not chats. A row has face, name, title and last message, and a state: thinking, new replies, routine running or failed, or waiting for a usage limit. Waiting agents move to a ["Needs you" group with a list, longest wait first](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L2091), where you can answer most requests directly. Report 08 already plans this group.

**Creating one.** A small form, or you ask an existing agent to [create a teammate](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L3730). The rest is in a settings panel grouped as Brain, Knows, Does, Browser and Rules.

**While it works.** The chat shows activity. Runs of routines fold into [one row, or a list with progress](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L1213). A Schedule page has a calendar, "Upcoming runs" and history.

**On the phone.** Nearly everything exists: chats, agent settings, schedule, browser takeover, remote desktop. The [day list](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/apps/mobile/DESIGN.md?plain=1#L189) puts failures first, then the next run, then the rest. That order is good.

| Clear | Confusing |
| --- | --- |
| A state says what it needs: answer, approval, or browser | Many overlapping words: agent, thread, task, channel, routine, flow, workflow, follow-up, check-in. The [glossary](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/glossary.md?plain=1#L1) exists to keep them apart |
| The run history separates "Nothing new", "Skipped" and "Failed" | Four ways to work alone: routine, workflow, check-in switch, Proactivity |
| Choices are asked in plain words: "If OpenBot was closed at the scheduled time" | What the agent knows is spread over instructions, memories, skills, files and tables |
| Tabs and pointers carry the agent's name | Hiding an agent [does not stop its scheduled work](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L1872) |

The "Confusing" column is my judgement from texts and code **[Inference]**.

## 5. What goes wrong

The product is popular and changes almost daily, so many issues are normal. State is from GitHub's API on 31 December 2026.

| Theme | Reports |
| --- | --- |
| **Cost** | One "reply ok" between two agents took [107,000 to 145,000 input tokens](https://github.com/openbot-hub/openbot/issues/26965), against 13,000 to 17,000 when sent directly (open; the reporter's measurement). A group-chat member kept one session for days and [reached 567,000 tokens](https://github.com/openbot-hub/openbot/issues/4852) (closed) |
| **Runaway work** | Runs that called the "nothing new" tool [200 to 4,476 times in one turn](https://github.com/openbot-hub/openbot/issues/28935) instead of ending (closed). The finish check [restarted agents that were only waiting](https://github.com/openbot-hub/openbot/issues/22703) for a teammate (closed) |
| **Schedules that stop** | [The timer died after one failed read](https://github.com/openbot-hub/openbot/issues/15907), with nothing shown (closed, with several causes). An hourly routine [skipped 27 starts without a reason](https://github.com/openbot-hub/openbot/issues/41118) (open). A queued run made [later checks skip for hours](https://github.com/openbot-hub/openbot/issues/21157) (closed) |
| **Memory** | The automatic review [saved what the instruction file forbids](https://github.com/openbot-hub/openbot/issues/19278), and deleted entries came back (closed) |
| **Spending** | An agent [used paid credits without stating the cost](https://github.com/openbot-hub/openbot/issues/35823) (closed) |
| **Permission** | "Workspace only" was [offered where the sandbox cannot work](https://github.com/openbot-hub/openbot/issues/9746), such as in Docker (open) |
| **Desktop** | Agents [move the real pointer and take the focus](https://github.com/openbot-hub/openbot/issues/5052). The user wants one monitor set aside (open) |
| **Taking over** | The card [never appeared](https://github.com/openbot-hub/openbot/issues/20825), or [clicks did not land](https://github.com/openbot-hub/openbot/issues/9719) (both closed). On the phone, a tap [does not click where you tap](https://github.com/openbot-hub/openbot/issues/14549) (open) |
| **Calendar noise** | Hourly routines [filled the Schedule page](https://github.com/openbot-hub/openbot/issues/13302) (closed) |

**Lessons [Inference]**

1. Put limits in the daemon. A tool that says "stop now" is a request, not a brake.
2. A schedule must show that its timer is alive. Silence looks the same as "nothing new".
3. Knowledge that an agent saves by itself needs a place where you see and review it. Git already is one.
4. Every automatic "continue" needs an equally strong rule for waiting.

## 6. Recommendation for the ADE

### Do we need bots?

**No.** Check each part of a bot against what the ADE has:

| Part of a bot | In the ADE |
| --- | --- |
| Instructions, skills, model, apps, permission | **Setup** (new) |
| Works by itself | **Schedule** (new) |
| Memory | The project's instruction file, changed through a normal diff |
| What happened last time | A short **note from the last run**, given to the next one |
| Own folder | The project and the session's worktree |
| Own browser and sign-ins | The desktop loan. Later, sign-ins saved per project |
| Own chat | A session. Runs are listed under their schedule |
| Handing over work | `run_check` and `delegate_task` ([report 14](14-cross-machine-use-cases.md)) |

One rule keeps this simple: **a setup has no state.** It has no chat, memory, folder or desktop. If you delete it, no work is lost. A session copies the setup when it starts, so later changes do not affect running work.

### Idea 1. Setups

**What it is.** A saved way to start a session: name, agent, model and effort, starting instructions, skills, apps, permission level, machine, and whether it may borrow a desktop.

**Smallest version.** "Save as setup" in a session's menu, and a setup choice in "New session". A plain list to rename, edit and delete.

**Needs from the daemon.** A table of setups and a snapshot copied into each session. Start with setups stored on the machine that runs them.

**Risk.** A setup from a repository could widen permissions. Never read permissions, apps or machine from project files. Something may also be missing on another machine, so check before the start and say what is missing.

### Idea 2. Schedules with a quiet result

**What it is.** A setup, a project, a task and a time. Each run is a new session. The result is one of: **Nothing new**, **Has news**, **Needs you**, **Failed**, **Skipped**.

**Smallest version.** Daily, weekdays, weekly, or every few hours. Run now, Pause. One line per run in the history. "Nothing new" sends no notification, and its session is archived. The next run gets the last run's short note.

**Needs from the daemon.** A timer in the daemon on the machine that does the work, so your Mac can be closed. One record per planned time, with a unique key, so a restart cannot start it twice. A choice for missed times: skip, or run once. A "timer last checked" time that the app can show. A tool with which the agent states its result; no statement means Failed.

**Risk.** An agent can say "nothing new" when it did not look. Store facts next to the claim: commands run, exit codes, pictures. A sleeping MacBook misses times, so warn when it is chosen.

### Idea 3. Check first, then wake the agent

**What it is.** A command runs first. Only if it finds something does an agent start. Example: "Are there new failures on `main`?"

**Smallest version.** Use the **check** from report 14, a short file in the repository that you approve once and again when it changes. It gives one of three answers: nothing to do, wake the agent, or check broken. The output goes to the agent as data.

**Needs from the daemon.** Run the check with a time and output limit, before any session, worktree or desktop exists. Record "Nothing new · checked by script".

**Risk.** A broken check that looks like "nothing to do". Accept only an explicit answer. OpenBot [wakes the agent when its script fails](https://github.com/openbot-hub/openbot/blob/c5527c0991951bdf54c585ed8a8841068b379918/docs/architecture/agents.md?plain=1#L404). I would show a failure instead, because a broken script would otherwise cost a full run each time.

**Extra benefit [Inference].** It replaces webhooks at first. A daemon that is reachable only over Tailscale cannot receive a request from GitHub, but a check every 15 minutes can ask GitHub.

### Idea 4. Brakes for unattended runs

**What it is.** Limits for work that nobody watches. The daemon enforces them.

**Smallest version, with proposed values**

| Brake | Default |
| --- | --- |
| Longest run | 30 minutes |
| Runs at the same time per schedule | 1. A second one is skipped, with the reason |
| Same tool call repeated | Stop after 20 in a row |
| Continue by itself | Never in the first version |
| Failures | Pause after 3 in a row, or at once if a sign-in is missing |
| Usage | Do not start below 20% of the plan's limit, if the agent reports it ([report 10](10-usage.md)) |
| End date | 90 days, then it asks you |

**Needs from the daemon.** A run guard that counts time and tool calls, cancels the turn, and ends the agent's process if it ignores the cancel. A mark on each session: started by you, by a schedule, or by another agent. Scheduled work cannot create or change schedules, setups or permissions.

**Risk.** Limits that stop good work. Say which limit stopped it and offer "Continue here", which makes it a normal session with you present.

### Idea 5. A desktop loan for an absent user

**What it is.** The same pool as in report 12, with rules for the case that nobody is there.

**Smallest version**

1. **Borrow late.** The loan starts at the first desktop action, after the check and the build.
2. **You go first.** A session that you started passes a scheduled one in the queue.
3. **Do not wait for ever.** After 15 minutes without a desktop: "Skipped: no free desktop".
4. **Allowed apps are saved with the schedule.** You approve them when you create it, not at 07:00. Everything else is refused. The machine, app or setup changes: ask again.
5. **Stop at a sign-in.** The run saves a picture and a note, becomes "Needs you", and follows the normal waiting time from report 12: 30 minutes, or 10 if someone waits. Then the desktop goes back. When you answer later, the run starts again on a clean desktop.
6. **Never on this Mac.** Your real desktop cannot be used by a schedule in the first version. A Mac mini that only agents use may be.

**Needs from the daemon.** A priority and a longest wait in the queue, app permissions stored per schedule, and a picture at the start, at the end and on failure.

**Risk.** Runs that need a sign-in fail each time until sign-ins can be saved per project. Say this when the schedule is created. On the Mac mini, a locked screen stops everything, so check that first.

### Idea 6. Show it once (later)

**What it is.** You do the task on the agent's desktop or in the built-in browser. The app writes down the steps, and you save them as a check or as instructions in a setup.

**Smallest version.** Built-in browser only. Record pages and the names of controls, never what you type. The result is a text that you edit before saving.

**Needs from the daemon.** A recorder on the browser session, active only while you have control.

**Risk.** Steps break when the page changes, and names of controls can hold private data. Try it by hand with two real tasks before building it.

### Good first schedules

These are my suggestions, chosen from the ranked list in report 14 **[Inference]**.

| Schedule | Machine | Desktop |
| --- | --- | --- |
| Tests that began to fail on `main` since yesterday | `build-01` | No |
| Does the iOS app still build and open? | `mac-mini` | Simulator |
| Click through the checkout of the staging site | `build-01` | Yes |
| Updates, disk and services. Propose only | Each server | No |

### What to leave out

| Leave out | Why |
| --- | --- |
| Faces, voices, a list of characters | The list should show work, and you have one user |
| Automatic memory and self-written skills | Hidden changes to behaviour. Offer "Add to project instructions" with a diff |
| Agents that chat with each other, and group chats | Costly, and hard to follow. `delegate_task` gives one task and one result |
| A lead agent that chooses who answers | You choose the setup |
| Workflow canvas | A second product. One check plus one agent is enough |
| Agents that write to you first | Costs usage and attention without a request |
| Chat apps and webhooks | Need a public address or a cloud service. A check can ask instead |
| A finish check by a second model | Start with facts from the daemon and one clear result |
| Password filling | Private mode from report 13 comes first |
| One shared desktop or browser profile | It mixes focus, clipboard and accounts |

### Build order

1. Setups. Useful without schedules.
2. Schedules without a desktop, together with the brakes. Do not ship one without the other.
3. Check first.
4. Desktop loans for schedules, after the pool works for normal sessions.
5. Show it once, only if the test by hand is convincing.

## 7. Mockup screens

Shared setting: 1440x900, project `acme-api`, machines `This Mac`, `build-01`, `mac-mini`. Layout from report 13: left rail 48, session list 264, right rail 48. Colours and type from [05-ui-references.md](05-ui-references.md).

### Screen 1. Schedules

**Shows:** all schedules on all machines, with the runs of the selected one. Opened with a clock icon in the left rail. Main area x 48 to 1392.

**Header**

- "Schedules" · button **New schedule**
- Filters: "All", "Needs attention 1", "Paused 1"
- Machine line: "build-01 · timer checked 20 s ago" (green dot), "mac-mini · timer checked 14 s ago" (green dot)

**List, 560 wide, rows 64 high**

| Row | Second line | Right side |
| --- | --- | --- |
| "Click through checkout" | "acme-web · build-01 · weekdays 07:00" | Amber "Needs you" |
| "New failures on main" | "acme-api · build-01 · every 2 hours" | "Nothing new · 12:00" |
| "iOS app still opens" | "acme-ios · mac-mini · daily 06:30" | "1 news · today 06:41" |
| "Server health" | "build-01 · Mondays 08:00" | Grey "Paused after 3 failures" |

**Detail, right side**

- Title "New failures on main" · buttons **Run now**, **Pause**, and a menu with Edit, Duplicate, Delete
- Facts: "Setup: Test watcher · Codex", "Check first: `new-failures`", "Next: 14:00", "Ends 31 March"
- Week line: "42 looks · 40 by script · 2 agent runs · 6 min of agent time"
- Runs:
  - "12:00 · Nothing new · checked by script"
  - "10:00 · Has news · 2 tests began to fail · 3 min" · **Open session**
  - "04:00 to 08:00 · Nothing new · 3 runs" (folded)
  - "02:00 · Skipped · the last run was still working"
  - "Yesterday 22:00 · Failed · the check stopped after 60 s" · **Show output**

**States to draw:** no schedules ("Save a setup, then choose when it runs", button **New schedule**); machine offline ("mac-mini is offline. 2 runs missed"); timer stopped, in red ("The timer on build-01 stopped at 03:12. No schedule runs there", button **Restart timer**); paused after failures ("Codex is signed out on build-01", button **Sign in**).

### Screen 2. New schedule

**Shows:** a sheet, 640 wide, over the Schedules screen. One column, in the order of the questions that you would ask.

| Section | Elements and example copy |
| --- | --- |
| **What** | Name: "Click through checkout". Task: "Open the staging shop, buy one test item, and tell me only about problems." |
| **With** | Setup menu: "UI tester · Claude Code". Link "See what it can do" opens a summary: "Can edit files: no. Apps: none. Commands: tests only." |
| **Where** | Project "acme-web", branch "main". Machine "build-01". With This Mac chosen: "This Mac may be asleep at 07:00." |
| **When** | "Weekdays" at "07:00", "Lisbon time". Below: "Next: tomorrow 07:00". "If the machine was off:" **Skip** / Run once |
| **Check first** | Switch, on. "Run `staging-changed` first. No agent starts if it says there is nothing to do." |
| **Desktop** | Switch, on. "Borrows a desktop on build-01 when it needs one. Sessions you start go first." Apps: "Chromium · Full". Note: "It cannot sign in by itself. Use a page that needs no sign-in, or a test link." |
| **Limits** | One line: "Up to 30 min · one run at a time · pauses after 3 failures · ends in 90 days" · **Change** |
| **Tell me** | "When there is news, a failure, or it needs me" |

**Footer:** "It runs without asking you. Anything not listed here is refused." · **Cancel** · **Try it now** · **Save schedule**

**Rule:** the first **Save schedule** stays inactive until one try has finished. The hint says "Try it once first." This finds missing sign-ins and permissions while you are present.

**States to draw:** something missing on the machine ("The check `staging-changed` is not on main"); setup uses an app that is not connected on build-01; try running ("Trying it now · step 4 · 0:38", **Open session**); try passed ("It worked in 3 min. Result: Nothing new"); try needs a sign-in ("It stopped at a sign-in page. It will stop there each time").

### Screen 3. A scheduled session needs you

**Shows:** a normal session with the Computer panel from report 13. Session list, chat x 312 to 920, panel 472 wide.

**Session list**

- "Needs you" group: "Click through checkout" · "Scheduled · waiting 24 min" with a small clock icon
- Below it, the normal sessions. Quiet runs are not listed

**Chat**

- Line at the top: "Started by a schedule · weekdays 07:00 · nobody was watching" · link "Open schedule"
- Folded row: "Check first · staging changed · commit 81c0d2e"
- Folded row: "Tested checkout · 9 steps · stopped at step 9"
- Agent text: "The staging shop now asks for a sign-in before payment. I did not try to sign in."
- Request card, amber edge:
  - "Your turn: sign in"
  - "The shop opened a sign-in page at step 9."
  - "The desktop goes back to build-01 in 6 min. After that, the test starts again from step 1."
  - Buttons: **Take control privately**, **Skip this run**, **Pause schedule**

**Computer panel**

- "Own desktop on build-01" · "Held for you · 6 min left" · **Keep**
- Control line: "Paused. Nobody is in control" · **Take control**, **Stop**
- Live view with the sign-in page, "Live"
- Steps: "07:02:10 Opened shop", "07:02:31 Added Test mug", "07:03:05 Pressed Pay", "07:03:07 Sign-in page" (amber)
- Line at the bottom: "*Fix login on iPad* waits for a desktop · 1st in line"

**States to draw:** desktop already returned (last picture, "Last picture 07:33", button **Start again with me**); you are in control (from report 13); finished with news ("1 problem: the total is wrong on small screens", **Fix it**, **Dismiss**); stopped by a limit ("Stopped after 30 min", **Continue here**); skipped ("No free desktop for 15 min").

## Not verified

- **Nothing was run.** I saw no OpenBot screen, and I did not open the pictures on its site. Layout and behaviour come from texts, components and documents.
- **"No lock on the desktop"** means that I found none in the docs and the parts of the code that I read.
- **Docs and code can differ.** Report 06 found one outdated document. I checked defaults in the code only where the link goes to a code file.
- **Issues:** I read ten on their web pages through a summarising tool; for the others in the table I read only the title. GitHub's API limit stopped a full reading. For #28935 and #15907 the page summary said "open", while the API said "closed". I used the API.
- **How common the problems are** is unknown. I chose issues by topic and number of comments.
- **Token numbers** are measurements by users, not mine.
- **The mobile app** was read as a list of screens and a design document.
- **For the ADE, to test:** whether agents state "nothing new" honestly; whether a cancelled turn really stops in each agent; whether each agent reports its remaining limit; how a schedule behaves on a locked Mac mini.
- **All limits and times in section 6 are proposals,** except those marked as coming from report 12.

## Sources

- [OpenBot at `c5527c0`](https://github.com/openbot-hub/openbot/tree/c5527c0991951bdf54c585ed8a8841068b379918): mainly `docs/architecture/agents.md`, `computer-use.md`, `browser.md`, `channels-and-messaging.md`, `integrations.md`, `runners.md`, `events.md`, `docs/glossary.md`, and the code files linked above. Read as untrusted text; nothing was built or run. Six newer commits existed on the main branch and were not read.
- OpenBot news: [agents have workspaces](https://openbot.run/news/every-agent-gets-a-workspace), [routines](https://openbot.run/news/routines-give-an-agent-a-schedule), [channels](https://openbot.run/news/channels-put-agents-in-one-room), [introduction](https://openbot.run/news/introducing-openbot).
