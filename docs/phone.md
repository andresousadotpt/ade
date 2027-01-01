# Phone: contract

Step 3 of the [speed test](speed-test.md). It answers two questions: **can a phone follow and unblock agents over Tailscale, and is it fast enough?**

This page is the agreement between the server and the app. The safety rules of the [speed test](speed-test.md) and of [real agents](real-agent.md) still apply. If a part needs something different, change this page first.

The phone version is a **web app that you add to the Home Screen**. It works on Android and iPhone and needs no Apple account. **Android is tested first**, because that is the phone we have. It uses the same code as the desktop app, with a phone layout. Reports [16](research/16-phone-app.md) and [20](research/20-onboarding.md) explain the choices. The pictures are mockups 27, 28 and 38.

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

**Not tested yet on a real phone:** Tailscale, the unfolded screen, an approval, the Home Screen app, and slower phones. iPhone was only checked in the simulator.

## Included

Connect a phone with a code, see the sessions, read a session, answer approvals, send a message, and stop an agent. On the computer: add a phone, see the phones, and remove one.

**Left out for now:** notifications (part two), new sessions, terminals, changes, signing in to agents, several servers in one app, and the tabs Issues and Servers.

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
- **The server decides what a phone may do.** The phone port has only the requests and messages listed below. Hiding a button is not enough. A phone can't open a terminal, start a session, sign in to an agent, add phones or remove phones.
- Removing a phone closes its connections at once. A phone that has not connected for 90 days is removed.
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
| `GET /sessions/:id/find`, `GET /sessions/:id/commands` | As on the desktop, for `@` and `/` in the composer. Added because a phone may write to the agent anyway, and the agent can read all of these files. The answers hold only paths, and names of commands. The content of a file is still not for phones |
| `/ws` | The cookie is checked before the connection opens. The first message is `hello` without a token |

Messages that a phone may send: `hello`, `subscribe`, `unsubscribe`, `prompt`, `answer`, `stop`, `ping`. Any other known message gets an `error`, and the connection stays open. All messages from the server are the same as on the desktop.

When a phone is removed, its WebSocket closes with code `4401`. The app then deletes what it saved and shows the code screen.

## App

- A second entry in `packages/ui`, built to its own folder, so the desktop's bundle stays the same. It shares the client, the chat, the approval card and the composer. It must run in Safari from iOS 17 and in current Chrome on Android.
- **Code screen**, as in mockup 38. In a normal Safari tab on an iPhone, explain first how to add ADE to the Home Screen: the Home Screen app may not share the tab's storage, so connect inside it.
- **Sessions**: groups "Needs you", "Working" and "Done", in that order. Saved rows show at once, with "Updating…" until the server answers.
- **A session**: the chat, with the approval card, **Stop** and the composer. Back goes to the list, also with the system's own back gesture.
- **Approvals** keep every rule from the desktop: the full text before anything can be allowed, hidden characters visible, and the click guard. Buttons are full width and at least 48 pixels high, with **Reject** apart from the others. An answer is never saved to send later.
- **Can't reach the server:** keep the saved sessions readable and say "Can't reach <computer>. Tailscale may be off." The composer keeps its text. Nothing is sent by itself later.
- **After sleep:** when the page becomes visible, treat the old connection as dead, connect at once, and catch up by number. Close the connection when the page has been hidden for 30 seconds.
- Respect the safe areas, the on-screen keyboard, and text size. Fields use at least 16 pixels, so that iOS doesn't zoom. The page itself doesn't zoom or bounce, but the chat scrolls normally.
- A web manifest and icons, so that it opens without browser bars.
- Removing the phone, or **Disconnect this phone**, deletes the saved sessions on it.

**On the computer:** a small **Phones** dialog. It shows the address as a QR code and as text, the code with its remaining time, the command for Tailscale Serve, and the list of phones with **Remove**. The QR code holds only the address, never the code.

## Part two: notifications, and opening without a connection

Not now. Until then, the app can't open while the computer is out of reach. Saved sessions can be read only if the app is still open.

Web notifications need a service worker, keys on the server, and requests from the server to Apple's or Google's push service. The text will be encrypted for the phone. A notification can never approve anything.

## Checks

1. All earlier tests still pass, and the desktop's port behaves exactly as before.
2. Connecting: right code, wrong code, old code, used code, 5 wrong tries, a replaced code, and two phones.
3. Every request and message that a phone must not use is refused, with and without a valid cookie. So are a wrong `Host`, a wrong `Origin`, the desktop's token on the phone port, and a phone's key on the desktop port.
4. Removing a phone closes its connection within a second, and its cookie stops working.
5. The key and the code are in no log, no address and no file.
6. In a phone-sized window: the whole path from code to approval, back and forward, a dropped connection, a sleep, and a removed phone. 100 forced drops lose and repeat nothing.
7. In the iPhone simulator: the layout, the safe areas and the keyboard. There is no real iPhone to test with.
8. By hand on a real Android phone, in Chrome and from the Home Screen, over Tailscale: everything above, and the speed below.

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
