# Speed test: measuring

Starts the server and the desktop app, measures them, and compares the results with the pass marks in [the contract](../docs/speed-test.md). The marks are in `budgets.json`.

## Run it

You need macOS, Node 24 or newer, a release build of the server, and a built app.

```sh
cd bench
pnpm install --ignore-workspace
pnpm bench              # everything, about 17 minutes
pnpm bench key frames   # only these
pnpm bench --help
```

Before you start: unlock the Mac, connect power, close heavy programs, and leave the app's window in front. The test keeps the screen awake, but it cannot wake or unlock it.

| Name | Measures |
| --- | --- |
| `key` | Key to screen |
| `text` | New text to screen |
| `frames` | Frames on time while scrolling |
| `blank` | Blank areas while scrolling, and rows in the page |
| `switch` | Switch between cached sessions |
| `diff` | 10,000-line diff |
| `cold` | Cold start |
| `memory` | Desktop and server memory |
| `drops` | Lost or repeated events after forced drops |

Results go to `results/` as JSON with every sample, and as a Markdown table. Git ignores that folder. The files hold the chip, model, memory size, macOS version and screen rates, but no names, paths, addresses or other programs. If other programs were busy, their names appear only in the terminal. The exit code is 0 when all pass, 1 for any fail or error, 2 for any in between, and 3 for any not valid. The most serious one wins, in the order 1, 3, 2.

Each measurement starts its own server and app on its own copy of the made-up data. All temporary files are deleted and all processes stopped at the end, also after an error or Ctrl+C.

While it runs, the app has an open DevTools port on `127.0.0.1`. Any program on the Mac could use it to control the app, so use only made-up data.

## How results are judged

- **Times** use the 95th percentile. **Memory, rows, blank areas and lost events** use the worst value. **Frames** use the share of all frames in all scrolls.
- Percentiles are real measured values (nearest rank), and nothing is rounded before it is compared.
- A run that gives no number, such as a session that never appears, makes the whole result a fail. It is never left out.
- **With 20 runs, a 95th percentile is weak.** It is simply the second-worst run, and there is a 36% chance that even the worst run is better than the true value. An upper limit with 95% confidence needs at least 72 runs. The report says this next to each result. `--runs 100` gives a firmer answer, and `key` types 200 keys for this reason.
- Runs in one session of the app can influence each other, so the confidence intervals are a little too narrow.

### When a result is not valid

The test looks at the Mac before each measurement and every 10 seconds during it. For cold start, it looks at every fifth run.

| Condition | Spoils |
| --- | --- |
| Screen asleep or locked, page hidden, no window, or over half of the window covered | Everything except `drops` |
| Battery power, Low Power Mode, processor slowed by heat | Times and frames |
| Other programs using over 25% of all processor time | Times and frames |
| Page not drawing at the display's rate | `key`, `text` and `frames` |
| Debug build of the server, page from a development server, or fewer than 50,000 events | Everything |
| Fewer than 20 runs | Everything except `memory` and `drops` |

A result that is not valid keeps its number, and says what that number would have meant. The limits of 25% and one half are our own choice.

## Methods

**Connection.** The test uses the Chrome DevTools Protocol directly. Playwright uses the same protocol, but [checks each element before a click](https://playwright.dev/docs/actionability), which includes waiting for two animation frames. All times come from clocks inside the app, so the delay of the connection is not in any number.

**Load.** `/bench/load` sends 200 updates a second to `s1`, which is on the screen, and `s2`. One terminal prints constantly, and the test checks that bytes really arrive. Cold start has no load, because the app starts the server itself.

### Key to screen

The test types 200 keys at random moments, 60 to 140 ms apart, and finds the time each letter was shown in two ways:

1. **Chromium's own record**, the `EventLatency` entry in a trace. It runs from the key event to the time the frame was presented.
2. **From the page:** the time that the text field changed, then the frame that drew this change, then the time that the trace says this frame was presented.

The later of the two counts. The test also checks that the field contains every letter.

The [Event Timing API](https://www.w3.org/TR/event-timing/) is only a rough check in the details. It rounds to 8 ms and never reports anything under 16 ms, so on a fast display it hides the best keys. `requestAnimationFrame` alone runs before drawing, so it would give a number that is too low.

**Left out:** the keyboard, macOS before it hands the key to the app, and the display itself. The key is made inside the app's main process ([source](https://github.com/chromium/chromium/blob/main/content/browser/devtools/protocol/input_handler.cc)). The presented time is Chromium's report and not a measurement of light. Check with a high-speed camera a few times a year.

### New text to screen

The test sends 50 prompts with unique text to the open session. The time runs from the moment the WebSocket message reaches the page to the moment its frame is presented. The details also give the time from the server's own event, which includes the 8 ms that the server may collect events for.

If the app reads its socket in a worker, the page cannot see the message arrive. The result then counts from the server's event, and says so.

### Frames on time

The test first measures the real time between frames, and compares it with the rate that macOS reports. It then makes 20 scrolls of 2 seconds at 3,000 pixels a second, with wheel events from the browser itself. The first starts at the end of the chat, and the others start all over the session, up and down.

It counts frames in two ways, and **the lower one counts**:

- **Page:** gaps between `requestAnimationFrame` times. This is where rows are made.
- **Screen:** gaps between the times that frames were presented, from `PipelineReporter` entries in the trace.

They differ because Chromium can move old content smoothly while the page is stuck. A frame is not missed when Chromium had nothing to draw. This happens because the made-up wheel sends about 120 events a second, which is fewer than the frames of a 144 Hz display. The details also hold Chromium's own count of dropped frames. It can be much higher, because it also counts a frame that moved on time but got its new page content one frame late.

**Left out:** what macOS does with the frame after Chromium hands it over.

### Blank areas and rows

This is a separate scroll, because taking pictures costs time and would spoil the frame count. After each frame the page checks how much of the chat has no row. The test also takes pictures of what Chromium really shows, and looks for plain bands more than 100 px taller than any seen while standing still. The result is the longest time that either one was blank.

Pictures arrive a little slower than frames, so a blank moment of one or two frames can be missed. A row marked `aria-busy`, which keeps a place for content that is still loading, counts as blank.

Rows are counted by the test and by the app. The higher number counts.

### Switch and diff

The time runs from the mouse press to the app's performance mark, both on the page's clock. The app sets the mark two frames after its update, so the number is up to one frame too high. The test then checks that the page shows the right session, or real lines of the diff.

A switch that does not come from the cache is a fail. Colour in the diff may come later and is not measured.

### Cold start

First the app opens `s1` once, saves its cache and quits. Then the test starts it 20 times. The time runs from just before the process is created to `ade:rows-painted` with source `cache`. The app starts the server itself, as it does for a user. The test connects only after 3 seconds, so that it does not slow the start.

**macOS keeps program files in memory between runs.** The first start after a restart of the Mac is slower, and this test does not measure it. The two times come from clocks in two processes. They differed by less than 0.1 ms in three checks.

### Memory

All 20 sessions are opened once, then the load runs for 10 minutes. Memory is read 20 times in the last minute, and every 30 seconds before that, so growth is visible.

The number is the total of macOS's `footprint` tool for all processes of the app together. It counts memory that several processes share once. Adding up resident memory counts it many times. The server is measured the same way, and compared with what it reports. MB means 1,000,000 bytes.

The 20 values come from one start of the app, so they show how steady it is, not how much starts differ.

### Forced drops

The connection is cut 100 times under load, at random moments. Some cuts come at once, while the app is still catching up. Then the load stops, and the result adds up:

- events missed and events applied twice, from the app's counters
- the distance between the app's last event and the server's
- **rows whose text differs from the server's**, for every row that the load made

The last check does not trust the counters. It ignores punctuation, because the app may draw Markdown, and allows labels that untouched rows also have. A lost or repeated piece that is only punctuation is therefore not seen in the text.

## Check the tools

```sh
pnpm test        # statistics, verdicts and trace reading
pnpm exec install-electron
pnpm test:fake   # adds known problems to a small fake app, about 6 minutes
```

`pnpm bench --fake --faults '{"keyDelayMs":60}'` runs the whole tool on the fake app. The faults are listed at the top of `test/fake/app/page.js`.
