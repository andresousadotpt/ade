# Commands of a project: contract

Issue #51. It adds to [sessions.md](sessions.md), [chat.md](chat.md) and [servers.md](servers.md). What those pages say still counts.

## Status

Built, on the server and in the app. Tested with the pretend agent on Linux: the yes, a changed file, a copy that an agent changed, a stop, a restart in the middle, settling, and the buttons.

**Not tried:** a Mac, the zsh shell, a real agent, and a real package manager with a long install.

## What it is

A project has commands with a name. Each one runs at one of these times:

| `when` | When it runs |
| --- | --- |
| `button` | When the user clicks it. It opens a tab in the terminal of the session, in the top folder of the project or its copy |
| `new_copy` | In each new separate copy, before the agent gets its first message |
| `settle` | When the user settles a session that has a separate copy, to clean up |

They come from two places:

- **From here.** The user writes them in the app. They are saved on that server, and only for this project.
- **From the repository,** in the file `.ade/commands.json`, so that everybody has the same. Another person may have written them, so each one needs a yes first.

## The file

```json
{
  "commands": [
    { "name": "Install", "command": "pnpm install", "when": "new_copy" },
    { "name": "Test", "command": "pnpm test" }
  ]
}
```

- ADE reads it in the folder of the project itself, and never in a copy. So an agent that works in a copy changes nothing with its own file. It doesn't have to be committed.
- Without `when`, it is a button.
- At most 30 commands and 64 KiB. ADE follows no links to it. A file with a mistake gives no command at all, and the app says what is wrong.

Both kinds: a name of at most 40 characters, and a command of at most 1,000 bytes in one line. No control characters. The app shows other hidden characters by their code, and the whole command before **Allow**.

In a button, no `!` in front of a word, and no `^` at the start: a shell would put an earlier command of its history there, and nobody has looked at that.

## The yes

- A yes counts for one project on one server, and for exactly this name, command and time. When one of them changes, ADE asks again. The user can take a yes back, also while an earlier command still runs.
- Without a yes, nothing of the file runs. In a new copy, the chat says that, and the agent starts anyway. This is also so for a schedule, where nobody is there to ask.
- The form for a new session says before the start which commands will run and which ones need a yes.
- **A yes counts for the command, and not for the files that it uses.** `pnpm install` also runs scripts of the project. This is as if the user typed it. The app says so.

## Which sessions

- `new_copy` runs for a session of the user or of a schedule in a separate copy. It does **not** run for an agent that another agent asked for, nor in a copy for another server. Their code comes from an agent, and nobody has looked at it.
- `settle` runs for the same sessions, when the user settles them. It does not run when a schedule settles its own run.
- A server that only controls others has no commands.
- A phone can't see or change commands. But it can settle a session, and then the commands clean up.

## How they run

- `new_copy` and `settle`: `/bin/sh -c` in the top folder of the copy, one after another, without input, for at most 30 minutes each, and 10 minutes for `settle`. In the clean environment of [variables.md](variables.md), with the **plain** variables of the project for `development`. They get no secret.
- **Only in that copy.** ADE knows where it made it, and looks for no other folder. When the copy is gone, or is no copy of this project any more, nothing runs, and the chat says why. The same counts for a button.
- `ADE_PROJECT` is the path of the project itself. So `cp "$ADE_PROJECT/.env" .` brings a file that Git doesn't know.
- A button types its command into a new shell of the user, like each terminal of ADE. So it has what a terminal has, and of ADE only `ADE_PROJECT`. After the command, the shell is still there. When the connection comes back, the terminal is new and the command doesn't run again.
- Each `new_copy` is a row in the chat: **Prepare**, the command, how long it took, and its output. When one fails, the next ones still run.
- **Stop** ends the one that runs and leaves out the others. Messages that the user sends meanwhile wait, like during a turn.
- The agent hears in its first message which commands ran and how they ended, and not their output. It hears how many did not run without a yes, and not what they are. The chat also says only how many, because a side chat reads it.
- When the server ends in the middle, the next one runs them again from the start. This is also so for those that clean up. A copy of the data runs none of them.
- `settle` runs after the session is settled, in the background. The row **Clean up** comes when it is over. The copy can't be deleted meanwhile. A new message waits until it has ended. They run once for each time that the user settles the session.
- When another session still works in the copy, nothing cleans up, and the chat says so.

## HTTP

Not for phones.

```ts
type ProjectCommand = { id: string; name: string; command: string; when: "button" | "new_copy" | "settle"; shared: boolean /* from the repository */; allowed: boolean }
```

| Call | Answer |
| --- | --- |
| `GET /commands?folder=` or `?session=` | `{project, path, commands: ProjectCommand[], problem: string \| null}`. The file first, then those from here, both in their order. `problem`: why the file can't be used |
| `POST /commands` with `{folder, id?, name, command, when}` | `{id}`. Only for those from here. `400` when it isn't allowed, and when the value of a secret is in it |
| `POST /commands/:id/remove` with `{folder}` | `{ok: true}` |
| `POST /commands/:id/allow` with `{folder, allow: boolean}` | `{ok: true}`. Only for those of the file. The id is the SHA-256 of the name, the command and the time. `409` when the file has no such command any more |

`term_open` gets `command?: string`, the id. The server looks the command up, and refuses one that isn't a button or has no yes.

## The app

- **Servers, a server, Projects:** each project has **Commands**. The dialog has both kinds, with **Allow** for those of the file, and a form to add, edit and delete.
- **Chat:** the button with the arrow in the header lists the buttons of the project. They are also in a row in the terminal, where there is room.
- **New session:** under the choices, for a new worktree: what runs first, and what needs a yes.

## Not included

- Secrets for these commands. Type `ade run` in the command of a button, and ADE asks as always.
- Commands that are the same on all servers, apart from the file.
- Buttons on the phone.
