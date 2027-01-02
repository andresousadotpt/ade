# Phone: contract

Step 3 of the [speed test](speed-test.md). It answers two questions: **can a phone follow and unblock agents over Tailscale, and is it fast enough?**

This page is the agreement between the server and the app. The safety rules of the [speed test](speed-test.md) and of [real agents](real-agent.md) still apply. If a part needs something different, change this page first.

The phone version is a **web app that you add to the Home Screen**. It works on Android and iPhone and needs no Apple account. **Android is tested first**, because that is the phone we have. It uses the same code as the desktop app, with a phone layout. Reports [16](research/16-phone-app.md) and [20](research/20-onboarding.md) explain the choices. The pictures are mockups 27, 28, 38 and 43.

Different from the mockups: there is no dictation, no Face ID, no lock screen with progress, and no tabs for issues and servers. Creating a merge request and watching a desktop need the computer. The list has a third button, **This phone**, because there is no tab with settings.

## Results

**Yes, on the phone we have.** Measured on 1 January 2027 on a recent, fast Android foldable with its outer screen at 60 Hz, in Microsoft Edge, with the session of 50,000 events. The phone was connected **by cable**, not over Tailscale. The scrolling fix described below came after this.

| Measure | Result | Pass mark |
| --- | --- | --- |
| Open to saved sessions shown, worst of 6 | 146 ms | 1.5 s |
| Frames on time while scrolling | 98.4% | 95% |
| New text arrives to text shown, 95th percentile | 30.8 ms | 50 ms |
| Back from 40 seconds of sleep to up to date | 88 ms | 2 s |
| Lost or repeated events after 20 drops | 0 | 0 |
| Removed on the computer to code screen | 64 ms | 1 s |

**The chat could move under a finger.** A chat at its end follows new rows, and it also did that while a finger rested on it. A new approval card then moved everything by its full height. Now the chat waits until the finger is gone and the list stands still.

**Not tested yet on a real phone:** Tailscale, the unfolded screen, an approval, the Home Screen app, slower phones, and everything in "Added later" below. Those parts ran only in a window of the size of a phone, with a pretend push service. Whether Apple, Google, Mozilla and Microsoft take the notifications of a server is not known yet. iPhone was only checked in the simulator.

## Included

Connect a phone with a code, see the sessions, read a session, answer approvals, send a message, and stop an agent. On the computer: add a phone, see the phones, and remove one.

**Added later:** new sessions, the changes of a session, the other servers of the group, opening without a connection, and notifications. Each has its own part below.

**Left out for now:** terminals, signing in to agents, values of secrets, comments on changed lines, and the tabs Issues and Servers.

## How it connects

```text
phone ── HTTPS over Tailscale ──> Tailscale Serve ──> 127.0.0.1:<phone port> ──> ade-daemon
```

- The server still listens on `127.0.0.1` only. [Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve) supplies HTTPS. ADE never uses Tailscale Funnel, which would make it public.
- **The phone has its own door.** It is a second port with its own rules, its own way to sign in, and fewer rights. The desktop's port and token stay as they are.
- The user turns Serve on. ADE only shows the command. The certificate puts the computer's full Tailscale name in a [public list](https://tailscale.com/docs/how-to/set-up-https-certificates), so say that before showing the command.

```text
ade-daemon … --phone-port 7422 --phone-origin https://<computer>.<tailnet>.ts.net --phone-files <folder>
```

- The three options go together. Without them, there is no second port.
- `--phone-origin` is the one address that phones use. It must be `https`, or `http://localhost:<port>` for tests.
- `--phone-files` is the folder of the built phone app.
- The ready line gets `phonePort`. `--phone-port 0` picks a free port.
- The desktop shell passes on `ADE_PHONE_PORT` and `ADE_PHONE_ORIGIN`, and knows the folder itself.

## Safety rules

- **Every phone has its own key**, 32 random bytes. The server saves only its SHA-256 hash, with a name and two dates. The phone gets it as a cookie that page code can't read: `__Host-ade`, with `Secure`, `HttpOnly`, `SameSite=Strict` and `Path=/`. For `http://localhost` it is called `ade` and has no `Secure`, because Safari refuses that there.
- **Connecting needs a code** of 6 letters and numbers without look-alikes. It comes from the computer's app, works once, and lasts 5 minutes. Only one code is valid at a time. After 5 wrong tries the code is gone. Compare in constant time. Codes live in memory only.
- Being on the same Tailscale network is not enough. Tailscale's identity headers are not trusted, because other programs on the computer can make them up.
- The phone port answers only requests whose `Host` is the one of `--phone-origin`. Every `POST` and every WebSocket needs exactly that `Origin`. Any other `Origin` is refused, also for `GET`. If `Sec-Fetch-Site` is present on an API request, it must be `same-origin`.
- Without a valid cookie, only the app's own files, `GET /health` and `POST /pair` answer.
- **The server decides what a phone may do.** The phone port has only the requests and messages listed below. Hiding a button is not enough. A phone can't open a terminal, sign in to an agent, read or change a variable, change who is in the group, add phones or remove other phones. It can start a session, but only in a project that already has one. It can settle a session, but not delete it.
- Removing a phone closes its connections at once, and ends the requests that it is still sending. A phone that has not connected for 90 days is removed, and gets no more notifications.
- The port has at most 50 connections at a time, WebSockets included. When it is full, a phone that has more than 4 loses its oldest one, and then connects again.
- Files: only those that are in the folder when the server starts, by exact name. No links that lead out of the folder, and no folder lists.
- Headers on the phone port: a strict `Content-Security-Policy` (own files only, connections only to its own origin, `frame-ancestors 'none'`), `Referrer-Policy: no-referrer`, `X-Content-Type-Options: nosniff`, and `Cache-Control: no-store` on everything that isn't an app file.
- Keys, codes, cookies and phone names never go to a log.
- At most 20 phones, 4 WebSockets for each phone, and 50 open connections on the phone port. A fifth WebSocket closes the phone's oldest one with code `1013`, so that dead connections can't keep a phone out. When all 50 places are taken, the oldest connection without a valid cookie ends.
- A new connection has 10 seconds to send its first request, and a request has 60 seconds. The server pings a phone every 10 seconds and drops it after 25 seconds of silence.

## Requests

On the **desktop's** port, with its token:

| Request | Answer |
| --- | --- |
| `GET /phones` | `{address: string \| null, port: number \| null, phones: Phone[]}`. `address` is `--phone-origin`, or null when there is no phone port |
| `POST /phones/code` | `{code: string, expiresAt: number}`. Replaces the previous code. `409` with `{error}` when there is no phone port, or when there are 20 phones |
| `POST /phones/:id/remove` | `{ok: true}` |

```ts
type Phone = { id: string; name: string; addedAt: number; lastSeenAt: number; connected: boolean }
```

All times are in milliseconds since 1970. While the **Phones** dialog is open, the app asks for the list every 2 seconds.

On the **phone's** port:

| Request | Answer |
| --- | --- |
| `GET /`, `GET /<file>` | The app |
| `GET /health` | `{"ok":true}` |
| `POST /pair` | Body: `{code, name}`. Sets the cookie and answers `{ok: true}`. `403` with `{error}` in plain words for a wrong or old code. The name is the user's text, 1 to 40 characters, without control characters or text-direction marks. A bad name is `400` and uses up no try |
| `GET /me` | `{name}` with a valid cookie, otherwise `401` |
| `POST /leave` | Removes this phone and its cookie. Its WebSockets close with `4401` |
| `GET /agents`, `GET /sessions`, `GET /sessions/:id/rows`, `GET /sessions/:id/rows/:rowId/output` | As on the desktop |
| `GET /sessions/:id/find`, `GET /sessions/:id/commands` | As on the desktop, for `@` and `/` in the composer. Added because a phone may write to the agent anyway, and the agent can read all of these files. The answers hold only paths, and names of commands. The content of a file is not for phones, apart from the lines in `GET /sessions/:id/changes` |
| `GET /projects` | `{projects: {path, name}[]}`: the projects that have a session, the last used first, at most 50. Added to start a session. A phone can't type a path, so it can't look for folders |
| `GET /folder?path=` | As on the desktop, for a path from `/projects` and no other one. Added so that the phone can say that changes stay behind |
| `GET /agents/:id/options` | As on the desktop. Added to choose the model |
| `POST /sessions` | As on the desktop, with a `folder` from `/projects`. For a project with Git, the agent always gets a separate copy. Added to start a session. A phone may write to an agent anyway, so this gives it no new rights, except in which project |
| `GET /setups`, `POST /setups/check` | As on the desktop, see [setups.md](setups.md#for-the-app). Added to start from a saved setup. A phone can't save one, and one with a folder inside a project is "missing" for it |
| `POST /sessions/setup` | As `POST /sessions` here, with the choices of a setup. With the permission to edit, files in the separate copy change without a yes |
| `POST /sessions/:id/settle` | As on the desktop: `{settled: boolean}`. Added to keep the list short. It works only when the session is done. While a value, a command or a text to send waits for the user, only the computer can settle it, because that ends what waits. It deletes nothing by itself, but a [clean-up on the computer](settings.md) looks at settled sessions, and asks there first |
| `POST /sessions/:id/snooze` | As on the desktop: `{until: number \| null}`. See [sessions.md](sessions.md#snooze) |
| `POST /sessions/:id/ask-again` | As on the desktop. It only takes a permission away |
| `POST /sessions/:id/bring-in` | As on the desktop, see [helpers.md](helpers.md#for-the-app). It changes files in the folder of the session, only to what a helper of this session did, and only when they still fit. Added because the card of a helper is in the chat |
| `GET /copies/space` | As on the desktop: how many separate copies there are, and the space that they use. Added for the [card about a full disk](problems.md). No names and no paths, and a phone can't delete one |
| `GET /sessions/:id/changes` | As on the desktop. Added to check the work. It shows the lines of changed files |
| `GET /shared` | `{me, machines: {id, name, lastSeen, client}[]}`. Added to choose a server. No addresses, settings or variables |
| `/far/:machine/…`, `/far/:machine/ws` | The same requests on another server of the group, see below |
| `GET /push` | `{key, on}`: the public key of this server for notifications, and whether this phone gets them |
| `POST /push` | Body: `{endpoint, keys: {p256dh, auth}}`, as the browser gives it. `400` for an address that is no known push service |
| `POST /push/off` | `{ok: true}`. Deletes the address |
| `/ws` | The cookie is checked before the connection opens. The first message is `hello` without a token |

Messages that a phone may send: `hello`, `subscribe`, `unsubscribe`, `prompt`, `answer`, `reply`, `stop`, `ping`, `waiting_remove`, `waiting_now`, `waiting_resume`, `after_limit` and `watching`. Any other known message gets an `error`, and the connection stays open. `{type: "watching", on: boolean}` says that someone looks at the app now. Messages from the server are the same as on the desktop, without those about variables and commands of terminals.

When a phone is removed, its WebSocket closes with code `4401`. The app then deletes what it saved and shows the code screen.

## App

- A second entry in `packages/ui`, built to its own folder, so the desktop's bundle stays the same. It shares the client, the chat, the approval card and the composer. It must run in Safari from iOS 17 and in current Chrome on Android.
- **Code screen**, as in mockup 38. In a normal Safari tab on an iPhone, explain first how to add ADE to the Home Screen: the Home Screen app may not share the tab's storage, so connect inside it.
- **Sessions**: groups "Needs you", "Done", "Working", "Snoozed" and "Settled", in that order. The last two start closed. Saved rows show at once, with "Updating…" until the server answers.
- **Search** looks for titles, projects and branches, as on the desktop, and also in what is settled. **Filter** limits the list to a server, a state, an agent or a project, and a line says what it is limited to. Both stay until the page ends.
- **A session**: the chat, **Stop** and the composer. **…** has what is rare: **See changes**, **Snooze** and **Settle**. The line below the title has the server and the branch, or that the server is away. Back goes to the list, also with the system's own back gesture.
- **Approvals** keep every rule from the desktop: the full text before anything can be allowed, hidden characters visible, and the click guard. Buttons are full width and at least 48 pixels high, with **Reject** apart from the others. An answer is never saved to send later.
  - **The card is above the composer,** and the chat has only a line for it. So it is there wherever the user has scrolled to. One card shows at a time, and the one that waits the longest comes first. What only the computer can answer comes last, so it never hides an approval. The click guard starts again with each of them, and when somebody scrolls in the card.
  - With a phone on its side and the keyboard open, there is no room for the card. It comes back after the keyboard.
  - When the box with the text has more than what shows, a line says so. That is measured, and not guessed from the number of characters.
- **The field for messages says what it is for:**

  | What waits | The field says | What sending does |
  | --- | --- | --- |
  | A question that takes an own answer | Or type your own answer | It is the answer to the question that shows. The card goes on to the next one, and after the last one the answers are sent |
  | An approval with a choice to refuse once | Tell it what to do instead | It refuses this one, and sends the text. Under the field stands "Rejects it, and sends this" |
  | Nothing, and the session changed files | Ask for changes | A message |

  The text counts for what was there when the user began to type it. When a question or an approval comes in the meantime, it is still a message, and refuses nothing. It never allows anything. It refuses an approval only when:
  - its card was in view,
  - it is still open when the text is sent, and
  - the connection was not lost in between. After that, the text can be there and the approval is still open, and the user decides again.

  With several open approvals, only the one that shows is refused.
- **Can't reach the server:** keep the saved sessions readable and say "Can't reach <computer>. Tailscale may be off." The composer keeps its text. Nothing is sent by itself later.
- **After sleep:** when the page becomes visible, treat the old connection as dead, connect at once, and catch up by number. Close the connection when the page has been hidden for 30 seconds.
- Respect the safe areas, the on-screen keyboard, and text size. Fields use at least 16 pixels, so that iOS doesn't zoom. The page itself doesn't zoom or bounce, but the chat scrolls normally.
- A web manifest and icons, so that it opens without browser bars.
- Removing the phone, or **Disconnect this phone**, deletes the saved sessions on it.

**On the computer:** a small **Phones** dialog. It shows two short steps, the address as a QR code and as text, the code in large digits with its remaining time, the command for Tailscale Serve, and the list of phones with **Remove**. The QR code holds only the address, never the code.

## Other servers

A phone is connected to one computer. That computer's server is its way to the others:

```text
phone ── /far/<machine>/… ──> its server ── pass ──> the machine door of the other server
```

- **The phone never gets a pass or an address.** Its server asks for the pass, as it does for the app on the computer ([servers.md](servers.md)), and keeps it in memory. So the phone can reach what the app on that computer can reach, and nothing more. The **Phones** dialog says so.
- **The same lists count.** Only the requests above go through, with the same checks. `/pair`, `/me`, `/leave`, `/push` and `/shared` are only for the phone's own server. Paths have only letters, numbers, `-`, `_`, `.` and `~`.
- **The server reads each message both ways.** From the phone: only the messages that a phone may send. To the phone: no message about variables, commands of terminals, terminals, sign-ins or the group, and nothing that it doesn't know.
- Removing the phone closes these connections too. So does a **no** on the other server. It counts at most 4 connections for each phone and server.
- A server that doesn't let this computer in answers `403`, and the app shows it as the desktop does. Without an answer it is `502`.
- On the other server, everything from a phone looks like the app of the phone's computer. Only the phone's own server knows which phone it was.

## A new session

As in mockup 28: the task, and one row each for the server, the project, the agent and the model. Each row opens a list. **Start session** sends it.

- Only projects that have a session on that server can be chosen. For another folder, start the first session on a computer. The server checks this, not the app.
- With Git, the agent works in a separate copy, on its own branch. The phone says when changes that are not committed stay behind.
- The last server, project and agent are chosen already. The text stays when the screen closes, until the page ends.
- The same check for keys in the text as everywhere else.
- A saved setup can be chosen, and what the agent may do without asking, as on the computer.
- A photo shows as a small picture below the task.

## Changes

**See changes** in the menu of a session opens the changes. One file at a time, as in mockup 28, with **Previous**, **Next** and a list of all files. Long lines wrap, because a finger can't scroll in two directions well. Back goes to the chat.

## Before and after

When an agent shows two images and calls them "before" and "after", they stand side by side with these words above, as in mockup 27. Both have the shape of the first one, at most 1.8 times as high as wide, and a taller one is cut at the bottom. Touching one opens all of it.

## Without a connection

A service worker keeps the app's own files, so the app opens without the computer. It keeps nothing else: no answer of the server goes through it. The saved sessions are in the browser's database, as before.

- The app opens from its saved files, and asks for newer ones each time. A new version waits until the app is hidden, so that nothing disappears under a finger.
- Without a connection, only reading works. Nothing is sent later by itself. Changes of files are not kept, so they can't be read then.
- Disconnecting or removing the phone deletes the saved sessions. It also asks the browser to empty its cache, which can have pictures of the sessions. Not every browser knows how, and it isn't tested on a real phone. The files of the app stay. They are the same for everybody and have nothing private.
- **A phone that is removed while it is away keeps its saved sessions until it connects again.** The server can't reach it before.

## Notifications

The server sends [Web Push](https://www.rfc-editor.org/rfc/rfc8030) itself, without a service of ADE in between. The user turns it on, on the phone: after the code, as in mockup 38, or later in the menu. An iPhone can only do it from the Home Screen.

**When.** A session, on any of the servers, starts to need the user or finishes. The server then waits 5 seconds. It sends nothing when the session went on in the meantime, or when someone looks at the app on that phone. Each session has one notification, and a newer one takes its place.

**What it says.** A title such as `acme-api on hetzner-1`, and one of these lines:

| State | Text |
| --- | --- |
| Approval | Claude Code needs your approval |
| Question | Claude Code has a question |
| Value of a secret | Claude Code needs a value. Answer on your computer |
| Command with secrets | Claude Code wants to run a command with secrets. Answer on your computer |
| Done | Claude Code is done |

- **Never the title of the session, a command, a path, a file or a secret.** The title is the beginning of what the user wrote, and nobody can be sure what is in it. So this is left out always, and not only when it looks dangerous.
- The names of the project's folder, the computer and the agent are in it. Hidden characters are taken out, and long names are cut.
- A notification can't approve anything. Touching it opens the session.

**What others can see.** The text is encrypted for the phone ([RFC 8291](https://www.rfc-editor.org/rfc/rfc8291)). Apple, Google, Mozilla or Microsoft see that this server sends something to this phone, when, and how large it is. All messages have the same size. They can also see which phones belong to the same server, and which notifications are about the same session, but not which session that is.

**Safety**

- The server only sends to these push services: `fcm.googleapis.com`, `updates.push.services.mozilla.com`, and names that end in `.push.apple.com` or `.notify.windows.com`. Only `https`, only port 443, and it follows no redirect. So a phone can't make the server send something to another address.
- The server's key for this is in `push.key` in the data folder, readable only by its user. It proves to the push service that the message comes from this server.
- A phone's address is a secret. It is in the database, never in a log and never in an answer. It is deleted with the phone, and when the push service says that it is over.
- A push service that fails is tried 3 more times, with longer waits. Then the notification is lost. The session itself is not. It stops trying as soon as something else is true of the session, when there is a newer notification, and when the other server left the group or said no.
- The phone asks the browser only after a touch on **Turn on notifications**. Turning them off deletes the address on the server and in the browser.
- At most 20 notifications a minute for the sessions of each server. More would say nothing that helps.
- Another server can be hacked. So this one looks at no more than 5000 sessions of each, and leaves out those with an id or a name of more than 300 bytes.
- A push service wants a contact of the sender. A real one would say whose server this is, so the server gives a made-up address.
- `--push-test <origin>` allows one more address, on `localhost`, for the tests.

## Security review

A second agent that had not written the code looked at the parts for other servers, new sessions, changes and notifications. It found nothing of high risk, two things of medium risk and eight small ones. All are fixed, and the attacks are tests now (`phone_attacks.rs`).

- **Medium:** a phone that was removed while it was still sending a new session could start it. A hacked server could fill the memory of the one that sends notifications.
- **Small:** a phone that was away for 90 days still got notifications. A late try could replace a newer notification, or go on after a server left the group. A phone could use up the passes of the app on the computer. A late answer could bring the names of servers back after disconnecting. A made-up link could stop the start of the app. There could be more than 50 connections. Some sentences here were not exact, and a little could stay in the browser.

Another agent looked at the card above the composer, the field that refuses, and settling. It found 13 things. All are fixed, and the attacks are tests now (`answer-attacks`, `phone_settle_attacks.rs`, `phone-list-attacks.test.ts`). The ones that count most:

- A command could have more lines than its box showed, and nothing said so.
- A request for a value or a text to send hid an approval that came later.
- A text could stop the agent for an approval that was over, or refuse one that nobody had seen.
- A phone could settle a session while something waited for the computer, and that ended it.
- A lost connection could refuse an approval later, by itself.

Not looked at: real push services, a real phone and Tailscale.

## Checks

1. All earlier tests still pass, and the desktop's port behaves exactly as before.
2. Connecting: right code, wrong code, old code, used code, 5 wrong tries, a replaced code, and two phones.
3. Every request and message that a phone must not use is refused, with and without a valid cookie. So are a wrong `Host`, a wrong `Origin`, the desktop's token on the phone port, and a phone's key on the desktop port.
4. Removing a phone closes its connection within a second, and its cookie stops working. A request that it has half sent does nothing any more.
5. The key and the code are in no log, no address and no file.
6. In a phone-sized window: the whole path from code to approval, back and forward, a dropped connection, a sleep, and a removed phone. 100 forced drops lose and repeat nothing.
7. Every new request is refused without a cookie, with the cookie of a removed phone, and for another server. A folder without a session can't be used. Nothing in an answer has an address of a server or a pass.
8. Notifications, against a pretend push service that decrypts them: each state, the same size, no title, command or path, none while someone looks, none after the phone is removed, and an address that is over.
9. Without a connection: the app opens with its saved sessions, and it gets a new version later.
10. In the iPhone simulator: the layout, the safe areas and the keyboard. There is no real iPhone to test with.
11. By hand on a real Android phone, in Chrome and from the Home Screen, over Tailscale: everything above, and the speed below.

## Pass marks on a real phone

Measured over Tailscale on the same Wi-Fi, with the session of 50,000 events.

| Measure | Pass | Fail |
| --- | --- | --- |
| Open to saved sessions shown | 1.5 s or less | Over 3 s |
| Frames on time while scrolling | 95% | Under 90% |
| New text arrives to text shown, 95th percentile | 50 ms or less | Over 100 ms |
| Back from sleep to up to date | 2 s or less | Over 5 s |
| Lost or repeated events after 20 drops | 0 | Any |

These marks are a first proposal. Nobody has measured a phone yet.
