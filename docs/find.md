# Find text in a session: contract

It adds to [chat.md](chat.md) and [sessions.md](sessions.md).

## Status

Built on 1 January 2027. Tested with the pretend agent on Linux: 4 server tests, 6 unit tests, and the find suite with 15 checks.

Speed of the server, in a session of 50,000 events with 20,997 rows and 80 MB, on a virtual Linux computer with 6 cores of an Intel i5-13500, 15 runs for each text: a search through everything takes 160 ms in the middle and 174 ms at worst. A text that is often there takes 9 to 17 ms, because the search stops after 1,000 rows.

**Not tested yet:** a Mac, and a session with real work in it.

## Search

`GET /sessions/:id/search?q=orders` answers:

```ts
{ finds: { row: number; count: number; output?: true }[]; more: boolean }
```

- `row` is the index of a row, and the rows come in their order. `count` is how often the text is in what the row shows. `output: true` means that it is also in the output of the row, or only there. An output counts as one place, however often the text is in it.
- **What counts as the same:** capital letters, accents and the kind of space make no difference. `*` and `` ` `` are left out on both sides, because the chat shows Markdown without them. They count when they are in the question. Colour codes in an output are left out.
- **What is searched:** messages, answers of the agent, what a tool works on, outputs in full, approvals, questions with their answers, plans, commands with secrets, names of variables, and notices. Not the words of ADE itself, not the names of images, and not [what the agent thinks](chat.md#what-the-agent-thinks).
- The server reads from the end of the session to its start. It stops after 1,000 rows or after 3 seconds, and then `more` is true. When the app stops waiting, the server stops too.
- An empty question finds nothing. One over 200 characters is `400`.
- Not for the phone yet: its door refuses the request.

## In the app

- **Cmd+F** on a Mac and **Ctrl+F** elsewhere open a small bar at the top right of the chat. So does **Find in session** in the menu of the session. Inside a terminal, Ctrl+F belongs to the shell. Pressed again, the key selects the words in the bar.
- **Enter** goes to the next place and **Shift+Enter** to the one before, and so do the two buttons. After the last place comes the first one. **Escape** closes the bar, and the focus goes back to where it was.
- It starts with the last place at or above the rows on screen, because the newest rows are at the end.
- The bar says "3 of 41", "1,000+" when there are more, or "Nothing found".
- All places on screen are marked, and the current one in another colour. The marks change nothing in the page (`CSS.highlights`), so no row is drawn again.
- **A place in a folded turn opens the turn.** The line of the turn stays where it is when it is on screen. The list moves only when the place isn't on screen. A place in an output opens the output.
- Some places can't be marked, such as the address behind a link, or the end of a very long output. Then the row has a line at its left, and the bar says that the place isn't shown.
- While the bar is open, there is more empty space before the first row, so that the bar never covers a place. What is on screen moves only when the whole chat fits on it.
- New rows don't change the count by themselves. The next step searches again when the session went on.
- Another session closes the bar.

## One field for everything

From the mockup [45](design/mockups/ade-45-one-field.png). **Cmd+K** on a Mac and **Ctrl+K** elsewhere open one field, from anywhere except an open dialog, and also while the user types. In a terminal, Ctrl+K belongs to the shell. The same key closes it, and so do Escape and a click beside it. Then the focus goes back to where it was.

| Group | What is in it | Enter |
| --- | --- | --- |
| Sessions | Title, project, branch and server, of all servers, also settled ones | Opens it |
| Commands | What the menus and keys do with the open session: its tools, **Stop**, **Settle**, **Snooze**, **Push**, the buttons of its project. And **New session**, and the next one that needs you | Does it |
| Projects | Those that have a session, on servers that are connected | Opens the form for a new session there |
| Servers, pages, settings | Each server, each page of the app, each setting by its name and its description | Opens it, and shows the setting. The keys of **Shortcuts** are beside the commands instead |
| Said in sessions | Messages of the user and answers of the agent, in the last place | Opens the session with the bar of **Find in session**, at that place |

- **Nothing typed:** the last 6 sessions that are not settled, without the open one, and then the commands.
- Every word must be in the name or what stands beside it. Capital letters and accents make no difference. The group with the best line comes first: a name that starts with the text, then one where every word begins a word, then any place in the name, then what stands beside it. Each group shows at most 6 lines.
- **What was said comes later,** because the servers look for it. So it is always last, and nothing above it moves. It starts with 3 letters and 150 ms after the last one.
- A command that can't work now isn't there. None deletes anything. Those that ask something first still do.
- Each line shows its own key when there is one. Arrow keys choose, and the mouse does too. Nothing is chosen by a mouse that lies still.
- A server that is away, or that is too old, can't look at what was said. Then a line says so.

`GET /search?q=slow+lookups` looks at all sessions of a server, the newest first:

```ts
{ finds: { session: string; row: number; text: string }[]; more: boolean }
```

- One for each session: its last message or answer that has the text. `text` is that place on one line, with some words around it, at most 200 characters.
- The same rules as [above](#search) say what counts as the same. It looks only at messages of the user and answers of the agent, because outputs would hide them. Not in side chats.
- It stops after 20 sessions or 2 seconds, and then `more` is true. When the app stops waiting, the server stops too.
- Not for the phone yet: its door refuses the request.

## The filter of the session list

A button beside the search of the list. It offers the projects and agents of the sessions, and the states Needs you, Done, Working and Settled. One of each kind can be chosen, and together they narrow the list. A line above the list says what is chosen, with a button that clears it. The filter lasts until the app closes, and "needs you" still counts all sessions.

## Test ids

`everything`, `everything-field`, `everything-item` with `data-group` and `data-name`, `everything-note`, `find-bar`, `find-text`, `find-count`, `find-next`, `find-previous`, `find-close`, `find-open` (in the menu), `filter`, `filter-choice` with `data-kind` and `data-value`, `filter-clear`.
