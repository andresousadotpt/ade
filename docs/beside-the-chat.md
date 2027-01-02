# Tools beside the chat: contract

The right rail has six tools for the session that is open. Mockup 12, and 05, 11 and 31 for the dots. **Changes** and **Files** are in [sessions.md](sessions.md) and [chat.md](chat.md). Here are the others. **Computer** comes with the desktops of agents.

| Tool | Key | Content |
| --- | --- | --- |
| Changes | `Option+D` | What the agent changed |
| Terminal | `Option+T` | Shells in the folder of the session, on its server |
| Files | `Option+F` | The files of the session |
| Browser | `Option+B` | A page that runs on the server of the session |
| Agents | `Option+A` | Everyone who works on this session |
| Side chat | `Option+S` | A question about the session, without disturbing the agent |

Only the desktop app has them.

## The rail

- **A dot** stands on a tool that is closed while something goes on in it. On **Terminal** it is blue while a program runs in a shell. On **Agents** it is orange when another agent of the list needs you, and blue while one works. On **Side chat** it is blue while the agent there answers. The name for screen readers says it, too.
- **Holding Option** for 0.4 seconds shows the names of all tools. Any other key, or another window, takes them away.
- Each session remembers its tool. A terminal, a page and a side chat don't open by themselves after a restart.

## Terminal

- The name of a tab is the program that runs in front, such as `pnpm dev`, and **Shell** when there is none. The server reads it from the system, not from the terminal. A program can call itself what it likes, so the name is plain text with hidden characters shown, and at most 60 characters.
- The server looks after something was typed or printed, at most once in half a second, and never in a quiet terminal. It sends `{type: "term_runs", termId, command: string | null}` when it changes.
- A grey line over the shells says where they are: the server, and the folder of the session.

## Agents

- The list has the session at the top, which has nobody above it, and all helpers below it, also those of helpers. Done ones are there, too, until the session at the top is deleted. First what needs you, then what works, then the newest.
- Each line has the title, the agent or its model, the server and the state. A click opens that chat. The one that is open is marked.
- **+** lists the agents and models that the agent of this session can hand work to, as after an `@`. A choice puts `Ask @Codex to ` into the field for messages. So the agent of the session gives out the work, and what a helper may do stays as in [helpers.md](helpers.md). ADE starts nothing by itself. Without such agents, there is no **+**.

## Side chat

A second conversation with the same agent and the same model, in the same folder. It is a session of its own on the server, with two more fields: `asker` is the session that it is about, and `side` is `true`.

| Request | Answer |
| --- | --- |
| `POST /sessions/:id/side` `{text}` | `{session}`. Makes the side chat with its first question, or asks the question in the one that is there |
| `POST /sessions/:id/side/end` `{}` | Stops the side chat and deletes it. Also fine without one |

More questions go the same way. `409` with words for the user when the agent can't have one, or still answers.

- **It knows the chat.** With each question, the agent gets what was said in the main chat since the last one, at most the last 60 KB: the messages, the answers, the commands, and the names of tools with what they worked on. Not their output, no values and no images. ADE says that this is for information, and no task.
- **It can only read.** Everything that the agent asks for, ADE refuses, without a card. So this needs an agent with a mode that asks. Without one, the tool says so and has no field. When the agent leaves that mode, ADE ends it. What the agent does without asking, such as reading files, goes on. Its own settings decide that, and ADE can't see it.
- It gets no tools of ADE, no connected apps, no values and no helpers.
- When the main chat has text of other people, this one counts as having it, too.
- It counts as an agent that runs, for the limits and in Usage. It takes one of the four places for agents that work at the same time.
- It is in no list of sessions, gives no notification and is in no count of helpers. It is settled and deleted together with its session. Settling the session, and **Stop** there, don't wait for it: they stop it.
- **Add to main chat** puts the last question and its answer into the field for messages, as a quote, with hidden characters made visible. You send it.
- **Reply to this** on a selected part of its answer puts that part into its own field, [as in the main chat](chat.md#the-message-box).
- There is one for each session. **Start over** deletes it, and the next question begins an empty one.
- No message waits in a side chat. One that comes while it answers, which the app doesn't send, is dropped with **Stop** or **Start over**.
- When the agent refuses a question, the next one tells it again what was said before.

## Browser

A page that runs on the server of the session, such as `http://localhost:3000`.

- The address takes `localhost`, names that end with `.localhost`, `127.*` and `[::1]`, with `http` or `https`. `3000` and `localhost:3000/orders` are enough. `0.0.0.0` becomes `localhost`.
- Anything else doesn't open here: the tool shows the address and, for `https`, **Open in your browser**. This is the same for what you type, for a link in the page, for a new window and for a redirect. A page can ask for this at any moment, so a click counts only when the message stood there for half a second.
- Without a page, the tool lists the ports that programs of this session listen on, and then others of the same user on that server. ADE itself is not there.
- A click on such a link in the chat opens it here. Other links in the chat can't be clicked.
- Each session remembers its page until the app ends. The page itself is thrown away when the tool closes, and loads again when it opens.
- **↗** opens the page in your own browser. It is only there for sessions on this computer, because your browser can't reach the others.
- A certificate that nobody signed is fine for these names, because they lead to the server itself.

### How a page on another server gets here

The page is in a part of Chromium of its own, with its own storage. For another server, all its requests go to a small proxy in the app, on `127.0.0.1` with a random password. The proxy sends what is for a computer's own names (`localhost`, `*.localhost`, `127.*`, `[::1]`, `0.0.0.0`) to the server of the session, and the rest to the web, from this computer. So `localhost` in the page is that server, and never this computer.

A page of another server can't reach programs on this one. The proxy looks up each name of the web itself, and refuses what leads to this computer, also by its address in the network. Containers and virtual machines on this computer have addresses of their own. Those count as other computers.

On the server it is `GET /port/:port` with `Upgrade: ade-port`. After `101`, every byte goes to that port on `127.0.0.1`, or on `[::1]` when nobody answers there.

| Status | When |
| --- | --- |
| `401` | Without the token of the app, or a pass |
| `403` | The port is a door of ADE itself |
| `404` | For phones and for `/far`, which don't have it. An older server doesn't either |
| `409` | This computer runs no agents |
| `426` | Without `Upgrade: ade-port` |
| `502` | Nothing answers there within 5 seconds |

There are at most 64 at a time. One more ends the one that was quiet for the longest time. All of an app end when the user takes back that it may use the server.

This gives an app no new right: with a terminal, it can reach the same ports.

### Rules for the page

What is in the page comes from others.

- It has its own process, a sandbox, no Node, no preload script, and no way to talk to ADE. The app makes it only for an address of the server and with a part of storage that the app itself gave out, whatever the page of ADE asks for.
- Its storage is in memory and belongs to one session. It ends with the app. Your sign-ins in other browsers are not there.
- No camera, microphone, screen, place, notifications, USB, full screen or other rights. It can't read the clipboard. No downloads, no new windows, no video in a window of its own, no questions for a folder or a file to save, no printing and no dialogs that block. It can't go to `file:`, `app:` or other addresses, also not through a redirect. It can't keep you from leaving.
- Programs on the web that ask who you are with a certificate get none.
- It ends when it writes 10,000 messages or titles in a second, because they would fill the memory of ADE.
- Its address is plain text. The field always shows where the page is, and the page can't change it to something else.
- It can't take the cursor from ADE. Once you click into it, keys belong to it, also those of ADE.

## What this doesn't protect against

- A page can send what it has to the web, and ask other computers in your network, as in any browser.
- A page can look like ADE inside of its own frame.
- A page can put text into the clipboard, as **Copy** buttons do, also without a click. Look at what you paste into a terminal. Electron has no way to switch this off.
- A page with a service worker can still open the window of the system for printing.
- A page on this computer can send requests to other programs on this computer, as in any browser. ADE's own server answers only with its token.
- The side chat reads the same files as the agent. What it read goes to the same company.
- ADE can't stop an agent that doesn't ask. Its own settings say what those are. **Also a yes that you gave for always can be one of them.** Claude Code saves it for the whole project, so the side chat and every other session of Claude there run this command without asking. Tried on 2 January 2027.

## Checks

1. The server: a tunnel needs a token, is refused for ADE's own ports and on the other doors, and carries bytes in both directions, also when one side ends first.
2. The side chat: everything is refused, it has no tools, it hears only what is new, and it stops, settles and goes with its session.
3. The app: a page is shown, everything that leads to the web stays out, `localhost` of another server is that server, a page there can't reach this computer, and nothing of `window.ade` or Node is in the page. It gets no rights, no window and not the cursor. The dots, the names, the list and **+**.
4. A second agent looks for ways out of the page and around the side chat.
