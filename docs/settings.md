# Settings: contract

What the page Settings has, which settings belong to one computer, and which ones count for all of them. Mockups 29, 40 and 41. It builds on the [shared settings](shared-settings.md).

## Status

Built on 2 January 2027, and tested on Linux with the pretend agent: one app and two real servers. **Not tested yet:** two real computers, the cost that real agents report, a database with thousands of sessions, and macOS.

The app suite `shared-settings` goes through the pages with two servers: how a session begins, no edit without asking, a colour, both limits, a setting that two computers sync, a setup that both changed at the same time, and a clean-up. The server tests try the limits, the rule for edits, and what a clean-up must not delete.

## The pages

| Group | Page | Whose |
| --- | --- | --- |
| On this computer | This computer, Appearance, Shortcuts, Notifications, Phones | This computer |
| Shared by all servers | Agents and approvals, Projects, Usage limits | Every computer of the group has a copy. Any of them can change it |
| | About | This computer |

Different from the mockups:

- **GitHub and GitLab** are apps of the Marketplace, as [apps.md](apps.md) decided. So there is no page for them.
- **Start when you log in** and **About and updates** are there only in the [installed app](installed-app.md), for now on Linux. The screen access comes with [computer use](README.md#decided). Nothing is shown for them before.
- **Phones** has a page here, because a phone is connected to one computer.

## Personal settings

They stay on each computer. The user can choose to sync any of them: **This computer > Sync personal settings**, or **Servers > Shared settings**.

| Name | Setting | Content |
| --- | --- | --- |
| `text-size` | Text size | `"small"`, `"normal"` or `"large"` |
| `notifications` | Notifications | `true` or `false` |
| `favourite-models` | Favourite models | The list of models with a star, at most 50 |
| `side-width` | Width of the panel beside a chat | A number of pixels |
| `thoughts` | Whether the lines with what an agent thinks begin open | `"closed"` or `"open"` |
| `links-view` | Links as a map or as a list | `"map"` or `"list"` |

- A synced one is the item `setting/app/<name>`.
- **Each computer chooses for itself.** The choice is not shared. So a laptop can follow the others, and a computer with a small screen can keep its own text size.
- **When you turn it on,** and the group has a value already, this computer takes that value. The app shows both values before. Without one, the value of this computer is the first.
- After that, a change here goes to the group, and a change there comes here. A change that could not be sent is sent at the next start of the app, before anything is taken.
- **When you turn it off,** this computer keeps the value that it has. The others go on.
- Content that isn't allowed in this table is not taken. Another ADE, or a hacked server, can write anything.
- These are not in the list, because they mean something on one computer only: the last folder and agent, what is open, the projects in Issues (they belong to an account of this computer), and problems that you dismissed.
- A phone keeps its own, and can't sync.

## Shared by all servers

### How a session begins

`setting/agents/<agent>` is `{options: {[id]: value}}`, for each agent: the model, the effort, and what else it offers. The form for a new session begins with them. The user can choose something else there. A setup brings its own.

- An agent has other models on another server, or after an update. What it doesn't offer there is left out, and the form shows what the agent itself would take.
- When another model is the one that was used last, nobody knows if this one has the same efforts. If the agent doesn't accept one, the chat says so, and the session goes on with what the agent takes.
- Helpers and schedules don't use it. An agent or a setup says what they use. Nor does a phone, because it hears nothing of the shared settings.

### Approvals

`setting/edits` is `"setup"` or `"never"`. Without it, it is `"setup"`.

- `"setup"`: a [setup](setups.md) can say that the agent edits files in its own copy without asking.
- `"never"`: no setup can. The agent asks before each edit, on every server, also in sessions that run already, in schedules, and for everything that begins later. Each server enforces this itself.
- `"never"` also counts for agents that another server asks for, and for files that it writes here through a [link](links.md), also one with full access. A command that such an agent runs doesn't ask, and a command can change files, too.
- An agent without a mode that asks decides by itself, as in every session. ADE can only answer what an agent asks.
- Content that is something else counts as `"never"`.

### After a restart

`setting/after-restart` is `"go-on"` or `"wait"`. Without it, it is `"go-on"`: what was cut off when a server stopped goes on by itself when it starts again. [chat.md](chat.md#after-a-restart) says when, and when not. Content that is something else counts as `"wait"`.

### After a limit

`setting/after-limit` is `"go-on"` or `"wait"`. Without it, it is `"wait"`: what the limit of a plan ended waits for the user. With `"go-on"`, it goes on by itself when the limit ends, if the agent said when. [chat.md](chat.md#after-a-limit) says more. Content that is something else counts as `"wait"`.

### Projects

`setting/project-colours` is `{[name]: number}`, with a number from 0 to 9 for each project to which the user gave a colour. At most 300. The others get one by themselves, and it can be another one on each computer.

### Usage limits

`setting/limits` is `{hours: number | null, cost: {amount: number, currency: string} | null}`. Without it, there are none.

| Limit | Counts | Possible |
| --- | --- | --- |
| Hours of work | All turns that ended on this server in the last 24 hours | 1 to 1,000 |
| Cost | What the agents said for the last 30 days, in this currency | 1 to 1,000,000 |

- **Each server counts its own work,** and enforces the limit itself. Three servers can use three times as much.
- When a server has reached one, **nothing starts there without you:** no schedule, and no helper, also none for an agent on another server. A schedule notes the run as skipped, and says why. What works already goes on.
- **You can always go on.** A message from you, and **Run now**, start as before.
- A session that did not go on after a restart because of this [can wait for it](chat.md#after-a-limit).
- It is no limit of your bill. Agents calculate the cost with list prices, and some say none. See [usage.md](usage.md#cost).
- Content that is something else counts as no limit, and the page says that it can't read it.
- `GET /limits` answers with what counts on this server now: `{ms, costs: {currency, amount}[], reached: string | null}`. `ms` is the work of the last 24 hours, and `reached` says which limit is reached. Not for phones.

## Two changes at the same time

The later one counts, and the other one is kept, as [shared-settings.md](shared-settings.md#what-follows-from-the-changes) says. **Servers > Shared settings** then has a line for each such setting and each setup: "Changed in two places. Using mac-mini's version from 13:40, and This Mac's from 13:35 is kept", and **Compare**.

**Compare** shows what is different, who wrote each one, and when. It compares all that is written down, and not only the words on the page: when two servers, agents or accounts have the same name, it shows their ids, too. A part that this ADE doesn't know is called "Unknown". **Use this one** writes that content again in the name of this computer. That ends it, also when it is the one that counts already. Someone who changes it in the meantime wins, as with every other change.

## Clean up

**This computer > Sessions and history** says how many sessions are settled, and how much space everything takes. **Clean up** deletes settled sessions that nothing happened in for 7, 30 or 90 days, or all of them.

**What goes:** the chat, the results of its tools, its images, and its separate copy. Files in the copy that Git ignores, such as `.env`, go too. The dialog says all of this, with the number of sessions and copies and their names, before anything is deleted.

**What stays:**

- every branch and every commit of the project
- the numbers for the page Usage, and the history of a schedule
- the log of the commands that used secrets
- what the agent itself saved. ADE doesn't touch the files of an agent

**A session stays, and the dialog says why,** when

- its copy has changes that are not committed, also in files that Git was told to overlook with `git update-index`,
- its copy has commits that are on no branch, also ones that only its own history knows. What a branch was before, such as a commit that was made better, doesn't count, because the branch stays and remembers it,
- another repository, or another copy, is inside its copy, also in a folder that Git ignores,
- Git gave no answer, or doesn't know the copy any more,
- a folder in the copy belongs to somebody else, so that ADE can't delete all of it,
- something works in its copy, or a terminal is open there, or Git has a lock on it,
- it belongs together with one that stays: an agent, and the helpers that it asked.

| Request | Answer |
| --- | --- |
| `GET /cleanup?days=30` | `{settled: number, go: {id, title, copy: boolean}[], stay: {id, title, why}[]}`. `days` is 0, 7, 30 or 90. 0 means all |
| `POST /cleanup` with `{ids: string[]}` | `{gone: string[], stay: {id, title, why}[]}`. Only what the user saw can go, and the server looks at each one again. While a session goes, nobody can open it again, and a message to it gets an error |

Only for the app on a computer, and for one that may control the server. Never for phones, and never for other servers.

The app hears `{type: "gone", sessionIds}` on the WebSocket, and so does a phone. They forget these sessions in their memory and on their disk. An app that was closed notices when it connects.

An image that came in less than a day ago stays in its folder until a later clean-up, or the next start after that day.

The database keeps the room for later. When more than a quarter of it is empty and nothing works, ADE gives the room back to the disk.

## The search

It also finds the servers by their names, the map of the links, the shared settings and the variables, under **Servers**, each with **Open**.

## What this protects, and what it doesn't

- Any server of the group can change the shared settings, also a hacked one. It can take away a limit, or the rule that agents always ask, and it can change a setup. It can't change what is set on one server only, such as the apps that may use it.
- A server that is off keeps the old rule until it hears from another one.
