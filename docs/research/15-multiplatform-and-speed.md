# Multiplatform and speed: which technology to build on

Research date: 31 December 2026. Scope: one developer, one user, a desktop app, a phone app, and one daemon per machine.

**How to read this report.** Linked statements come from the linked source. **[Inference]** marks my own reasoning. I read source code at the commits listed in [Sources and versions](#sources-and-versions). I did not build, run or measure anything, so every number in the budget is a target, not a result. [What I could not verify](#what-i-could-not-verify) lists the gaps.

## Recommendation

| Part | Choice |
| --- | --- |
| **Daemon** | Rust, one binary per machine, SQLite for history |
| **Desktop app** | Electron, showing a TypeScript and React interface. The window talks straight to each daemon |
| **Phone app** | The same interface code with a phone layout, inside a Capacitor shell |
| **Wire** | One WebSocket per app and daemon for live events. HTTP for history, diffs, files and images. Both go directly over Tailscale |
| **Shared code** | Message types written once in Rust, with TypeScript generated from them. One TypeScript client core for desktop and phone |

**Why this stack**

1. **It runs everywhere from one interface.** Text input, selection, screen readers, terminals, diffs, the node canvas and the desktop picture already work in Chromium. The desktop engine is the same on macOS, Windows and Linux.
2. **The slow parts are mostly not the window toolkit.** T3 Code's team blames too much data, heavy lists and endless animations. Codex users report the same kind of animation problem. **[Inference]** Those problems follow you into any toolkit.
3. **One person can finish it.** T3 Code keeps a React Native app beside its web app. It carries forks and dozens of patches, and is now writing its phone app a second time.

**What you give up.** An Electron app uses more memory and probably starts slower than a native Rust app. In one independent test, OpenCode's Rust interface used 192 MB and its Electron version 708 MB. If low memory matters more to you than finishing sooner, the runner-up is the better choice.

**Runner-up: a Rust interface on Rune**, the toolkit OpenCode moved to on 17 December 2026. It has the best published numbers, and an open-source app of nearly the same kind already uses it. It also has no releases, serious open bugs, and no phone app that I could find. The Rust daemon keeps this option open.

**Speed budget** (reasons and methods in [section 4](#4-speed-as-numbers))

| Action | Target |
| --- | --- |
| Cold start to a readable cached session | 1 second |
| Switch to a cached session | 100 ms |
| Key press to letter on screen, while an agent streams | 33 ms |
| Text arrives to text shown | 33 ms |
| Open a 10,000-line diff | 200 ms |
| Scroll a 50,000-event session | 99% of frames on time |
| Memory, desktop app, idle and with 20 sessions | 400 MB and 600 MB |
| Memory, daemon, idle and with 20 sessions, without the agents | 50 MB and 150 MB |
| Live again after sleep, on a direct connection | 1 second |

**Build first:** a small prototype that replays a 50,000-event session through the real stack on a Mac and an iPhone. If it misses the targets after the known fixes, build the same test on Rune before writing the app. ([Section 7](#7-verdict))

## 1. App technology

### What this app needs

I looked at mockups 05, 11, 18 and 20.

- **Hard:** two live chats side by side, long history, large diffs, several terminals, and a composer with inline chips for files, agents and servers.
- **Easy:** the node canvas has about five nodes, and the usage chart about 90 bars. **[Inference]** Neither should influence the choice.
- **A trap:** several "Running" spinners stay on screen for as long as agents work. See [the Codex case](#what-comparable-products-report).

### Comparison

| Option | Fit for this app | Phones | Main problem | Licence |
| --- | --- | --- | --- | --- |
| **Electron** (45.8) | Strong. One engine, with mature text, input and accessibility | Interface code reused in a phone shell | Memory and start time | MIT |
| **Tauri 2** | Good on Windows. Weaker on macOS and Linux | Yes | Three different web engines | MIT or Apache-2.0 |
| **SwiftUI and AppKit** | Probably best on a Mac | iOS only | A separate app for each platform | Apple platform tools |
| **Flutter** (3.50) | Fair. You build or adapt the diff view, terminal and selection | Strong | Several windows are [still experimental](https://flutter.dev/blog/desktop-windowing-apis) | [BSD-style](https://github.com/flutter/flutter/blob/master/LICENSE) |
| **Compose Multiplatform** (1.13) | Fair, with the same missing parts | Strong | [Runs on the JVM on desktop](https://github.com/JetBrains/compose-multiplatform) | Apache-2.0 |
| **React Native** with macOS and Windows | Weak on desktop | Strong | Desktop support is a [separate fork for macOS](https://github.com/microsoft/react-native-macos), behind the main version. No official Linux target found | MIT |
| **Rune** (no release) | Strong. Made for a coding-agent app | iOS and Android hosts exist | Very new, one company | MIT |
| **GPUI** | Strong on desktop. Powers Zed | [iOS experimental](https://github.com/zed-industries/gpui), no Android | Phone gap. Breaking changes before 1.0 | Apache-2.0 |
| **Slint** (1.19) | Weak. Rich text, diffs and terminals are your work | [Yes](https://github.com/slint-ui/slint) | Missing parts for this app | Royalty-free, GPL or paid |
| **egui** (0.38) | Weak. [Native look is a non-goal](https://github.com/emilk/egui) | Android listed | Text-heavy interface | MIT or Apache-2.0 |
| **Iced** (0.14) | Weak | None found | Calls itself [experimental](https://github.com/iced-rs/iced). No release in a year | MIT |
| **Dioxus** (0.7) | Like Tauri: [web view, with an experimental native renderer](https://github.com/DioxusLabs/dioxus) | Yes | Adds little over Tauri here | MIT or Apache-2.0 |

The "Fit" ratings are **[Inference]**. For Slint, egui, Iced and Dioxus I read only the project pages and release lists.

### Why not Tauri 2

Tauri is the obvious choice for a small, fast app, so these are the reasons against it:

- **OpenCode tried it and left.** Its developer wrote that Tauri's WebKit on macOS and Linux [performed worse than Chromium when rendering their app](https://dev.to/brendonovich/moving-opencode-desktop-to-electron-4hip) and looked different between systems. The post gives no benchmark.
- **Smooth scrolling on a Mac.** Requests to let web views [draw above 60 frames per second](https://bugs.webkit.org/show_bug.cgi?id=294338) are still open.
- **Linux graphics.** Tauri documents [blank windows, flicker and crashes](https://v2.tauri.app/develop/debug/linux-graphics/), mostly with NVIDIA drivers. It also warns that canvas content can silently become slow.
- **WebRTC on Linux.** WebKitGTK's build file [turns it on only with experimental features](https://github.com/WebKit/WebKit/blob/main/Source/cmake/OptionsGTK.cmake).
- **The memory gain is uncertain.** One Linux comparison measured about [207 MB for Electron and 185 MB for Tauri](https://github.com/tauri-apps/tauri/issues/5889). Counting only private memory, Tauri used more.

Tauri 3 is testing a bundled Chromium, but it is an alpha. **[Inference]** If that becomes stable, moving the shell from Electron is small work, provided the shell stays thin.

### What comparable products report

| Product | Technology | What happened |
| --- | --- | --- |
| **OpenCode desktop** | Tauri, then Electron, then [Rust on Rune](https://github.com/anomalyco/opencode/releases/tag/v2.6.0) | Claims "up to 100x" faster. I found no published test behind it |
| **T3 Code** | Electron, React, Node server, React Native phone app | Blames [too much WebSocket data, animations and heavy lists](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/AGENTS.md) |
| **Codex app** | Electron with a Rust backend | A user profile found [62–68% GPU use](https://github.com/openai/codex/issues/16857) while "Thinking". The reported cause is a small endless animation |
| **VS Code** | Electron | Moved agent sessions to a [separate host process](https://code.visualstudio.com/blogs/2026/08/26/agent-host-architecture) with snapshots and ordered updates |
| **Zed** | Rust on GPUI | Says a [120 fps deadline may be nearly impossible in Electron](https://zed.dev/blog/videogame), based on building Atom. Written in 2023 by a vendor |
| **Warp** | Own Rust interface | Explains [why this is hard](https://www.warp.dev/blog/why-is-building-a-ui-in-rust-so-hard) |
| **Linear** | Web on desktop, [native phone apps](https://linear.app/mobile) | Known for a local-first cache, not a special toolkit |
| **Shopify** | [Left React Native for native](https://shopify.engineering/back-to-native) in September 2026 | Says coding agents reduce the value of shared code. Also says React Native can be fast |
| **Claude desktop** | Electron | A [Swift rewrite was reported as an experiment](https://daringfireball.net/linked/2026/08/02/cherny-claude-swift) |
| **Ghostty** | Native interface per platform over a shared core | Its terminal core is now [a separate library](https://github.com/ghostty-org/ghostty/releases/tag/vt-1.1.0) |

### Is native faster here?

**For memory, very likely. For start time, probably. For scrolling and typing, unproven.**

- **Memory.** On a Mac mini M4, a tester measured [192 MB for the Rust interface and 708 MB for Electron](https://note.com/hacklog_stealth/n/n57cdb8d4c339?hl=en). It was a single run on a pre-release version, and the Electron version's server had failed to start.
- **The backend was larger than either.** In that test, OpenCode's TypeScript server used 755 MB.
- **Start.** Rune's authors measured about [40 ms from warm launch to first frame](https://github.com/anomalyco/opencode-rune/pull/905) on Windows. I found no fair Electron measurement.
- **Drawing.** Rune's own [bottleneck study](https://github.com/anomalyco/rune/blob/321936446ea67cecde42d8abc91b1cb98cd4ef91/research/33-real-bottlenecks.md) on a 1,200-message chat measured 5.5 ms at the 95th percentile, both while streaming and while typing. That excludes the GPU and the display. Its slow frames came from rebuilding too much of the screen, the same mistake that slows web apps.
- **Rust is no guarantee.** Users report Codex's Rust server reaching [about 4.4 GB on long threads](https://github.com/openai/codex/issues/21134).

## 2. The daemon

### Language

| | Rust | TypeScript on Node or Bun | Go |
| --- | --- | --- | --- |
| **Official ACP library** | [Yes](https://github.com/agentclientprotocol/agent-client-protocol) | [Yes](https://github.com/agentclientprotocol/agent-client-protocol) | No. [Community only](https://agentclientprotocol.com/libraries/community) |
| **One-file install** | Yes, a small native binary **[Inference]** | Yes, about [20 to 160 MB with Bun](https://bun.com/blog/bun-v1.5). T3's Node build has [no Intel Mac version](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/operations/03_release.md) | Yes |
| **Memory** | Low if you limit what stays loaded | [53 MB compiled and 98 MB on Node](https://bun.com/blog/bun-v1.5) for a small web server under load. Vendor test | Not measured |
| **Terminals** | [`portable-pty`](https://github.com/wezterm/wezterm/tree/main/pty) | `node-pty`, a native add-on | Community libraries |
| **SQLite** | `rusqlite` | Built in | Community libraries |
| **Building for other systems** | Needs a build per target | Bun's new compiler [builds only for the machine it runs on](https://bun.com/blog/bun-v1.5). The older mode builds for others | Easiest **[Inference]** |
| **Code shared with the apps** | Types only | Types and logic | Types only |

**Choose Rust, but not because users will feel the language.** **[Inference]** They won't. The reasons are:

1. The daemon runs all day on small servers, beside agents that need the memory.
2. It mostly handles processes, terminals, sockets and files.
3. It installs over SSH as one file, with no runtime to match.
4. It has an official ACP library, and the official Rust MCP library suits the gateway.
5. It keeps the Rust interface possible later.

**TypeScript on Node is a sound alternative**, and T3 Code ships it. It lets one language cover everything. Choose it if writing Rust slows you down noticeably during the prototype. Many ACP agents need Node on the machine anyway ([ACP report](01-acp.md)), so avoiding Node on every server is not a real benefit.

### Shape

- **One process** for sessions, terminals, Git, the MCP gateway and the usage ledger. Agents are child processes.
- **SQLite** in write-ahead mode, with one writer. Save the event first, then send it.
- **Large bodies in files**, not in rows: command output, images and old tool results.
- **System `git`** for anything that changes a repository, so that hooks, credentials and settings behave as you expect. **[Inference]**
- **Load on demand.** Keep only active sessions in memory. The Codex report shows what happens otherwise.
- **Slow work on its own threads.** Git, SQLite and compression must not delay terminal input.

**Updates.** Follow the [remote servers report](04-remote-servers.md): install versions side by side, switch a link, and update only when no agent is working. Copy the database before a schema change, as [T3 Code does](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/internals/07_server-updates.md), so that you can go back.

### What the daemon and the apps share

- **Share:** message types, error codes and recorded example sessions. Generate TypeScript with a tool such as [`ts-rs`](https://crates.io/crates/ts-rs).
- **Test both sides** against the same recordings.
- **Don't share logic through WebAssembly in version one.** **[Inference]** The client logic is small, and crossing that border on every event costs effort and time.

## 3. The wire

### Transport

| Option | Verdict |
| --- | --- |
| **WebSocket** | **Use it** for live events, commands and terminals. Works in Electron, phone web views and Rust |
| **HTTP** | **Use it** for snapshots, history pages, diffs, files and images. Gives compression, caching and cancelling for free |
| **gRPC or Connect** | Skip. Adds tooling, and browsers need a special form of it. **[Inference]** |
| **QUIC, HTTP/3 or WebTransport** | Skip for now. Safari [added WebTransport in 26.4](https://webkit.org/blog/17862/webkit-features-for-safari-26-4/), but Tailscale already runs over UDP. The gain is small on a direct link. **[Inference]** |
| **WebRTC** | Skip for version one |

**The desktop picture.** The [virtual desktops report](12-virtual-desktops.md#6-getting-the-picture-to-the-app) picks VNC, carried over a WebSocket and shown with noVNC. That fits this stack well: noVNC is a web library and [supports iOS and Android browsers](https://github.com/novnc/noVNC). Use a **second WebSocket** for it, so that a busy picture cannot delay chat or typing. Consider WebRTC only if relayed or mobile connections prove too poor.

### Connecting safely

**[Inference]** Let the daemon listen only on the machine itself, and publish it with [Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve). Serve supplies the HTTPS certificate and the user's identity.

- Add your own token for each device as well. Another program on the same machine could forge Serve's identity headers.
- Check the `Origin` header, so that a web page you visit cannot control the daemon.
- HTTPS certificates put [machine names in a public list](https://tailscale.com/docs/how-to/set-up-https-certificates). Rename any machine whose name is private.

### Messages

- **JSON for events and commands, raw bytes for terminals.** JSON is easy to inspect, and ACP already uses it. T3 Code's lesson is to count [decoded size, not only sent size](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/server/benchmarks/TransferBudgetReport.integration.ts), because phones must parse and store it.
- **Send only what is new.** Text goes as "append this at position N". Never send the whole message again.
- **Leave bodies out.** Send a tool call's title, state and size. Fetch its output when someone opens the row.
- **Group text for about 16 ms** before sending. Send the first piece of each reply immediately.
- **Compress HTTP, not the live socket.** The `ws` project warns that WebSocket compression [costs notable memory and speed](https://github.com/websockets/ws#websocket-compression), and the common Rust library [doesn't support it](https://github.com/snapview/tungstenite-rs).

### Resuming after a drop

This keeps the rules from the remote servers report:

1. Every event has a number. Every log has an ID.
2. The app stores the content, the last number and the log ID together.
3. On reconnect it sends the last number and gets only what it missed.
4. If the gap is large or the log ID changed, it gets a fresh snapshot.
5. Each command carries an ID made by the app, so sending it twice does nothing extra. The app never repeats a command by itself. It asks what happened first.

T3 Code's measurements show the value: resuming an idle thread takes [about 200 bytes, against 393 KB for a snapshot](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/server/benchmarks/TransferBudgetReport.integration.ts).

### Slow apps and several apps

- **Browser WebSockets cannot slow the sender.** Messages [pile up in memory](https://developer.mozilla.org/en-US/docs/Web/API/WebSocket). So the app confirms the last event it handled, and the daemon limits what it sends beyond that.
- **When an app falls behind,** the daemon drops its queue and sends a new snapshot. One slow phone must never delay an agent or another app.
- **For terminals,** skip to the current screen instead of replaying old output.
- **With several apps on one session,** the daemon decides the order. The first answer to a permission request wins. Drafts stay on each device.
- **For terminal size,** the app that typed last sets it. **[Inference]**

### Different versions

- The first message carries a major and minor version and a list of features.
- The same major version must work together. Apps ignore fields they don't know.
- The daemon supports the current and previous major version, because phone apps update at a different time.
- If they still don't match, show cached history and an **Update** button, not a blank screen.
- Keep recordings from older versions, and test against them on every build.

### Phones that sleep

**No connection survives sleep reliably, so don't try to keep one.**

- **iPhone.** A suspended app runs no code, and the system can take back its sockets. Apple's (old) advice is to [close in the background and reopen in the foreground](https://developer.apple.com/library/archive/technotes/tn2277/_index.html).
- **Silent updates are not dependable.** Apple does not guarantee them, and advises [no more than two or three per hour](https://developer.apple.com/documentation/usernotifications/pushing-background-updates-to-your-app).
- **Android** also [cuts network access in deep sleep](https://developer.android.com/training/monitoring-device-state/doze-standby) and directs apps to Google's push service.

So use a visible push when an agent needs you. When the app opens, show the cache at once, then resume by number. Treat the old socket as dead without waiting for a timeout.

Tailscale connections can [start through a relay and then become direct](https://tailscale.com/docs/reference/connection-types), so the first second after waking may be slower.

## 4. Speed as numbers

These targets are **[Inference]**, based on the sources in the "Why" column. Unless stated otherwise, each is the 95th percentile of at least 20 runs, on one fixed Mac and one fixed iPhone.

### What you will notice

| Action | Target | Why | How to measure |
| --- | --- | --- | --- |
| **Cold start** | Window in 500 ms. Cached session readable in 1 s | [One second](https://www.nngroup.com/articles/response-times-3-important-limits/) keeps your train of thought | Process start to a mark set after the first painted message |
| **Switch session** | Cached: 100 ms. Not cached, direct link: 300 ms | [0.1 seconds](https://www.nngroup.com/articles/response-times-3-important-limits/) feels immediate | Click to first paint of the right content |
| **Key to screen** | 33 ms in the app, while two sessions stream | People notice mouse delay from [about 60 ms](https://imis.uni-luebeck.de/en/node/7124). Keyboard and display use part of that | Key event to next paint. Check with a high-speed phone video a few times a year |
| **Remote terminal key** | 33 ms plus the network round trip | You cannot remove the network | Key event to painted echo, minus measured round trip |
| **First token** | 33 ms after it reaches the app | Two frames at 60 Hz. The model's own delay is far larger | Socket event to paint |
| **10,000-line diff** | Readable in 200 ms. Visible lines coloured in 500 ms. No freeze over 50 ms | Plain text first feels fast. Colour can follow | Click to paint, plus the longest main-thread task |
| **Scroll 50,000 events** | 99% of frames on time. No blank area for over 100 ms | Missed frames show as stutter | Scripted scroll with frame times, at the display's own rate |
| **After sleep** | Cache on screen in 100 ms. Live in 1 s direct, 3 s relayed | Opening the phone to approve something is the main phone task | App in foreground to "live" state. Test 1 minute, 1 hour and overnight |

On typing, a [study with 31 people](https://epub.uni-regensburg.de/55007/1/text-input-latency.pdf) compared 20 ms and 200 ms of delay. Copying was not slower, but correcting text was, and frustration rose. It did not test the values in between, so the exact limit for typing is unknown.

### What you will notice only when it goes wrong

| Measure | Target | Why | How to measure |
| --- | --- | --- | --- |
| **Desktop memory** | 400 MB idle, 600 MB with 20 sessions | Below the 708 MB reported for OpenCode's Electron app, which was counted in a different way, so this is only a rough guide | macOS memory footprint of all app processes, after 10 minutes |
| **Daemon memory** | 50 MB idle, 150 MB with 20 sessions | Leaves small servers to the agents. I found no comparable measurement | Footprint on macOS and private memory on Linux, without agents |
| **Idle drawing** | No frames when nothing changes. Under 1% CPU | Battery and heat | Frame count over 60 seconds |
| **Growth** | Under 10% after 8 hours of replay | Leaks hide in long sessions | Replay a recorded day at high speed |

"20 sessions" means 20 known to the app, four of them streaming and one on screen.

### What you won't notice

Don't spend time on these without a measurement that says otherwise. **[Inference]**

- JSON or a binary format for small events.
- Rust or TypeScript in the daemon, once a request takes a few milliseconds.
- WebSocket or QUIC on a direct link.
- Download size, for an app only you install.
- Benchmarks of a toolkit drawing thousands of boxes.

### Failing the build

Wall-clock times vary on shared build machines, while [counts are much steadier](https://pythonspeed.com/articles/consistent-benchmarking-in-ci). So use two kinds of check.

**On every build, fail on counts:**

| Check | Starting limit |
| --- | --- |
| Data to resume an idle session | 1 KB |
| Data to open a long finished session, decoded | 100 KB |
| Rows in the page during a 50,000-event session | 150 |
| Screen updates per frame while streaming | 1 |
| Earlier messages redrawn when text is added | 0 |
| JavaScript loaded at start | Set from the prototype, plus 10% |
| Daemon binary size | Set from the prototype, plus 10% |

T3 Code does this already. It has limits on transfer size, and a [check that fails when more than 24 code files load at start](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/scripts/verify-eager-chunks.ts).

**On one Mac you own, fail on time.** Run old and new versions alternately, at least 20 times each. Fail if the new one breaks a target, or is more than 10% slower in two separate runs. Run it before each release and each night.

Keep all limits in one file, `bench/budgets.json`, so that raising one is a visible change.

## 5. Techniques that give the most

In order of expected value for this app. The order is **[Inference]**.

1. **Keep bulky content out of the live stream.** T3 Code's own guide says to [keep command, tool and file bodies out of snapshots](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/internals/16_performance-regressions.md), and that an event for every chunk stalls every thread.
2. **Show the local cache first, then sync.** Store the session list, recent messages, scroll position and drafts on the device. This makes start, switching and waking feel fast whatever the network does.
3. **Draw at most once per frame.** Collect incoming events and apply them together. Keep streaming text outside React's general state, so that one new word updates one block.
4. **Draw only visible rows.** Remember measured heights, and keep the reading position steady when older rows load above. Add your own search, because the browser's search cannot find rows that aren't drawn.
5. **Split streaming Markdown into blocks.** Finished blocks never change. Only the last one is read again, [as T3 Code does](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/ChatMarkdown.tsx). Colour code after its block closes.
6. **Move heavy work off the main thread.** Parse diffs and colour code in workers. The [`@pierre/diffs`](https://www.npmjs.com/package/@pierre/diffs) library (Apache-2.0) supports this, and T3 Code runs it with [two to six workers](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/DiffWorkerPoolProvider.tsx).
7. **Load history in pages, limited by size as well as count.** One tool result can be larger than a thousand messages.
8. **Treat terminals as pictures, not page elements.** Use Ghostty's terminal core or xterm.js, drawing to a canvas. Stop drawing hidden terminals. Release each one on closing, because [its memory cannot shrink](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/terminal-ghostty/src/README.md).
9. **Avoid endless animations.** Use a still icon and a timer that changes once a second. If something must move, animate it in a few steps, and stop it when the window is hidden.
10. **Load rare screens later.** Usage, the server map, terminals and the diff view should not delay the first window.

**Accessibility needs care with technique 4.** Announce new messages in a live region at block level, not word by word. Test with VoiceOver, since rows that aren't drawn don't exist for a screen reader.

## 6. Risks

| Risk | How serious | What to do |
| --- | --- | --- |
| **Electron memory grows with each feature** | High | One window, visible rows only, and the memory check |
| **Phone web view feels second-rate** | High | Test keyboard, scrolling and long text on a real iPhone in the prototype |
| **60 fps limit in iPhone web views** | Medium | Accept it, or build a native phone app later on the same wire |
| **Two web engines:** Chromium on desktop, WebKit on iPhone | Medium | Run interface tests in both |
| **Two languages** | Medium | Generated types and shared recordings |
| **Phone background limits** | Certain | Visible push, and fast resume |
| **WebKitGTK problems on Linux** | Avoided | Electron brings its own engine |
| **Electron security updates** | Medium | Update with each supported version. Never show agent-made HTML with app permissions |
| **Rune or another toolkit overtakes this choice** | Low | Keep logic in the daemon and the client core |

### Signing and updates

- **macOS.** Apps need [signing and notarisation](https://www.electronjs.org/docs/latest/tutorial/code-signing), and a paid Apple developer account. Electron's updater [works only with a signed app](https://www.electronjs.org/docs/latest/api/auto-updater).
- **Windows.** Azure's signing service costs [$9.99 a month](https://azure.microsoft.com/en-us/pricing/details/artifact-signing/). It is unclear whether individuals can join now. For one user, start unsigned and accept the warning.
- **Linux.** Electron [has no built-in updater](https://www.electronjs.org/docs/latest/api/auto-updater). Start with a manual download.
- **iPhone.** With a free account, an app [stops working after 7 days](https://developer.apple.com/support/compare-memberships/). A paid account is a practical need.
- **No-account phone option.** A web app on the Home Screen can [receive push without an Apple developer membership](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/). It suits the prototype. It is weaker as the final app, because it belongs to one web address, while your daemons have many.
- **Channels.** Use two: `stable` and `next`. The daemon must accept the previous app version, so the update order never matters.

## 7. Verdict

### The stack

| Layer | Choice |
| --- | --- |
| Daemon | Rust with `tokio`, `axum`, the official ACP and MCP libraries, `rusqlite` and `portable-pty` |
| Interface | TypeScript, React, a virtual list, `@pierre/diffs`, a Ghostty or xterm.js terminal, React Flow and noVNC |
| Desktop shell | Electron. Windows, menus, updates, notifications and key storage only |
| Phone shell | Capacitor. Push, key storage and sharing |
| Local cache | IndexedDB, behind a small interface so that it can be replaced |

React is there because [`@pierre/diffs`](https://www.npmjs.com/package/@pierre/diffs) and [React Flow](https://www.npmjs.com/package/@xyflow/react) need it, not for speed.

### Runner-up: Rust on Rune

**For it**

- Low memory and fast start, with [detailed measurements in the open](https://github.com/anomalyco/rune).
- [OpenCode's desktop app](https://github.com/anomalyco/opencode/tree/dev/packages/desktop) is MIT-licensed and has the same parts: chat, diffs and terminals.
- One language for the daemon and the app.

**Against it today**

- It calls itself [pre-release, has no versions, and takes no outside changes](https://github.com/anomalyco/rune).
- Users of the NVDA and JAWS screen readers [cannot read replies](https://github.com/anomalyco/opencode/issues/72299).
- With some Intel graphics on Windows, memory [grew to 9.1 GB](https://github.com/anomalyco/opencode/issues/72893).
- I found phone examples, but no published phone app.

**What would change the choice**

| If this happens | Then |
| --- | --- |
| The prototype misses typing, scrolling or memory targets after the known fixes | Build the same test on Rune and compare |
| Rune gets numbered releases, fixes both bugs, and ships a real phone app | Reconsider Rune for everything |
| You decide a Mac is enough on the desktop | SwiftUI and AppKit for Mac and iPhone |
| Only the phone feels wrong | Keep the desktop, and write a native phone app on the same wire |
| Tauri's bundled Chromium becomes stable | Consider replacing Electron's shell |

### Repository layout

```text
crates/
  protocol/      message types; generates TypeScript
  store/         SQLite, event log, usage ledger
  agents/        ACP client and agent processes
  terminal/      terminals
  git/           worktrees and diffs
  gateway/       MCP gateway
  daemon/        joins the parts; HTTP and WebSocket; install and update commands
packages/
  protocol/      generated TypeScript, never edited by hand
  client-core/   connection, resume, cache, session state; no React
  ui/            screens for desktop and phone
apps/
  desktop/       Electron shell
  phone/         Capacitor shell
fixtures/        recorded sessions, used by Rust and TypeScript tests
bench/           budgets.json and speed tests
```

### Leave out of version one

- Windows daemon, and polished Windows and Linux apps. Still build the desktop app for them now and then, to catch problems early.
- WebRTC, QUIC and WebTransport.
- Several windows, plugins and themes.
- Editing while offline. Cached reading is enough.
- App stores and your own relay.
- A separate supervisor that keeps agents alive during daemon updates.
- Live Activities and widgets.

### First prototype

**The question:** can this stack stay fast with your worst session, on a Mac and an iPhone?

**Build only this**

1. A Rust daemon that saves and replays a made-up 50,000-event session, runs one real ACP agent and opens real terminals.
2. An Electron window with the session list, chat, composer, one 10,000-line diff and four terminals.
3. The same page on an iPhone over Tailscale.
4. The measuring script.

Use plain styling. Leave out settings, Git actions, the gateway and the server map.

**The test:** two sessions stream at 200 updates a second in total, one terminal prints constantly, and you type and scroll.

| Measure | Pass | Fail |
| --- | --- | --- |
| Key to screen, 95th percentile | 33 ms or less | Over 50 ms |
| Frames on time, scrolling on the Mac | 99% | Under 97% |
| Frames on time, scrolling on the iPhone at 60 Hz | 98% | Under 95% |
| Switch between cached sessions | 100 ms or less | Over 200 ms |
| 10,000-line diff readable | 200 ms or less | Over 500 ms |
| Cold start to cached session | 1 s or less | Over 2 s |
| Desktop memory, 20 sessions | 600 MB or less | Over 800 MB |
| Daemon memory, 20 sessions | 150 MB or less | Over 300 MB |
| iPhone live after 1 hour asleep, direct link | 1 s or less | Over 3 s |
| Lost or repeated events after 100 forced drops | 0 | Any |

- **All pass:** keep the stack and start the app.
- **In between:** apply the techniques in [section 5](#5-techniques-that-give-the-most), then measure again.
- **Any fail after that on the Mac:** build the same chat test on Rune. Switch only if it passes where Electron failed, and if typing with accents and VoiceOver both work.
- **Fail only on the iPhone:** keep the desktop stack and plan a native phone app.

Also check by hand: typing accents and Japanese in the composer, selecting text across messages, and reading a reply with VoiceOver.

## What I could not verify

**Speed**

- No fair test compares Electron, Rune and GPUI on typing, scrolling or streaming. This is the largest gap, and the reason for the prototype.
- OpenCode's "up to 100x" claim, and why it left Electron.
- Memory of an idle Rust daemon like this one. The 50 MB target is a guess.
- How long Tailscale takes to become direct after an iPhone wakes.
- Electron drawing at 120 Hz. I found no limit, but did not confirm it.
- Zed's typing-speed claims against VS Code. No method is given.

**Phones**

- How a long chat behaves in a Capacitor app on a real iPhone.
- Rune and GPUI on real phones.
- Push from your own daemon straight to Apple, without a relay. Apple's documentation describes a [provider server that signs its own tokens](https://developer.apple.com/documentation/usernotifications/establishing-a-token-based-connection-to-apns). I did not check the limits, or how to store that key safely on several machines.
- Whether a free Apple account allows push.

**Platforms**

- Whether an individual can use Azure signing today. Reports conflict.
- Whether Tailscale Serve adds delay to WebSockets. T3 Code offers it as an option, but I found no figures.
- Accessibility of Flutter and Compose on desktop.
- React Native's exact version gap on desktop. I compared release lists only.

**Weak sources**

- The Codex figures come from user reports, not from OpenAI.
- The OpenCode memory comparison is one run by one person.
- Repository stars and issue counts. GitHub's request limit stopped me.

## Sources and versions

| Repository | Commit read | Licence |
| --- | --- | --- |
| [pingdotgg/t3code](https://github.com/pingdotgg/t3code/tree/67949218eaacc114109c912010a1f775cc15f9b1) | `67949218` | MIT |
| [anomalyco/rune](https://github.com/anomalyco/rune/tree/321936446ea67cecde42d8abc91b1cb98cd4ef91) | `32193644` | MIT |
| [zed-industries/gpui](https://github.com/zed-industries/gpui/tree/17109f07a5a7f75b484de73404341b40497c957a) | `17109f07` | Apache-2.0 |
| [anomalyco/opencode](https://github.com/anomalyco/opencode/tree/4c94cd887ef1ecc8aefb033152cae7a7bb0dc7d5) | `4c94cd88` | MIT |

Versions on 31 December 2026: Electron 45.8.3, Tauri 3.0.0-alpha.7 (version 2 is stable), Flutter 3.50.4, Compose Multiplatform 1.13.1, Capacitor 9.2.1, React Native for macOS 0.83.2 and for Windows 0.85.5, Slint 1.19.1, egui 0.38.1, Iced 0.14.0, Dioxus 0.7.12, ACP Rust library 5.10.0, ACP TypeScript library 2.16.1, Bun 1.5.
