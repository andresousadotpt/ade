# One task for several models: contract

One task goes to up to four models at the same time. Each works in its own copy of the project. You compare what they did, and keep one. From the mockup [46](design/mockups/ade-46-several-models.png). It builds on [sessions.md](sessions.md).

## What the user sees

**A new session.** Beside the chosen model is **+**. It adds one more model, of the same agent or of another one, each with its own choices. Every model is an entry that can go away again. The button then says **Start 3 agents**, and a line below says that each works in its own copy, and that all of their work counts for the [usage limits](settings.md#usage-limits). When a limit is reached already, the line says that, too. You can start anyway, as always.

- Only for a project with Git that has a commit, and only with new copies. Without that there is no **+**.
- 2 to 4 models on one server, because a server runs 4 agents at a time. The same model with the same choices comes only once. A choice that the agent makes anyway is no other choice.
- The task, the images, the permission, the apps and the names of variables are the same for all. “All apps” is for each agent what that one may use. Edits without asking are there only when every chosen agent can ask, and an app only when every chosen agent may use it.
- A [setup](setups.md) has one model, the first one.

**The list.** The task is one entry, with a line for each model: its name, the size of its changes, and a sign for its state. The entry stands where the most urgent of them belongs: first when one needs you, then when one works. A click on the entry opens the page, and a click on a line opens that chat. What is settled is not in it any more. When only one is left, it is an entry like any other. While you search or limit the list, each stands alone.

**The page.** The task, and a column for each model:

- its state, how long it worked, and what it cost, if the agent says that
- how many files changed and how much, with the names of the first ones
- its checks, as in the card at the end of a turn
- its last answer
- **Open** for the chat, and **Keep this one**

The page is not drawn again for each word. It asks the server again when the state or the changes of a model are different.

**Keep this one** settles the others. When one of them still works or waits for you, a dialog says which ones will be stopped. Settling deletes nothing: their chats and copies stay until [you clean up](settings.md). The one that you keep goes on as a session like any other.

The chat of each has **Compare 3 models** in its header.

**On the phone** they are single sessions. It can't start a task for several models yet.

## The server

`Session` gets `several?: { id: string; title: string; base: string; at: number } | null`: which sessions belong together, the title of the task, the short id of the commit that all of them began with, and the place of this one, from 0. It never changes, also when an agent gives its session another title.

| Request | Answer |
| --- | --- |
| `POST /sessions/several` | The body of [`POST /sessions/setup`](setups.md), with `runs: {agent: string; options: Record<string, string>}[]` in the place of `agent`, `options` and `worktree`. `{sessions}`, in that order |
| `GET /sessions/:id/result` | What the page shows of one, below. For each live session |
| `POST /sessions/:id/keep` `{}` | Stops and settles the others, one request at a time. `{left: {id: string; why: string}[]}`: those that were stopped and could not be settled, such as one in which a message waits. `409` for a session without others, and for one that is settled itself, such as when another window kept another one |

```ts
{ task: string | null                    // the first message, at most 32 KB
  text: string | null; cut: boolean     // the last answer, at most 32 KB
  problem: string | null                 // why the last turn went wrong
  turn: Turn | null                      // the last one, with its checks
  ms: number                             // the time of all turns that are over
  cost: { amount: number; currency: string } | null
  files: { path: string; status: "added" | "changed" | "deleted" | "renamed"; added: number; removed: number }[] | null   // at most 50, null without Git
  more: number }
```

- **All or none.** The server checks every model, and makes every copy, before the first agent starts. When one thing is wrong, nothing stays behind.
- All copies begin with the same commit, also when somebody commits in the middle of it.
- When fewer agents have room than were asked for, nothing starts, and the answer says how many have. From then on the places are theirs: nobody else gets one while the copies are made, or while the commands for a new copy run.
- A path of its own, so that an older server says no and doesn't start only one.
- The phone door refuses all three.

## Test ids

`add-model`, `remove-model` with `data-value`, `several-note`, `several` in the list with `data-value`, `several-one` with `data-value`, `compare`, `compare-one` with `data-value`, `compare-open`, `compare-keep`, `compare-answer`, `compare-files`, `keep-dialog`, `keep-go`, `compare-models` in the header.
