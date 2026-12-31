# Speed test: contract

The first code in this repository. It answers one question: **can a Rust server with an Electron and React app stay fast with your worst session?**

The reasons and pass marks come from [report 15](research/15-multiplatform-and-speed.md), "First prototype". This page is the agreement between the three parts. If a part needs something different, change this page first.

## Results of step 1

**Yes. Every measure passed** in one full run on 31 December 2026, with the app that also runs real agents. The Mac was an Apple M4 Pro with 24 GB, macOS 26.5.1 and a 144 Hz display.

| Measure | Result | Pass mark | Runs |
| --- | --- | --- | --- |
| Key to screen | 23.2 ms | 33 ms | 200 keys |
| New text arrives to text shown | 22.6 ms | 33 ms | 50 |
| Frames on time while scrolling | 100% | 99% | 20 |
| Longest blank area while scrolling | 0 ms | 100 ms | 20 |
| Rows in the page | 70 | 150 | 21 |
| Switch between cached sessions | 21.9 ms | 100 ms | 20 |
| 10,000-line diff readable | 27.1 ms | 200 ms | 20 |
| Cold start to cached session | 298 ms | 1 s | 20 |
| Desktop memory, 20 sessions | 495.3 MB | 600 MB | 1, after 10 minutes of load |
| Server memory, 20 sessions | 10.3 MB | 150 MB | 1, after 10 minutes of load |
| Lost or repeated events | 0 | 0 | 100 drops |

**Scrolling failed its mark at first.** The first run had 97.06% of frames on time. Chromium skipped the page when a scroll event came late and the page's previous frame had changed nothing. Now one invisible pixel moves while the user scrolls (`packages/ui/src/scroll-pulse.ts`). The delay between a scroll event and the screen stayed at about 18 ms. Measure `frames` again after every Electron upgrade.

**Limits of these numbers**

- The sessions are made up. For real agents, see [Real agents](real-agent.md#results).
- The test makes its own key and scroll events. Nobody has checked with a real mouse, trackpad or high-speed camera.
- With 20 runs, the 95th percentile is only a rough value.
- A cold start right after the Mac restarts is slower, because macOS keeps program files in memory.
- Only one Mac was measured. Linux and the iPhone are not tested.

## Parts

| Part | Folder | Contains |
| --- | --- | --- |
| Server | `Cargo.toml`, `crates/ade-daemon/` | Made-up sessions, SQLite, HTTP, WebSocket, terminals, load generator |
| App | `package.json`, `pnpm-workspace.yaml`, `packages/`, `apps/desktop/` | Protocol types, connection and cache, React screens, Electron shell |
| Measuring | `bench/` | Scripts that start both, measure, and compare with `bench/budgets.json` |

**Order**

1. Mac: server, app and measuring script, with made-up sessions.
2. One real agent over ACP.
3. iPhone over Tailscale.

This page covers step 1. Leave out settings, Git actions, sign-in, approvals that do anything, and the server map. Use plain styling with the colours from the mockups.

## Safety rules

The server can open a shell, so even a test version needs these:

- Listen on `127.0.0.1` only.
- Every HTTP request except `GET /health` needs `Authorization: Bearer <token>`. The first WebSocket message must be `hello` with the same token. `OPTIONS` requests from an allowed origin need no token, because browsers can't send one. Compare tokens in constant time.
- The token comes from `ADE_TOKEN`. Without it, the server makes a random one for each start. Never write it to a log, a URL or the database.
- Refuse any request or WebSocket whose `Origin` is present and is not `app://ade` or `http://localhost:5173`. Refuse any `Host` that is not `127.0.0.1` or `localhost`.
- `/bench/*` exists only when the server runs with `--bench`.
- Electron: `contextIsolation` and `sandbox` on, `nodeIntegration` off, no remote content, new windows and navigation blocked, a strict content security policy. The token reaches the page through the preload script.

## Server

```text
ade-daemon --port 7421 --data <folder> [--bench]
ade-daemon seed --data <folder> --sessions 20 --events 50000
```

- `--port 0` picks a free port.
- When ready, print one JSON line to standard output: `{"ready":true,"port":7421}`. If the server made the token itself, add `"token"`. Logs go to standard error.
- `seed` always produces the same data from the same numbers. Session `s1` has the full number of events and becomes at least 20,000 rows. The other sessions have 500 to 3,000 events.
- Made-up content is a realistic mix: short and long replies, Markdown lists, code blocks, tool calls with output, file changes, accents, emoji, Japanese and very long lines.

### Session

```ts
type Session = {
  id: string; title: string; project: string
  agent: "claude" | "codex" | "opencode"
  status: "running" | "needs_you" | "done"
  lastSeq: number; rowCount: number; updatedAt: number // ms
}
```

### Events and rows

The server saves **events**, numbered per session from 1 with no gaps. It also keeps **rows**, which are what the app draws. A row can be made of many events.

```ts
type Event = { seq: number; ts: number } & (
  | { kind: "user"; rowId: string; text: string }
  | { kind: "text_start"; rowId: string }
  | { kind: "text_delta"; rowId: string; text: string }
  | { kind: "text_end"; rowId: string }
  | { kind: "tool_start"; rowId: string; verb: string; target: string }
  | { kind: "tool_end"; rowId: string; ok: boolean; result: string; preview: string; outputBytes: number }
  | { kind: "status"; status: Session["status"] }
)

type Row = { id: string; index: number; firstSeq: number; lastSeq: number; ts: number } & (
  | { type: "user"; text: string }
  | { type: "text"; text: string; done: boolean }
  | { type: "tool"; verb: string; target: string; state: "running" | "ok" | "failed"; result: string; preview: string; outputBytes: number }
)
```

`index` starts at 0. `preview` is at most 400 characters. `status` events make no row.

### HTTP

| Request | Answer |
| --- | --- |
| `GET /health` | `{"ok":true}` |
| `GET /sessions` | `{sessions: Session[]}`, newest first |
| `GET /sessions/:id/rows?limit=100` | The last rows: `{session, rows: Row[], seq}`. `seq` is the last event these rows include |
| `GET /sessions/:id/rows?start=4000&limit=100` | Rows from index 4000. Same shape. A `limit` above 200 becomes 200 |
| `GET /sessions/:id/rows/:rowId/output` | Full tool output as plain text |
| `GET /diff/bench` | `{files: {path: string; patch: string}[]}`, 10,000 changed or context lines in total |
| `POST /bench/load` | Body: `{sessions: string[], updatesPerSecond: number}`. Adds `text_delta` events, with a new row about every 200 updates. The rate is the total for all sessions |
| `POST /bench/stop` | Stops the load. Answers when it has stopped: `{lastSeq: {[id]: number}}` |
| `POST /bench/drop` | Cuts every WebSocket without a closing handshake |
| `GET /bench/memory` | `{footprintBytes: number}` for the server |

### WebSocket `/ws`

JSON text messages, except terminal output.

| From the app | Meaning |
| --- | --- |
| `{type:"hello", token}` | Must come first, within 5 seconds |
| `{type:"subscribe", sessionId, afterSeq}` | Send events after this number, then live ones |
| `{type:"unsubscribe", sessionId}` | |
| `{type:"prompt", sessionId, text}` | Adds a `user` event |
| `{type:"term_open", termId, cols, rows, mode}` | `termId` is a number chosen by the app. `mode` is `"shell"`, or `"flood"` for constant printing (only with `--bench`) |
| `{type:"term_input", termId, data}` | Text typed by the user |
| `{type:"term_resize", termId, cols, rows}` | |
| `{type:"term_ack", termId, bytes}` | Bytes drawn since the last message of this kind |
| `{type:"term_close", termId}` | |
| `{type:"ping", id}` | Answer: `{type:"pong", id}` |

| From the server | Meaning |
| --- | --- |
| `{type:"ready", sessions}` | The answer to `hello` |
| `{type:"events", sessionId, events}` | Always in order. The server collects events for up to 8 ms and sends them together |
| `{type:"reset", sessionId, seq}` | More than 2,000 events were missed. The subscription ends. Fetch the last rows, then subscribe after their `seq`. Also sent when `afterSeq` is past the last event |
| `{type:"session", session}` | The title, status or counts changed. At most 4 a second for each session |
| `{type:"term_exit", termId, code}` | Comes after all output, so the app must keep sending `term_ack`. Not sent after `term_close` |
| `{type:"error", message, sessionId?, termId?}` | |
| Binary message | Terminal output: `termId` as 4 bytes, little-endian, then raw bytes |

**Terminals** belong to their WebSocket and end with it. The server stops reading a terminal when 1 MiB is waiting for `term_ack`.

**A slow app must not use up server memory.** When more than 4 MiB waits for one WebSocket, drop its waiting events and send `reset`.

## App

- Vite, React and TypeScript in `packages/`. Electron shell in `apps/desktop/`. No component library.
- The shell starts the server, unless `ADE_URL` and `ADE_TOKEN` are set. `ADE_DAEMON` is the path of the server program and `ADE_DATA` is its data folder.
- `ADE_BENCH=1` turns on `window.__adeBench`. `ADE_USER_DATA` sets Electron's own data folder.
- Screens: session list, chat, composer, one diff, and up to four terminals.
- The last rows of recent sessions are saved in IndexedDB and shown before the server answers.
- Screen updates from the socket happen at most once per frame. A new piece of text redraws only its own row.
- Only rows near the visible part exist in the page, at most 150. Scrolling up must not make the content jump.
- The chat follows new text only when it was already at the bottom.

### What the measuring script uses

Test ids (`data-testid`): `session-<id>`, `transcript` (the element that scrolls), `row` (with `data-index`), `composer`, `open-diff`, `diff`, `open-terminal`, `open-flood` (a terminal that prints constantly, only with `ADE_BENCH=1`), `terminal-<termId>`. Rows that are still loading have `aria-busy="true"`. At start, the app opens the session that was open last.

Performance marks, set after the content is painted (two animation frames after the update):

- `ade:shell-painted`
- `ade:rows-painted`, with `detail: {sessionId, source: "cache" | "server"}`
- `ade:diff-painted`

```ts
window.__adeBench = {
  stats(): {
    rowsInDom: number
    maxRowsInDom: number
    gaps: number          // events missed
    duplicates: number    // events applied twice
    lastSeq: Record<string, number>
    maxCommitsPerFrame: number
    otherRowRenders: number // rows drawn again when text was added to another row
    connected: boolean
    reconnects: number
  }
  resetStats(): void
  scrollToIndex(index: number): void
}
```

`gaps` and `duplicates` count events that reach the app's state. An event that the app receives twice and ignores is not a duplicate.

## Pass marks on the Mac

| Measure | Pass | Fail |
| --- | --- | --- |
| Key to screen, 95th percentile | 33 ms or less | Over 50 ms |
| Frames on time while scrolling | 99% | Under 97% |
| Switch between cached sessions | 100 ms or less | Over 200 ms |
| 10,000-line diff readable | 200 ms or less | Over 500 ms |
| Cold start to cached session | 1 s or less | Over 2 s |
| Desktop memory, 20 sessions | 600 MB or less | Over 800 MB |
| Server memory, 20 sessions | 150 MB or less | Over 300 MB |
| Lost or repeated events after 100 forced drops | 0 | Any |
| Rows in the page | 150 or less | Over 150 |
| New text arrives to text shown, 95th percentile | 33 ms or less | Over 50 ms |
| Longest blank area while scrolling | 100 ms or less | Over 100 ms |

Times are judged by the 95th percentile, memory and rows by the highest value, and frames all together, at the display's own rate.

**Load during the test:** two sessions get 200 updates a second in total, and one terminal prints constantly.

**Honest numbers:** use release builds. Report the machine, screen rate, number of runs and spread. Keep failed results. Never change a pass mark to make a test pass.
