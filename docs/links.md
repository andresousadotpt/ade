# Links between servers: contract

What agents on one server may do on another one. It builds on [shared-settings.md](shared-settings.md) and [servers.md](servers.md). Reports [14](research/14-cross-machine-use-cases.md) and [18](research/18-shared-configuration.md), mockups 18 and 22.

## Status

Built: the rules and who enforces them, the tools for agents, the code that goes over, the map and its list, and the cards in the chats. Three servers on one computer try each rule against each kind of action, and a link that goes away in the middle of a task. A second agent did the security review, and its attacks are tests now.

Not tried: two real computers, Tailscale, a Mac, real agents, and the real Git LFS. Not built: looking at the screen of the other server, as mockup 22 shows it. That comes with computer use.

## Words

- **Link:** agents on one server may use another one. It goes one way.
- **From** and **to:** "hetzner-1 to This Mac" means that agents on hetzner-1 may use This Mac.
- **Task:** one command or one file that an agent wants on the other server.

## What a link allows

| | Read only | Ask before acting | Edit files without asking | Automatic | Full access |
| --- | --- | --- | --- | --- | --- |
| Read projects, sessions and files | Yes | Yes | Yes | Yes | Yes |
| Send code to a separate copy | No | Yes | Yes | Yes | Yes |
| Write a file in this copy | No | Asks | Yes | Yes | Yes |
| Run a command in this copy | No | Asks | Asks | Asks once for each command | Yes |

- **When the group says that [no agent edits without asking](settings.md#approvals)**, each file asks here, too, whatever the link says.
- **A link counts for all projects, or for the ones that you choose.** For any other project, the answer is the same as for one that doesn't exist.
- **Automatic:** when you allow a command, the same command in the same folder of the same project runs again without asking, also in later sessions. The link shows these commands, and you can take each one back.
- **An agent that got text of other people**, such as an issue, always asks before it writes or runs something, whatever the link says. It can't look at another server, because nobody would be asked. `run_on_server` with a yes still works.
- ADE sends no value that it knows as a secret: not in a look, a command or a file that is not committed. When it can't open one of them, it sends nothing at all. The output of a command isn't searched. A command there gets the plain variables of its project, and no secret. ADE doesn't know what a file or a program on that server gives to the command.

**Be honest about commands.** Who chooses the code and starts a build can run anything as the user of that server. A link that lets commands run without asking is as good as a login there. The app says this where you choose it.

## Who enforces it

**The server that is opened up.** It looks at the link for each request, and the other server can't make it allow more.

- The rule is the shared item `access/<to>/<from>`, with the yes of [shared settings](shared-settings.md#access-waits-for-a-yes). So every server can take a link away, at once. More access waits until somebody says yes in an app that uses the server that is opened up.
- What counts there is the least of: the shared item, every other version of it that was made at the same time, and the yes.
- **When a link is removed, or allows less**, the server that is opened up ends every task of that link: a command that runs is stopped with everything that it started in its group, and a card that waits goes away. The same when one of the two leaves the group, or when its history is split.
- **When nobody asks about a task for 15 minutes**, it ends, too: then the other server is gone, or has forgotten it. A server that was ended in the middle sends a stop for what was open when it starts again.
- Questions are asked on the server that is opened up, in its own session. An agent can read the key of its own server, so a yes that comes from there would be worth nothing.

```ts
// access/<to>/<from>
type Access = {
  level: "none" | "read" | "ask" | "edit" | "auto" | "full"
  projects: { id: string; name: string }[] | null      // null: all of them
}
```

The `id` of a project is from the server that is opened up: the first 16 digits of the SHA-256 of `ade-project-1`, a new line and its folder. The name is only for people, and each server can write one down. So the server that is opened up always shows its own names, also in the question for more access. Another level, such as the older `allow`, gives nothing.

## A task

An agent on hetzner-1 calls `run_on_server`. Then:

1. hetzner-1 makes a **snapshot** of the code of the session: the last commit, and one more commit on top with what is not committed yet. The branch and the index of the project don't change.
2. It asks mac-mini which of its commits are there, and sends what is missing, straight to mac-mini and as Git data.
3. mac-mini checks the data before it keeps anything of it, also how large it gets when Git unpacks it, and puts the code into a **separate copy** of its own project. The next task of the same session uses the same copy, so a build can go on from the last one.
4. The command runs there, or a card asks first.
5. The chat on hetzner-1 shows the task with its state, its output and the version of the code. The agent gets the result, as with `run_with_secrets`.

On mac-mini, this is a session of its own: **hetzner-1: Fix the total on small iPhones**. It shows each task, and you can stop it there. It has no agent, so nobody can write to it. It can be settled, and its copy deleted, like any other.

- **The same project** is one whose first commit is the same. If mac-mini has none, the agent hears that. ADE doesn't clone a project.
- mac-mini does one task of a session at a time. It keeps what earlier commands made, such as builds. Files that Git knows are as in the snapshot before each task, so what a command changed in them is gone.
- **Without these files:** what Git ignores, and changed or new files that look like secrets (`.env`, keys, `.npmrc`, and the like) or have a value of ADE's variables in them or in their name. The task names them. What is committed goes along, also a secret.
- ADE looks for values of secrets in the first 8 MB of each file that is not committed. With more than 64 MB of such files, the task doesn't start, and the agent hears why.
- At most 50 MB for one task, and 2 GB in a day from one server. No file may have more than 100 MB when it is unpacked. The files may need 500 MB more than the project there. ADE looks at the disk while Git writes them, and stops when settings of Git in the code make them more than 500 MB larger than they are in the commit.
- Files of Git LFS arrive as pointers, and submodules stay empty. No hook and no filter runs when ADE uses Git in such a copy, in a copy of it, or deletes it, also none from the settings of the user. When you use Git there yourself, yours run.
- A command has 30 minutes. At most 30 tasks in an hour for each session. Each server has at most 10 tasks that are open, 100 in an hour, and 50 copies. So it can't take the place of the others. Git unpacks code for one of them at a time.
- **Stop** works on both sides: with the agent on hetzner-1, and in the session on mac-mini.
- When the connection is lost, mac-mini goes on, and the result comes when it is back. After 10 minutes without an answer, the chat says **Could not check**. That never looks like a failed test.

## The tools for agents

Only there when a link leads away from this server. An agent that is running sees them after its next start.

| Tool | What it gives |
| --- | --- |
| `linked_servers` | The name of each server, its system, what the link allows, and its projects |
| `look_on_server` | The sessions of a project, the messages of one, the names of files, or the text of a file |
| `run_on_server` | Runs a shell command on the code of this session |
| `write_on_server` | Writes a file into the copy there, such as settings that only that server needs. At most 4,000 characters |

An agent can also hand a task to an agent there. See [helpers.md](helpers.md#on-another-server).

`command_result` and **Stop** work for these, too. A look gives no file that Git ignores or that looks like a secret, no output of commands, no messages and no title of a session that has text of other people, no title that came from another server, and at most 30,000 characters: the start of a file, and the end of a chat. Both servers look at this limit.

## Between the servers

`POST /machine/link` on the [door for machines](shared-settings.md#the-door-for-machines), signed like the others: `{to, challenge, nonce, ask}`. The answer is signed, too: `{to, nonce, ok}` or `{to, nonce, no}` with words. There is no pass, so nothing can be stolen and used later.

| `ask` | Needs | Answer |
| --- | --- | --- |
| `{about: {}}` | read | `{level, system, projects: {id, name, roots}[]}`. `roots` are the first commits |
| `{look: {project, session?, path?, list?}}` | read | `{text}` |
| `{have: {project, commits}}` | ask | `{have: string[]}` |
| `{piece: {upload, at, data}}` | ask | A part of the Git data, at most 2 MB, in base64. One upload for each server at a time |
| `{start: {task, project, from, code, upload?, command?, write?, folder?, agent?}}` | ask | `{task}`. The server that asks makes the id, so asking twice starts one task. With `agent`, the command is a task for [a helper](helpers.md) |
| `{agents: {}}` | ask | The agents there and their models |
| `{work: {task, at}}` | ask | What a helper did, as Git data, one part after the other |
| `{wait: {task, seen}}` | | The state of the task, when it isn't `seen` any more, or after 5 seconds |
| `{stop: {task}}` | | Ends it |

Only the server that started a task can ask about it. It may still do so when the link is gone, and then hears that the task ended.

## For the app

| Request | Answer |
| --- | --- |
| `GET /links` | `{links: Link[], projects: {id, name}[]}`. The links that lead to this server, as they count now, and its projects |
| `POST /links/forget` | `{from, project, command, folder}`. This command asks again |

```ts
type Link = { from: string; level: Level; projects: Access["projects"]; lastUsed: number | null; commands: { project: string; command: string; folder: string }[] }
```

`GET /shared` says in `waiting` what waits for a yes here, with `now` as what counts.

A session has `link: {machine, name, session, title} | null`. The row of a command gets more fields, each only when it counts: `code`, `write` (the name of the file), `server` (`{machine, name, stage, session}`, in the chat of the agent that asked), `again` (a yes counts for the next time, too) and `problem` (why there is no result). The event `command_away` says how far it is.

## In the app

- **Servers, Map:** this app, the servers with their state, and an arrow for each link with its rule. Drag from **+** to another server to add one. The same as a list, with the keyboard, and with **Add link**.
- **The panel of a link:** the five rules, the projects with **Change**, when it was last used, the commands that run without asking, and **Remove link**. When the app can use the server that is opened up, a change counts at once. Otherwise it says that it waits for a yes there.
- **A yes that waits** is on the page of the server, and on the map. It says [what the agents could then do, and which computer made the change](removing.md#more-access-that-a-computer-asks-for).
- **The card of a task** in the chat of the agent: the code, which files stayed, the command, its result, and **Stop**. While it waits for a yes there, a button opens the session there. When the command is a check and its exit code says enough, the card says so: "Checked on mac-mini: 1 problem", "Tests failed". Otherwise it says only that the command ran.
- **The card that asks** is in the session on the server that is opened up. On a phone, it says to answer on a computer, as for commands with secrets.

## What this protects, and what it doesn't

- A hacked hetzner-1 can do on mac-mini what its link allows, and nothing more, as long as its app may not [use mac-mini](servers.md#who-may-use-a-server). When that is on, it can already do everything there.
- It can choose the title of its session, the command and the code. The card shows the name that mac-mini knows for this server. What is in the code, ADE doesn't look at.
- **Read only** is not private: it opens the code and the messages of the chosen projects.
- A file with a secret in it that has a normal name, and that is committed or not ignored, can be read and is sent.
- Programs that leave the group of a command, such as a service that it installs, go on after the link is gone.
