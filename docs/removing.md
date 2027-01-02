# Removing and losing a computer: contract

What the app does when a computer goes away, and what keeps your settings when it was the only one. It builds on [servers.md](servers.md), [shared-settings.md](shared-settings.md) and [schedules.md](schedules.md). Mockups 30 and 36.

## Status

Built on 2 January 2027. The app suite `removing` retires one server with a move, loses another one that is off, and goes on with its list after a restart of the app, with four servers on one computer and a pretend agent.

Not tested: **Open Tailscale** on a Mac, a real computer that was lost, two real computers, and a list with real accounts.

Different from the mockups:

- **ADE can't end a sign-in at another company.** It doesn't have the password, and the agents keep their sign-ins themselves. So the list says what was signed in there, and you tick what you have done. The mockup has **Revoke**.
- **ADE doesn't know about access that it didn't make**, such as a key for SSH or a sign-in of `gh` on that computer. The list says so.

## Removing asks what happened

**Remove** first asks, and nothing is chosen for you:

| Answer | What follows |
| --- | --- |
| **I'm retiring it** | First its schedules, then what is lost, then **Remove** |
| **It is lost, broken or hacked** | A list of what to cut off. It can be closed and finished later |

The top of the dialog says on how many other computers your settings are.

Removing itself is the same in both: the computer leaves the group for good, see [shared-settings.md](shared-settings.md#leaving-and-removing-a-machine).

## The list for a lost one

| Row | When it is there | Who does it |
| --- | --- | --- |
| Remove it from Tailscale | One of its addresses is in a Tailscale network | You, on the page of Tailscale |
| Stop trusting it | Always | ADE, after **Confirm**. It removes its key and its links |
| The sign-in of each agent | The agent was used there, or ADE can't tell | You, in your account there |
| Each account of a connected app | It was connected there | You, in your account there |
| Variables | It knew secrets | You, on the page Environment, which lists what to replace |

- **Stop trusting it** works also when that computer is off, and when you close the list before, it is not done. The list says so, and so does the page with all servers.
- The app makes the list from what that server said the last time. So it keeps for each other server its schedules, the names of its connected apps and their accounts, and the names of its secrets. It keeps at most 200,000 characters of one server. **It keeps no values and no tokens.** When a server leaves the group without this list, all of it is deleted.
- A hacked server can have said something false before. The list can therefore miss something, and it says that.
- The list stays in this app until it is finished, or until you throw it away. Other computers don't see it.
- While a list is open, the page with all servers has a line with **Continue**.

## Schedules of a computer that goes

A schedule lives on one server. Moving it makes a new one on another server, with the same times and limits. The history stays behind.

- For each schedule you choose the server, or **Don't move**. At first it is one that has everything for it, and not this computer when there is another one. When something is missing there, the row says what, and it can't be moved there.
- **Everything that a schedule may do is in the list, before you say yes:** its task, its commands, and whether it edits files. Its text comes from the old server.
- **From a lost one, no rights come along.** It could have changed them before. Its commands without asking are left out, and the agent asks before it edits files. The dialog says so. You can add them again under **Edit**.
- **While the old server is connected,** the schedule is paused there first. Only then is it made on the other one, so it never runs twice. When that fails, it goes on at the old one.
- **From a lost one,** nobody can pause it there. The dialog says that it may run there, too.
- One that is paused, or has ended, is not moved.
- **Pause them** is there instead of moving, when the old server is connected.

A computer that [stops running agents](first-run.md#changing-the-role-later) keeps its schedules. They wait, and miss their times. The question before it says how many there are, with **Move schedules**.

## What was never pushed

The list says how many sessions of that server had changed files when the app last heard of it. That is what ADE knows: it doesn't know which commits were pushed.

## More access that a computer asks for

When more access waits for a yes, the card says:

- what the agents of that computer could then do, in one sentence
- which computer made this change, by its name and its key
- "If you didn't make this change, … may be hacked"

**Cut off …** opens the list for a lost one. The main button keeps what counts now: **Keep asking me**, when the rule is "Ask before acting". It is not there for a change that was made on this computer.

## Only one server

With one computer in the group and no backup, losing it loses the settings. As soon as there is a setup, a shared setting or a variable, the page with all servers says so, with **Add a second server**, **Make a backup** and **Not now**. **Not now** is remembered.

## Help on the way

- **Tailscale** is signed out or off, and you want to add a computer: a card says so before the other steps, with "Use the same Tailscale account on all your devices". On a Mac, **Open Tailscale** opens the app. On Linux, the card has the command `tailscale up` to copy. **Not now** goes on without it. ADE signs in nowhere, and changes nothing in Tailscale.
- **Adding a phone** is two short steps, and the code has large digits.

## A copy that is behind

On Shared settings, a computer that hasn't got every change yet has **Show changes**. It lists which settings these are, and for links it says that the old permissions count there until it hears of them. `GET /shared` gives `behind: string[]` for each other machine: the names of these items, at most 100.

## Checks

- Unit tests: what the list has for a server that was never used, one with every kind of row, and one that said too much. What is left out of a schedule from a lost one. The first choice of a server. A saved list with nonsense in it.
- Rust: `behind` names exactly what the other one hasn't got. Nothing planned runs on a computer that only controls others.
- App suite `removing`, with two other servers: retiring with a move, a lost one that is off, closing the list and going on after a restart of the app, a server that can't take a schedule, and nothing that stays saved at the end.
