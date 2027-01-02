# Going back to an earlier message: contract

It adds to [chat.md](chat.md), [sessions.md](sessions.md) and [real-agent.md](real-agent.md).

## What the user sees

Beside one of your own messages is **Edit from here**, when the mouse is over it or the keyboard is on it. A dialog says what happens before it does:

- **The chat.** This message and all that came after it leave the chat. Your text is in the message box again, with its images, and you send it when it is right.
- **The files**, when the project has Git:
  - **Keep the files as they are.** This is chosen at first.
  - **Put the files back, too.** They become as they were right before this message. The dialog lists the files that change, and says that your own changes since then are lost there, too.
- **What can't be undone:** what the agent did outside of the folder, such as a push, a message or an installed program. Commits stay on their branch.
- **What the agent knows:** whether it forgets only what came after, or begins anew with the text of the chat.

**Who has it:** your own messages that began a turn, in a session that is done and in which no message waits. Not messages that an agent read in the middle of a turn, those with text of other people, those of ADE or of another agent, side chats, sessions that another server uses, and made-up sessions. Not on the phone.

## What the agent knows afterwards

ACP has no stable way to go back. There is a [draft](https://agentclientprotocol.com/protocol/v1/draft/session-fork): an agent can name points of its session, and make a new session that has everything up to such a point.

| The message | What happens |
| --- | --- |
| The first one | The agent gets a new session. Nothing is lost, because nothing was before |
| A later one, and the agent named the point before it | ADE makes a new session from that point (`session/fork`). The agent knows all that it knew then |
| A later one without such a point | The agent gets a new session, and with your next message the text of the chat so far. It no longer knows what it read or thought |

- ADE says in `initialize` that it takes points (`session.cursors`). It remembers the last one at the end of each turn, when the agent can fork.
- When the agent refuses a point, the third way counts, and the chat says so.
- The text of the chat is what a [side chat](beside-the-chat.md#side-chat) gets, too: the messages, the answers, the commands, and the names of tools with what they worked on. At most the last 60 KB. No output, no values and no images.
- After going back to a later message, the agent hears with the next one that you went back, and whether the files went back. Otherwise it could trust files that are different now.

The session stays the same one: its name, its model, its permission, its copy, its terminals and its helpers stay. After going back to the first message, the agent doesn't hear again which commands prepared its copy. A session with text of other people still counts as one, even when that text has left the chat. Its side chat ends, because that knows what is gone. When the server ends before that, it happens at the next start. What was used stays counted.

## The points for the files

Right before a message of yours that begins a turn goes to the agent, ADE notes what is in the files.

- It is a commit that no branch has, as for [helpers](helpers.md): what isn't committed yet, on top of the commit that is checked out. Your branch, your list of staged files and your stash don't change.
- It is in the repository of the project, where nothing points to it. Git itself deletes such commits after some time, two weeks with its usual settings. Then the files can't go back any more, and the dialog says so.
- **Not in it:** files that Git ignores, files that Git was told not to look at (`git update-index --skip-worktree`), files that look like secrets, and files with a value of a secret that ADE knows. ADE writes down which ones these were, as sums of their paths, in an object of Git beside the commit.
- The message waits for it, for at most 1 second. When it takes longer or doesn't work, the message goes without one, and for this message the files can't go back. Without Git or without a first commit there is none.

**Putting them back**

- Only the files change that are different. New ones since then go away. Empty folders of them, too, but not the folder of the session.
- **What nobody noted stays as it is**, whatever Git says about it now: the files of the list above, those in another repository inside of this one, and those that Git doesn't look at any more. The dialog names up to 20 files that would change otherwise, or that look like secrets, and counts the rest. A secret file that is gone stays gone.
- A file whose place is taken by something that stays can't come back. The dialog names it, too.
- Git knows only whether a file can be run. Who else can read a file stays as it is now. One that was deleted comes back like a new file. When the rules of the project say how lines end, they end like that.
- When the folder belongs to another repository than before the message, the files can't go back.
- ADE looks at the files again right before. When they are not as the dialog showed them, nothing changes, and the dialog shows the new list.
- A file that changes in the same moment stops it: then no file changes.
- What is staged stays staged, and the branch stays where it is. So a commit of the agent stays, and the files are as before it.
- Not while another session works in the same folder or copy. One that begins in the meantime waits until the files are back.
- When the server ends in the middle, some files are back and others not. The chat says so at the next start, and in which commit everything is.
- The chat says which commit has the files as they were until then, for somebody who regrets it. Git deletes it after some time, too.

## Requests

`GET /sessions/:id/back?row=12` answers what would happen. `409` with words for the user when this message can't be edited.

```ts
{ agent: "new" | "same" | "text"                   // the three ways of the table above
  last: string                                      // the id of the last row of the chat
  files: null | { now: string                       // what the list is about: the commit, `-` and the tree
                  changed: { path: string; how: "changed" | "back" | "gone" }[]; more: number
                  stay: string[]; stayMore: number }
  why?: string }                                    // why the files can't go back
```

- `changed` has at most 200 files. `back` is a file that exists again afterwards, and `gone` one that doesn't.
- `files` with an empty list: nothing changed since then.

`POST /sessions/:id/back` `{row, rowId, last, now: string | null}` goes back. `rowId` is the id of the message, and `last` is from the answer above. With `now`, the files go back, too. Answers `{}`. `409` with words when something is different by now, also when another message is in this row or something new is in the chat. Then nothing has changed. There is one exception: when the files are back and the database takes nothing, the words say so, and name the commit.

Everything about the chat is one step in the database:

```ts
| { kind: "back"; rowId: string; row: number }      // an event: this row and all after it are gone
```

- `rowId` is the id of the message. The number of the next row is `row`. The turns from there on are gone, too.
- A page of rows has `back: number`, the number of the last such event, so that an app which missed it doesn't keep rows from before it. It is 0 when there was none, and an older server doesn't send it.
- The images of the messages that are gone stay for one more day, so that you can send them again.
- The old events stay in the database of ADE. They are in no search, and no agent gets them.
- The phone page understands the event, and its door refuses both requests.

## Test ids

`edit-from-here`, `back`, `back-files` with `data-value` `keep` or `put`, `back-list`, `back-go`.
