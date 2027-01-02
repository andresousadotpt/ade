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

## The filter of the session list

A button beside the search of the list. It offers the projects and agents of the sessions, and the states Needs you, Done, Working and Settled. One of each kind can be chosen, and together they narrow the list. A line above the list says what is chosen, with a button that clears it. The filter lasts until the app closes, and "needs you" still counts all sessions.

## Test ids

`find-bar`, `find-text`, `find-count`, `find-next`, `find-previous`, `find-close`, `find-open` (in the menu), `filter`, `filter-choice` with `data-kind` and `data-value`, `filter-clear`.
