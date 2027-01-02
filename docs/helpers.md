# Agents that work together: contract

An agent hands a part of its work to another agent: on this server with another model, or on a linked one. It builds on [links.md](links.md), [sessions.md](sessions.md) and [variables.md](variables.md). Reports [14](research/14-cross-machine-use-cases.md) and [08](research/08-chat-experience.md), mockup 11.

## Status

Built: helpers on this server and on a linked one, the cards, the strip above the field for messages, **Stop all** and **Bring in**, also on the phone. Two servers on one computer try each rule with the pretend agent.

Tried once with real Claude. **Not tried:** other real agents, two real computers, and a real phone.

## Words

- **Helper:** a session that an agent started. It has an agent of its own, its own chat, and its own copy of the project.
- **Asker:** the session whose agent asked for it.

## The tools for agents

| Tool | What it does |
| --- | --- |
| `list_agents` | The agents and their models: of this server, or of a linked one |
| `start_helper` | Starts a helper with a title and a task. With `helper`, the same one goes on with another task |

`start_helper` answers at once with an id, so that the asker can go on with its own work and start another one. `command_result` with this id waits for the end. When nobody waits, ADE sends the asker a message that the helper has ended. That is the same as for commands that run for long.

Arguments: `title`, `task`, `agent?`, `model?`, `server?`, `project?`, `helper?`. Without an agent and a model, the helper gets those of the asker. On another server, an agent has to be named. The list names the agents of ADE there, also those that nobody signed in to. Then the start ends with that problem.

You can choose a model, an agent or a server with `@` in the message. Then the agent gets the values for these arguments. See [chat.md](chat.md#-and--in-the-composer). `server` takes the name of a server or its id.

## What a helper has

- **A copy of its own**, made from the code of the asker as it is now, also with what is not committed. So two agents never write to the same files. Without Git there is no helper.
- **Files that look like secrets stay out**, as [over a link](links.md#a-task). The asker hears their names.
- The variables of the project, and the connected apps, as any new session of this project.
- **No yes of the asker.** What you allowed there for the session, and values that you gave only for it, don't count for the helper.

## No agent gets more rights than the one that asked

| Rule | Why |
| --- | --- |
| A helper begins in the mode that asks, like each session | Nothing is allowed before you say so |
| If the agent of the asker has such a mode, the one of the helper must have one, too | An agent that decides by itself when to ask would be a way around your answers |
| If the asker has text of other people, the helper counts as having it, too: each yes counts once | The task may repeat this text |
| If only the helper has such text, its answer, its commits and the names of its files don't go to the asker. You can read them in its chat, and still press **Bring in** when the asker is done. From then on, each yes counts once there, too | The asker may have things that you allowed. Its agent starts again, so that nothing in the background goes on with what you allowed before |
| On another server, the link decides, and that server enforces it | See below |

## On another server

- The link must allow more than **Read only**. Each start needs a yes there, except with **Full access**, because an agent can read whatever you can read on that server, and its answer goes to the other one. The card says this.
- After the yes, the helper asks for each command and each edit, in its session there. With **Full access**, that server says yes by itself to what the agent asks.
- It gets **no tools of ADE and no connected apps**: no secrets, no accounts, no links that lead on, and no helpers of its own. Otherwise hetzner-1 could reach through mac-mini what its own link doesn't allow.
- It counts as a session with text of other people.
- When the link is gone, or allows less, the helper is stopped.

## Limits

| What | Limit |
| --- | --- |
| Helpers that work at once, for one asker with all below it | 3 |
| How deep: a helper can start helpers, and those can't | 2 |
| How long one task of a helper may take, without the time that it waits for you | 60 minutes |
| The same, with that time | 24 hours |
| New tasks for helpers in an hour, for each session | 30, together with commands |

A server runs 4 agents at a time. When there is no room, the start ends with that answer. So an asker with 3 helpers on its own server takes all places. When it has reached a [usage limit](settings.md#usage-limits), no helper starts there, and the agent hears why. When a server starts again, its counts for the hour begin again.

## Stop

**Stop** in the asker stops all of its helpers, and theirs, also those on other servers. So does settling it, which also ends its agent. A helper can be stopped alone, in its own chat. When the asker only ends its turn, its helpers go on, and the asker still counts as running.

When the server of the asker stops in the middle, its helpers end with it. Those on other servers hear it when it starts again. If nobody asks about a helper for 15 minutes, its server ends it.

A server that can't be reached doesn't hear of a stop. The card says so, and ADE tries for 10 more minutes.

## Bringing the work together

When a helper has ended, ADE makes a commit of what is in its copy, on top of the commit that it began with. Both are in the repository of the asker, on no branch. Git deletes such commits after about two weeks, when it cleans up. From another server they come as Git data, as in the other direction.

- **The agent** hears the two commits and the names of the files. It looks at them with Git, and takes what it wants with its own tools, so its usual rules count.
- **You** press **Bring in** on the card. The card names the files first. ADE changes them in the folder of the asker, and no branch, no index and no commit. When something doesn't fit any more, nothing changes, and the card says so.

Git makes the new files in a folder `ade-…` inside `.git`. Then ADE changes your files one by one, and keeps the old ones in that folder until all are there. When one can't change, or when you save one of them in that moment, ADE takes all steps back, and what you saved stays. One gap is left: a program that opened an old file before, and writes into it only after ADE is done, writes into a file that is gone. Git alone has the same gap. If the server itself is ended in that moment, the old files are still in this folder, and `names.txt` says which is which. When `.git` is on another disk, the folder is `.ade-…` in the project. A changed file keeps who can read and write it, but not extra rights that its folder gives (an ACL or a group). A link that leads out of the project doesn't come in. For a file above 1 MB, Git counts no lines, and it comes in only when yours is still the same.

Files that look like secrets or have the value of one stay out of this commit, and the card names them. ADE commits what is in the files. What only the list of files of Git has is not in it. When one of the changed files is written while ADE searches and commits, ADE begins again, up to 3 times. After that, it gives up and says so.

Work from another server is looked at before anything of it stays: it has to be one commit on top of the one that the helper began with.

## For the app

The chat of the asker gets a row for each task of a helper. It is a command row with one more field, `helper`. `command` is the task, and its output is the last answer of the helper.

```ts
type Helper = {
  title: string
  agent: string          // the id, on its server
  name: string           // of the agent
  model: string | null
  session: string | null // on this server. On another one it is in `server`
  begins: string | null  // the commit that it began with
  waits: boolean         // it needs the user
  withheld: boolean      // it has text of other people, so the asker got nothing of it
  work: { commit: string; files: number; added: number; removed: number; names: string[]; leftOut: string[]; more: number; brought: boolean } | null
}
```

- The event `helper` has the whole of it again when something became known: the session, the commits, whether it waits for you, or that you brought the work in.
- A session has `asker: string | null`, for a helper on this server. For one from another server, `link` has `helper: true`.
- `POST /sessions/{id}/bring-in` with `{rowId}` brings the work in. The answer says how many files changed, or why none did.

## In the app

- **The card in the chat:** the title, the agent, its model and its server, how it goes, and a click opens the chat of the helper. At the end it has the size of the change, **Bring in**, and the answer.
- **When the helper asks for an approval,** the card has the same question with the same buttons as the chat of the helper, also for one on another server. The answer goes to the session of the helper and counts only there. The card shows it only when the session of the helper says itself whose helper it is. The buttons wait until the card stood still, so while the asker writes below it they can stay off. Other questions, such as a command with a secret or the first yes for another server, are answered in its chat.
- **The list of sessions** shows a helper under its asker only when you look for it. The asker shows how many work for it, and says **Approve** when one of them needs you.
- **Above the field for messages:** the helpers that work or wait, each with **Open**, and **Stop all**.
- **The chat of a helper** says whose it is, and has a way back. You can write to it. What it does then counts for the same card only while its task runs.
- The phone shows the same, and can bring the work in.

Mockup 11 shows the chat of a helper beside the one of its asker. ADE opens it in the place of it, with a way back.

## What this doesn't protect against

- A helper on this server can read what its asker can read: both are programs of the same user.
- A helper on this server uses the same repository as its asker. When ADE holds its work back, the agent doesn't hear of it, but it could look for the commit, or read the copy. So "held back" keeps text of other people from coming in by itself. It is no wall.
- A program that wants to hide a secret from ADE can change it before it writes it into a file.
- The task is written by an agent. Look at it in the chat of the helper.
