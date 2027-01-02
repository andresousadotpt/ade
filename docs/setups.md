# Saved setups: contract

A setup is a saved way to start a session. It builds on [sessions.md](sessions.md), [shared-settings.md](shared-settings.md), [connected-apps.md](connected-apps.md) and [variables.md](variables.md). Report [17](research/17-bots.md), mockup 06.

## Status

Built: the form, the dialog, **Save as a setup** for a session, the permission, and the phone. Two servers on one computer try it with the pretend agent.

Tried once with [real Claude](real-agent.md#claude-in-the-app-on-linux). **Not tried:** other real agents. What an agent says about an edit differs from one to the other, so the permission can ask more often than you expect.

## Words

- **Setup:** the choices of a new session under a name. It has no chat, no memory and no folder of its own. When you delete it, no work is lost.
- A session copies what it needs when it starts. Later changes of the setup don't change it.

## What is in it

```ts
type Setup = {
  name: string                                       // 1 to 80 characters
  server: { machine: string; name: string } | null   // null: the one that is chosen in the form
  project: { name: string; path: string; machine: string; roots: string[]; inside: string }   // path: on machine. inside: the folder in the project
  agent: { id: string; name: string }
  options: Record<string, string>                    // model, and how hard it thinks
  model: string | null                               // for people
  worktree: boolean
  permission: "ask" | "edits"
  text: string                                       // the first message, can be empty. At most 20,000 characters
  apps: SetupApp[] | null                            // null: all that the project may use
  variables: string[]                                // names, at most 50
}
type SetupApp = { id: string; app: string; account: string | null; place: string }   // place: SHA-256 of the address or the command
type SavedSetup = Setup & { id: string; by: string; at: number }                     // by: the machine that saved it last
```

- **Never a value of a variable**, only names. ADE looks at the first message for keys, as with each message that you send.
- ADE looks for values of secrets in all of it before it saves. The value of a variable that isn't a secret is not looked for.
- No images.
- `roots` are the first commits of the project. So another server finds its own folder of the same project. Without Git, a setup works only on the server where that folder is.
- The ids of apps differ on each server. So an app is the same one when its address or its command is, and its account has the same name.

## Where it is kept

As the item `setup/<id>` of the [shared settings](shared-settings.md). So every server of the group has all setups, and a computer alone has its own. Everybody who can read one of these servers can read them. ADE lists at most 200: first those that this server saved, and then the newest.

**A hacked server of the group can change a setup.** So a setup never starts anything by itself. It fills the form, with hidden characters made visible, and there you see the task, the agent, the server and the permission, and then you press **Start**.

## Permission

| Choice | What happens without asking |
| --- | --- |
| **Ask before each step** | What the agent does by itself in its mode that asks. This is how every session began until now |
| **Edit files without asking** | Also changes of files in the separate copy. Commands, and everything else, still ask |

The second one needs a separate copy and an agent with a mode that asks. ADE answers **Allow once** for you, only when all of this is true:

- The agent says that it is an edit, and said so from the start. Its request has only fields that ADE knows, and names each file with its whole path.
- Each file is in the separate copy. No part of its path is a link, and the file has no second name in another place (a hard link).
- No part of its path begins with a dot, and it isn't a file with settings of an agent or of Git, such as `opencode.json`, `AGENTS.md`, `CLAUDE.md`, `config` or `HEAD`. Such a file could allow more, or make `git status` run a program.
- It isn't a tool of an app.
- The session has no text that other people wrote.

**Files that run later, such as scripts, tests, `package.json` and build files, change without asking.** Look at the changes before you run, merge or push something.

ADE believes what the agent program says about its own request. What a command does that you allowed before can change with the files that it uses. A helper doesn't get this permission from its asker.

The chat shows the permission above the field for messages, and **Ask again** ends it. Nothing turns it on in a running session.

**You can switch this off for all servers:** [Settings > Agents and approvals](settings.md#approvals). Then every agent asks before each edit, whatever its setup says.

## Apps and variables

- **Apps:** the agent of this session gets only these, and its helpers, too. An app that the project or this agent may not use is missing. This is only about the apps of ADE: tool servers in the settings of the agent itself stay.
- **Variables:** the session starts only when each of these names has a value for this project. It gives the agent nothing: each use asks, as always.

## When something is missing

The server where it should run looks, when you choose the setup and again when the session starts. It says all that is missing at once, and starts nothing:

- the agent, or the model
- the project, or the folder
- an app or its account, or its right for this project
- a variable

When the server of a setup left the group, or doesn't answer, the form says so.

## For the app

| Request | Answer |
| --- | --- |
| `GET /setups` | `{setups: SavedSetup[]}`, by name. An item that can't be read is left out |
| `POST /setups` | `{id: string \| null, setup}` saves it. `{id}`. Wrong input is `400` with `{error}` |
| `POST /setups/:id/remove` | `{ok: true}` |
| `POST /setups/check` | `{setup}`, for this server. `{folder: string \| null, agent: string \| null, apps: string[] \| null, appNames: string[] \| null, missing}`. `appNames` is what these accounts are called here. `missing` is `{what: "project" \| "agent" \| "model" \| "app" \| "variable", words}[]`, and the words are for people |
| `GET /setups/choices?path=` | `{apps: {id, name, agents}[], variables: string[]}`: what a session in this folder may use. `agents` has the ids of the agents that may use an app, or `null` for all |
| `POST /setups/about` | `{folder, apps: string[] \| null}` gives `{project, apps}` as they go into a setup. `{session}` instead gives those of a session, with `options` and `text`, its first message |
| `POST /sessions/setup` | As `POST /sessions`, with `{setup: string \| null, permission, apps: string[] \| null, variables: string[]}`. `apps` are ids of accounts here. A path of its own, so that an older server says no and doesn't ignore a part |
| `POST /sessions/:id/ask-again` | `{ok: true}` |

A phone can read setups, check one, start from one, and end a permission. It can't save one. Its sessions always get a separate copy, whatever the setup says. For a project that had no session yet, it hears only that, and nothing about folders, apps or variables. A session goes on with its permission after the phone is removed.

An agent of `GET /agents` has `asks: boolean`, for a mode that asks. A session has `setup: string | null`, `permission: "ask" | "edits"`, and `apps: string[] | null`. `{type: "shared"}` on the WebSocket says that setups can have changed.

## In the app

- **New session** gets a button for setups. It lists them, each with its agent and its server, and has **Save as a setup**. For the one that is chosen, **Change or delete** saves the form as it is now, with another name too, or deletes it.
- As in mockup 06, the server and the folder stand below the field, and the agent, its model, the permission and the apps in it.
- The dialog asks for the name, whether it always runs on this server, and which variables it needs.
- The row of choices gets the permission, and the apps when the project may use some.
- What is missing stands under the form, and **Start** is off. Another choice in its place takes the line away. The server looks at all of it again when the session starts.
- The menu of a session has **Save as a setup**. It opens the form with the choices of that session.
- The phone has a row for setups in its form.
