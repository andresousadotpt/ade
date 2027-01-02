# First run, and the role of a computer

## Status

Built on 1 January 2027. The app suite `first-run` goes through both roles with an empty folder. Not tested: a Mac, a real agent, a real phone, and two real computers.

## What this page is about

A computer either **runs agents**, or **only controls other computers**. The user says which one when ADE starts for the first time, and can change it later. This page is the contract between the server, the desktop shell and the page. The background is [report 20](research/20-onboarding.md), and the pictures are the mockups 34, 35, 36 and 39.

## The two roles

| | Run agents here | Only control other computers |
| --- | --- | --- |
| In the files | `server` | `client` |
| Agents, sessions and terminals on this computer | Yes | No |
| Ports for phones and for other computers | Yes | No |
| The app uses servers on other computers | Yes | Yes |
| Shared settings, and a backup of them | Yes | Yes |

**A client still has a helper.** Something must hold the key of this computer, its copy of the shared settings and the connections over SSH. That is the same program, started as `ade-daemon --client`. It starts with the app and ends with it, so nothing runs in the background. It listens on 127.0.0.1 for this app only.

A server also ends with the app, as before: when the user quits ADE, the agents on this computer stop. They [go on](chat.md#after-a-restart) when ADE starts again. Only a server that was [installed](install.md) on another computer goes on by itself, and an [installed app](installed-app.md#start-when-you-log-in) that may start with the computer.

## What the helper refuses

`--client` can't be used together with `--agents`, `--bench`, `--service`, `--machine-port` or `--phone-port`.

- No agent can start, because it knows none.
- It opens no terminal, and doesn't answer the program `ade` in the user's own terminal.
- Each request that changes something gets `409` with `This computer only controls other computers`. The exceptions are the requests about the group (`/shared/…`), another server (`/servers/…`), installing over SSH (`/installs…`), the backup (`/backup/…`), and deleting a separate copy of a project (`/copies/remove`).
- Over the WebSocket, it takes only `hello`, `subscribe`, `unsubscribe` and `ping`. Each other message gets an error with the same words.
- It takes no new value of a variable that someone sealed for it. What is taken away from it goes away. A value that waits is taken when the computer runs agents again.
- Everything can still be read. Old sessions and variables of this computer stay on its disk.
- Its schedules stay, too, but none runs. They miss their times until it runs agents again.

## How the others know

The card of a computer in the group, `machine/<id>`, gets `"client": true`. Without it, the computer is a server. Only the computer itself can say this, like its addresses. When another one changes its name, the rest of the card stays.

The server writes it into its own card at each start, when it is not what the card says. `GET /shared` gives `client` for each machine.

A client is not in the list of servers of any app, can't be chosen for a session, and gets no variables. It stays in "Apps that can use it", and under Shared settings, because it has a full copy. A computer that was hacked can call itself a client, too, so nothing may go away without a word:

- The list of servers says which other computers are in the group.
- Shared settings has a button to remove each of them, with the same question as for a server.
- Variables that a client has from before stay in the page Environment, with its name. Those that a server has, too, can be deleted there, but not replaced. What only a client has is counted there, because nobody else knows its name.
- A client takes `null` only from itself and from a computer that may use it, and nobody may at first. So after **Delete**, its box stays in `GET /shared` until the client signs its own `null`, which it does when it lost the variable. The dialog says so. After the client was removed, "Replace these" names it, unless it had said that before.

## What the desktop shell keeps

`computer.json` in the folder of the app, with the rights 0600:

```json
{ "role": "client", "step": "start" }
```

- `role`: `server`, `client`, or `null` while the user has not chosen.
- `step`: `role` (the choice), `start` (the first task, or the first server), or `done`.

Without this file, ADE looks for the database of a server. When there is one, it is `server` and `done`, so someone who updates ADE sees no first run. Otherwise, and when the file can't be read, it is `null` and `role`. The file is written before anything starts, because the helper makes a database, too.

While the computer is no server, an empty file `no-server` lies next to that database. So when `computer.json` is lost, ADE asks again, and doesn't make a server of a client.

Until the user has chosen, the helper runs. A choice is written to the disk first, and then the server starts again in its new role. With `ADE_URL`, the server belongs to someone else: it is always `server` and `done`, and the role can't be changed in the app.

The page reaches this through the bridge:

| Call | What it does |
| --- | --- |
| `setup()` | Gives `{ role, step, fixed }` at once, because the first screen depends on it. `fixed`: the role can't be changed here |
| `setRole(role)` | Saves the role, and answers when the server of that role runs. It doesn't change the step |
| `setStep(step)` | Saves the step |

The shell checks both values. Nothing else can come in this way.

## The screens

Each of them fills the window, without the bars at the sides. Closing the app goes on at the same one.

1. **What will this computer do?** Two cards, and "Run agents here" is chosen. Continue saves the role. "Restore from a backup" opens the same dialog as [Shared settings](backup.md). A restored backup changes nothing about the role.
2. **This Mac is ready**, for a server. The agents of this computer, the form for the first task, and a way to add a phone or another computer. ADE can't know whether an agent is signed in before it starts, so a new one says "Not used here yet", with a button to sign in. A started task or "Skip and look around" ends the first run.
3. **No computer runs agents yet**, for a client. Install ADE on another computer over SSH, use an invitation, or run agents here instead. When all others in its group are clients, too, it has to leave the group before it can use an invitation, so there is a button for that. The line below says whether Tailscale is connected. This screen is there each time a client has no server, also after the first run. As soon as a server is in the group, the app opens, and the page of that server says what is missing when it doesn't let this app in.

**Not there, and why:**

- **Screen access** (mockup 39). Nothing in ADE can use a screen yet, and the helper for the permission needs a Mac (issue #25). The issue says that the step isn't shown where the system can't do it. At the moment, that is everywhere.
- **"mac-mini already runs agents"** (mockup 34). ADE would have to knock at every computer of the Tailscale network, before the user has chosen anything. To join, an invitation from that computer is needed anyway.
- **Installing an agent** (mockup 35). That is in the [marketplace](marketplace.md#agents). Without any agent, this screen leads there, and the first run is over then.

## Changing the role later

Settings, This computer, "Run agents here".

- **On:** the server starts again with its agents and ports. Its old sessions are back. Phones and apps that could use it before can do that again, and the page says so.
- **Off:** a dialog says first what ends. Agents that work here stop, and open terminals end with what runs in them. The sessions stay on this computer, and are back when it is turned on again. Phones and other computers can't reach it any more. When there is no other server, it says that no computer runs agents then. It also says that this computer keeps its copy of the settings and its variables, so nothing has to be saved first.

A computer that becomes a client stays in the group with its key. Variables that it has stay on its disk, sealed for its own key.
