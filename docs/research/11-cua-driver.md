# Cua Driver as the computer-use layer

Research date: 31 December 2026. I read source, docs, releases and issues. I installed and ran nothing.

- **[Vendor]** marks a claim I could not check in the source.
- **[Inference]** marks my own conclusion.
- Section 10 lists what I could not verify.

## Summary

**Verdict: use Cua Driver, but behind our own small interface. Start with macOS. Do not make it the only tool for every machine and every job.**

The belief "Cua Driver is the best option" is partly right. It is the strongest single candidate I found for controlling native apps from any agent. It is MIT licensed, needs no account, works with any MCP client, and publishes unusually honest test results. No independent comparison shows that it is more reliable than Peekaboo on macOS or `computer-use-linux` on Linux.

| Where | Use it? | Why |
| --- | --- | --- |
| **This Mac** | Yes | Best-covered platform. Background control works for most actions |
| **Mac mini** | Yes, after a test | Needs a logged-in, unlocked session and one-time approval clicks. No monitor: unproven |
| **Ubuntu server without a desktop** | Not on its own | It needs a display session. It can run *inside* a virtual desktop |
| **Browser-only work, any machine** | No, use a browser tool | agent-browser and Playwright MCP run headless on a server and need no macOS permissions |

**What could break the choice:**

1. **Speed of change.** 344 stable releases since 13 May 2026, about 1.5 a day. Tools are renamed and removed between versions. Pin one version.
2. **The default tools do not fit Allow / Ask / Block.** Default MCP has three tools. One of them, `computer`, both looks and clicks. Start it with `--legacy-mcp` to get separate tools.
3. **An agent with a shell can go around our gateway** by calling `cua-driver` directly.
4. **The installer connects itself to Claude Code, Codex, Cursor and Droid.** That also goes around the gateway. Install with `--no-connect`.
5. **"Background" is not perfect.** Open bugs report lost keystrokes, undone app switches and reordered windows on macOS.
6. **A locked Mac stops almost everything.**

**First test:** run two agents through the gateway against background apps on this Mac while you type in another app. Then repeat on the Mac mini after a reboot, with nobody at the screen. Section 9 has pass and fail limits.

## 1. What it is

Cua Driver is a Rust program that lets an agent see and operate apps on the desktop where it runs. It is a CLI, a stdio MCP server, a background daemon and an SDK. It never calls a model ([connect guide](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/cua-driver/guides/connect-your-agent.mdx)).

### Versions read

| Item | Version |
| --- | --- |
| [trycua/cua](https://github.com/trycua/cua) `main` | `625a883d` (31 December 2026) |
| [Latest release](https://github.com/trycua/cua/releases/tag/cua-driver-rs-v0.91.0) | 0.91.0, 31 December 2026, commit `cb5bef92` |

I read docs and source on `main`, which can be slightly ahead of 0.91.0.

### How it differs from the other Cua parts

| Part | What it is | Licence | Do we ship it? |
| --- | --- | --- | --- |
| **Cua Driver** | Controls the desktop it runs on | MIT | Yes |
| `cua-perception` | Optional add-on that finds text and icons in a screenshot | Icon detector is **AGPL-3.0-only** | No |
| Cua SDK and `cua` CLI | Creates and controls sandboxes and VMs | MIT | No |
| Lume | macOS and Linux VMs on Apple silicon | MIT | Not here |
| `cua-spacesd` | Service inside a sandbox | FSL-1.1-MIT, source-available | No |
| Cua Spaces | Desktop app for running full desktops. Now in maintenance mode | FSL-1.1-MIT | No |
| Cua Cloud | Paid, dedicated macOS machines | Service | No |
| `cua-core` (Python) | Older package, deprecated | MIT | No |

There is no agent layer in the current SDK; you bring your own ([README](https://github.com/trycua/cua/blob/625a883d/README.md)). Licences come from [LICENSING.md](https://github.com/trycua/cua/blob/625a883d/legal/LICENSING.md). The Driver also has [third-party notices](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/THIRD_PARTY_NOTICES.md) that must travel with it if we redistribute it.

### Maturity

- The repository has about 37,500 stars and 909 open issues and pull requests, across all Cua products.
- 178 open issues have "cua-driver" in the title. 479 are closed.
- Commits to the driver folder rose to about 800 in December 2026.
- GitHub labels every release "Pre-release". The notes say this is only to manage the repository's "Latest" label, and that plain versions are stable.
- The same notes call the Linux builds "**preview builds**", while the docs call Linux "supported with limits".
- 0.88.0 shipped with several commands missing. 0.88.1 restored them ([operate guide](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/cua-driver/guides/operate.mdx)).
- The same guide lists breaking changes: `verify_state`, `run_script` and `get_guide` were removed, `element_index` was replaced by `element_token`, HTTP MCP was dropped, and clients from before 0.79 cannot connect to newer daemons.

### Open issues that matter to us

| Issue | Effect |
| --- | --- |
| [#9642](https://github.com/trycua/cua/issues/9642) | The daemon crashes on background clicks on macOS 14.x, reported up to 0.88.2. The suspected line is still in `main`, and two fixes are unmerged. All reports I read are on macOS 14. This Mac runs 26 |
| [#9192](https://github.com/trycua/cua/issues/9192) | The driver can undo an app switch you just made, so your typing lands in the wrong window (macOS 27.2.1) |
| [#4277](https://github.com/trycua/cua/issues/4277) | A background click made the active app inactive for about 250 ms and lost keystrokes. Old report. A maintainer asked for a retest |
| [#10861](https://github.com/trycua/cua/issues/10861) | Opening a menu in the background leaves the target window above windows that covered it |
| [#9518](https://github.com/trycua/cua/issues/9518) | macOS can quit the daemon under memory pressure. The setting that allows this is still in `Info.plist` |
| [#10449](https://github.com/trycua/cua/issues/10449) | Listing windows takes seconds under full CPU load with the documented LaunchAgent. **[Inference]** Likely on a machine that builds code |
| [#1745](https://github.com/trycua/cua/issues/1745) | Working on a locked Mac is requested, not delivered |

### Telemetry, account and cloud

- **No account or cloud service is needed.** The driver opens no network port. Its socket accepts only the same OS user.
- **Telemetry is on by default.** It sends events to PostHog's EU endpoint, at most 10 a day. The docs say it never includes prompts, arguments, typed text, screenshots, app names or paths **[Vendor]**. The endpoint is in [telemetry.rs](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/crates/cua-driver/src/telemetry.rs).
- **Switch it off** with `cua-driver telemetry disable`. The environment variables `DO_NOT_TRACK=1`, `CUA_TELEMETRY=0` and `CUA_DRIVER_RS_TELEMETRY_ENABLED=false` also work. Set one before installing, and in the LaunchAgent.

## 2. Platforms

The project keeps a [test ledger](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/docs/action-support.md). An action counts as "delivered" only when a test app confirms the change. A safe, exact refusal also passes. So "116 of 116 passed" does not mean 116 working actions.

| Platform | State | Evidence and limits |
| --- | --- | --- |
| **macOS 14+** | Supported | 145 rows: 138 delivered and 6 refused, plus one re-run alone. The bundle's minimum is 13.0, but the docs say 14 |
| **Windows 10, 11, Server** | Supported | 122 rows: 99 delivered, 23 refused. Needs a signed-in desktop |
| **Linux X11** | Supported with limits | 116 rows: 75 delivered, 41 refused, on a virtual display. Many background actions refuse |
| **Sway, niri** | Supported with limits | No raw background input |
| **GNOME (Wayland)** | Supported with limits | 136 rows: 90 delivered, 46 refused. Needs a helper extension and one new login |
| **KDE, Hyprland** | Experimental | Optional helpers or plugin |
| **Linux with no display session** | **Does not work** | It needs X11 or a compositor, and an accessibility bus |

**Headless Linux.** The driver does not create a desktop on a normal server. It works in a virtual one: its X11 tests use Xvfb with Openbox, and 154 of 154 outcomes passed on a VNC desktop (115 delivered, 39 refused). It must run as the desktop user and reach that session's D-Bus ([Linux guide](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/Skills/cua-driver/LINUX.md)). On a virtual machine without a GPU, WebKit apps [did not open at all](https://github.com/trycua/cua/issues/3088). Which virtual desktop to use is covered by the other report.

**Requested, not shipped:** control of a locked desktop, virtual displays on Windows, an autostart command on macOS and Linux, and a signed updater. No dates are given.

## 3. How agents call it

| Route | Use for us |
| --- | --- |
| **MCP over stdio**, `cua-driver mcp` | **Yes**, behind the gateway |
| CLI, `cua-driver call <tool>` | Our own health checks |
| Skill | Optional. The same text is available as MCP resources |
| SDK (Rust, Python, TypeScript) | Possible later |

**Any MCP client works in principle.** The server speaks MCP `2026-07-28` and the older `2025-06-18` ([protocol doc](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/docs/mcp-protocol-and-skills.md)). The project tested Codex and Claude Code.

**ACP.** I found no mention of ACP in the driver's own docs. **[Inference]** It should work, because every ACP agent must accept stdio servers and this is a plain one. The driver has no HTTP, but our gateway turns it into HTTP or a stdio bridge anyway.

### Default tools: three

| Tool | Main inputs | Returns |
| --- | --- | --- |
| `apps` | `select`, `launch`, `focus` | Apps, windows, default apps |
| `computer` | `view`, up to 12 `actions`, `query`, `format`, `max_width`, `wait_for` | Screenshot, numbered controls, a single-use `view` number |
| `browser` | `pid` or `app`, up to 20 `steps`, `query`, `image` | Tabs, page text, changes |

This is compact, but `computer` with `{}` only looks, and with `actions` it clicks and types. A rule by tool name cannot tell these apart. The `apps` and `computer` definitions carry no read-only label ([apps.rs](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/crates/cua-driver-live/src/apps.rs), [program.rs](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/crates/cua-driver-live/src/program.rs)).

### Full tools: `--legacy-mcp`

These are the ones we need, from the [full reference](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/cua-driver/reference/mcp-tools/index.mdx):

| Tool | Main inputs | Returns | Suggested rule |
| --- | --- | --- | --- |
| `list_apps`, `list_windows` | `pid` or `app` | Names, process IDs, window IDs, bounds | Allow |
| `get_window_state` | `pid`, `window_id`, `query`, `since`, `max_elements`, `include_screenshot` | Text tree, `snapshot_id`, optional image | Ask once per app |
| `get_desktop_state` | `display_id`, `region`, `max_image_dimension` | Full-screen image | Ask |
| `launch_app` | `bundle_id`, `name`, `urls` | Process ID, windows | Ask |
| `click` | `element_token`, or `x`,`y`; `button`, `count`, `delivery_mode` | Action result | Ask once per app |
| `type_text`, `press_key`, `set_value` | Target, `text`, `key` or value | Action result | Ask once per app |
| `scroll`, `drag`, `hover`, `invoke_menu` | Target and points, or menu path | Action result | Ask once per app |
| `run_steps` | Up to 64 actions in one call | Results and changes | **Block, or check every step** |
| `clipboard_read`, `clipboard_write` | Text, image or file | Clipboard content | Ask |
| `browser_cdp`, `browser_prepare` | A browser debugging command | Its result | Block at first |
| `kill_app`, `bring_to_front`, `set_config` | Process ID or setting | Status | Block |

- **Element handle:** `<snapshot_id>:N`, for example `s0000002a:14`. A new read of the window cancels the old handles.
- **Action result:** `effect` is `confirmed`, `partial`, `unverifiable`, `suspected_noop` or `refused`. Refusals carry a stable code and often a hint ([contract](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/docs/action-result-contract.md)).
- **`run_steps` is a hole.** If `click` is Ask but `run_steps` is Allow, the agent can click freely.

**Slow approvals break handles.** A session ends after five idle minutes, and its handles stop working. Our approval inbox can wait for hours. **[Inference]** Ask once per app and session, not once per click, and tell the agent to look again after a wait.

### Does the model need vision?

Not always. The accessibility tree is enough for normal apps with labelled controls. `--text-only` removes all images for models that reject them. Vision is needed for canvas apps, games, badly labelled apps and any check of how something looks. The perception add-on is the alternative, but it is AGPL and marked "frozen: no new work".

### Size of results

| Item | Size | Basis |
| --- | --- | --- |
| Full window tree | About 42,000 characters, roughly 10,000 tokens | Characters from the [skill](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/Skills/cua-driver/SKILL.md). Tokens are my estimate at 4 characters each |
| Targeted read with `query` | About 2,000 characters, roughly 500 tokens | Same |
| Large window | "Tens of thousands of tokens" | [Gemini guide](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/cua-driver/guides/gemini.mdx) |
| Screenshot on macOS, long edge 1,366 by default | About 1,370 tokens at 1366x768 for Claude | [Claude formula](https://platform.claude.com/docs/en/build-with-claude/vision): one token per 28x28 block |
| 25 tool definitions in the contract file | 24,753 characters, roughly 6,000 tokens | I measured the [manifest](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/contract/manifest.json). The live list is longer |

Reads stop at 250 elements by default. The vendor advises offering about a dozen tools, not all of them. The gateway should do that filtering.

## 4. How it controls apps

It uses both methods, in this order ([how it works](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/cua-driver/concepts/how-cua-driver-works.mdx)):

1. **Accessibility action** on an element, in the background.
2. **Synthetic mouse or key event** sent to one window, in the background.
3. **Browser debugging commands** for Chromium and Electron pages.
4. **Foreground:** raise the window, act, then put the previous app back. Only on request.

**On macOS, step 2 uses private Apple functions** in SkyLight, loaded at run time ([skylight.rs](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/crates/platform-macos/src/input/skylight.rs)). A macOS update can break them. The crash in #9642 is in this code.

| Question | Answer |
| --- | --- |
| **Real background work?** | Mostly on macOS. The project's Electron, Tauri and web-view tests delivered clicks, typing, keys and drag without moving the pointer or taking focus. The docs warn that a pixel right-click on a Chrome page becomes a left-click. The open bugs above are the exceptions |
| **Menus on macOS** | They raise the window. The driver refuses most of them when the window is covered, or waits until you are idle |
| **Several agents at once** | Separate sessions and cursors, but one shared screen and keyboard. Input runs one action at a time. The guide says to keep one controller per desktop |
| **Several windows** | Yes, each call names an exact window |
| **Several displays** | Yes, by `display_id`. macOS can also create a virtual `agent_display` to park windows off your screen |
| **Other Spaces on macOS** | AppKit windows work. SwiftUI windows lose their tree |
| **Browsers** | Chrome and Edge through the debugging route. Safari and Firefox only through accessibility and pixels |
| **Logged-in Chrome profile** | Blocked until a person grants it |
| **Electron** | Good on macOS, except background scroll. On X11 and Windows most background keys refuse |
| **Games and canvas apps** | Foreground only. Background clicks can silently do nothing |
| **Text** | Works. A line break can be sent as Return and submit a form. Unicode has gaps on some Linux compositors |
| **Clipboard** | Reads and writes the real system clipboard. It is shared with you |
| **Drag** | Works in the background, except native drag-and-drop such as reordering a list |

On Linux, separate `cua-driver mcp` processes each own a runtime. **[Inference]** For several agents on one display, run one `cua-driver serve` and connect each agent with `--socket`.

## 5. macOS permissions

**Which program gets them:** `CuaDriver.app` (`com.trycua.driver`), not our daemon, the agent or the terminal. `cua-driver mcp` passes calls to that app's daemon. This suits us: our daemon needs no screen permissions, and updating our app does not disturb them.

| Situation | What happens |
| --- | --- |
| **LaunchAgent** | Documented, but you write the file yourself. It must load in the desktop login session |
| **Updates** | Approvals survive signed updates, because they depend on the app ID and developer team. A self-built copy must ask again |
| **First setup** | A person must turn on Accessibility and Screen Recording. macOS 15+ adds a one-time screen capture alert, and saving through scripting can ask for Automation |
| **macOS 27.3+** | Apple replaced the simple switch. You add apps under **System & App Protection Override** and choose "Ask First" or "At Any Time" for each ([Apple](https://support.apple.com/en-us/149699), [macOS guide](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/Skills/cua-driver/MACOS.md)). Unattended use needs "At Any Time" |
| **Locked screen** | Reads and actions refuse with `screen_locked`. One narrow exception, `locked_input`, sends unverified keys to an app's only visible window |
| **Idle Mac** | The driver keeps the display awake for 10 minutes after the last call. It cannot unlock the Mac |
| **After a reboot** | Nothing works until the user logs in, because the daemon belongs to the login session |
| **No monitor** | **Not documented and not tested by me.** Whole-screen capture needs an active display. `agent_display` may help, but it uses private Apple classes and ends with its session |
| **Nobody can click** | Company device management can pre-approve Accessibility, but not Screen Recording. Otherwise use Screen Sharing once and approve by hand |

**For the Mac mini [Inference]:**

1. Connect once with Screen Sharing over Tailscale.
2. Approve the permissions.
3. Keep the user logged in, with the screen unlocked, or accept that computer use is unavailable.

Leaving a Mac unlocked, or logging in automatically, weakens its physical security. That is your decision, and the app must show it plainly. The driver's docs also describe letting an agent approve these prompts through screen sharing. I would not allow that.

### Installing it safely

- Pin with `CUA_DRIVER_RS_VERSION`.
- Use `--no-connect --no-skills --no-permissions`, and show the permission step in our own UI.
- Releases publish checksums and Sigstore signatures. Use `--require-signature`, which needs `cosign`.
- Do not let agents run `cua-driver update`.

These options are documented in the [installer script](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/scripts/_install-rust.sh).

### Limits of the gateway

The gateway controls only calls that pass through it. An agent with a shell runs as the same OS user, so it can call `cua-driver call click ...`. The driver's docs say same-user code is outside its protection.

Add a second layer: a driver policy file (`CUA_DRIVER_POLICY_FILE`) or "bounded" mode with a list of allowed apps. It covers both CLI and MCP calls, but can only allow or deny, not ask. **[Inference]** A determined agent could still restart the daemon with other settings, so treat this as protection against mistakes, not attacks.

The policy can also hide password managers from screenshots and input (`excluded_apps`). It then refuses recording and whole-desktop input.

## 6. Recording and replay

| Feature | State |
| --- | --- |
| Action log | Yes. Per action: arguments, result, accessibility state, and pictures before and after |
| Video | Optional. macOS 15+ is built in. Linux and Windows need `ffmpeg` |
| Edited demo video | Yes, `cua-driver recording render`. Needs `ffmpeg` |
| Replay | No replay tool in the current tool list |
| Live view | I found no documented way for another app to show one |

One recorder runs per daemon, so two agents cannot record separately at the same time. Recordings hold typed text and screenshots, so treat them as secrets ([recording guide](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/Skills/cua-driver/RECORDING.md)).

## 7. Alternatives

Metadata was read on 31 December 2026. I read documentation for these tools, not their source.

| Tool | Platforms | Licence | Any agent? | Background control | Headless Linux |
| --- | --- | --- | --- | --- | --- |
| **Cua Driver** 0.91.0 | macOS, Windows, Linux | MIT | Yes, MCP and CLI | Strong on macOS, partial elsewhere | Only inside a virtual desktop |
| **[Peekaboo](https://github.com/openclaw/Peekaboo)** 4.11.1, 5.7k stars | macOS 15+ | MIT | Yes, MCP and CLI | Yes, background by default for targeted input | No |
| **[Open Computer Use](https://github.com/iFurySt/open-computer-use)** 1.1.7, 3.4k stars | macOS 14+, Windows, Linux | MIT | Yes, MCP and CLI | Describes itself as non-intrusive. Claims locked-Mac use | Not stated |
| **[computer-use-linux](https://github.com/agent-sh/computer-use-linux)** 0.7.81, 1.2k stars | Linux | MIT | Yes, MCP and CLI | Yes, varies by compositor | Needs a desktop. A [sister project](https://github.com/agent-sh/agent-workspace-linux) provides a hidden one |
| **[macOS-MCP](https://github.com/CursorTouch/MacOS-MCP)** 0.5.1, 279 stars | macOS 12+ | MIT | Yes, MCP | Not claimed in what I read | No |
| **[Claude Code computer use](https://code.claude.com/docs/en/computer-use)** | macOS in the CLI. macOS and Windows in Desktop | Proprietary | **No.** Claude only, on a paid plan | Yes, on macOS 15+ | No |
| **[Anthropic computer-use tool](https://platform.claude.com/docs/en/agents-and-tools/tool-use/computer-use-tool)** | Any, because you write the control code | API feature | No, Claude API only | Depends on your code | Yes, the sample uses Xvfb |
| **[Codex / ChatGPT computer use](https://learn.chatgpt.com/docs/computer-use)** | macOS, Windows | Proprietary | No | Yes on macOS. Foreground on Windows. Has locked-Mac use | Not mentioned |
| **[Playwright MCP](https://github.com/microsoft/playwright-mcp)** 0.0.88 | Browser only, all systems | Apache-2.0 | Yes, MCP | Yes | **Yes** |
| **[agent-browser](https://github.com/vercel-labs/agent-browser)** 0.45.1 | Browser, plus Electron apps | Apache-2.0 | Yes, CLI and MCP | Yes | **Yes** |

**What this means:**

- **Built-in computer use cannot be the shared layer.** Claude Code's version is off in non-interactive mode, needs a claude.ai login, and allows one session at a time. **[Inference]** It will therefore not be available to a Claude agent that our daemon runs over ACP. The Codex page describes only the desktop app.
- **Peekaboo is the real macOS rival.** Its background-only default for agents is stricter, and it changes more slowly. It covers one platform and also depends on correct macOS approvals.
- **`computer-use-linux` is the fallback for Linux.** It is younger and also releases almost daily.
- **For web work, a browser tool is simpler.** It is more precise and needs no screen permissions. The driver also refuses its debugging route for Safari and Firefox.

Cua publishes a benchmark method that covers background work, but [no results yet](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver-bench/README.md). Nobody can currently show by numbers that it is "the best".

## 8. Recommendation

**Wrap it.** Each daemon starts one pinned Cua Driver and exposes our tools through the gateway. Agents never see Cua's tool names.

```text
Agent (ACP) -> our gateway (rules, approvals, log)
                 |- desktop_* -> driver adapter -> cua-driver mcp --legacy-mcp --socket <path>
                 `- browser_* -> agent-browser or Playwright MCP
```

Open one driver connection per agent session. That keeps element handles, cursors and clean-up separate.

### Minimum interface

| Our tool | Inputs | Returns | Default rule |
| --- | --- | --- | --- |
| `desktop_status` | None | Ready, or the reason: no permission, locked, no display | Allow |
| `desktop_windows` | `app?` | App, window ID, title | Allow |
| `desktop_open` | `app` or `url` | Window ID | Ask |
| `desktop_look` | `window`, `query?`, `image?` | `snapshot`, rows with `ref`, role, name and value, optional image | Ask once per app |
| `desktop_act` | `window`, `snapshot`, `ref` or `x`,`y`, `action` (click, double, right, scroll, drag, menu) | `done`, `unknown` or `refused`, plus a hint | Ask once per app |
| `desktop_type` | `window`, `snapshot`, `ref?`, `text` or `keys` | Same | Ask once per app |
| `desktop_take_over` | `window`, reason | Permission to use the foreground for a short time | **Always ask** |

Rules for the adapter:

- Keep the result to three states. Never report `unverifiable` as success.
- Pass the driver's recovery hint through. It is one of its best features.
- Keep handles opaque, so another tool can use its own format.
- Allow one agent at a time to act on each desktop. Others wait, and the UI shows who holds it.
- Do not add clipboard, batches, recording or browser debugging until a real task needs them.

**The cost of wrapping [Inference]:** agents lose Cua's own skill text, and we must maintain a mapping. Seven tools is a small price at this rate of change. Peekaboo has the same look-then-act shape, so it can fill the same interface on macOS.

### When to change the decision

- **Swap to Peekaboo on macOS** if the first test loses keystrokes or crashes.
- **Swap to `computer-use-linux`** if the driver refuses too much inside the chosen virtual desktop.
- **Drop the wrapper** if Cua ships a stable 1.0 contract with separate read and write tools.

## 9. The first test

Use version 0.91.0 through a minimal gateway, with telemetry off. The person at the machine approves the permissions.

**Part A: this Mac**

1. Start Claude Agent and Codex over ACP. Give each the seven tools.
2. One agent edits a TextEdit document. The other fills a form in an Electron app. Both windows are covered.
3. Meanwhile, type a known 500-character text in a third app, and switch apps five times.
4. Kill the driver once during the run.
5. Set `desktop_act` to Ask, wait six minutes, then approve.

**Part B: the Mac mini**

1. Approve permissions once through Screen Sharing, then disconnect.
2. Reboot and log in with no monitor attached.
3. Run `desktop_status`, then one look and one click from an agent on that machine.
4. Lock the screen and repeat.

| Check | Pass | Fail |
| --- | --- | --- |
| Your typing | All 500 characters arrive in the right app | Any lost or misplaced character |
| Your app switches | None undone | Any undone |
| Agents' work | Both results correct in the apps themselves | A "done" result that did nothing |
| Killed driver | The next call works or fails clearly | The agent session must restart |
| Late approval | Clear "look again" answer | A click on the wrong thing |
| Images | Both agents receive the screenshot | An agent drops or rejects it |
| Mac mini, no monitor | Look and click both work | Black image or empty window list |
| Mac mini, locked | A clear "locked" status | A hang |

If Part A fails on typing or app switches, run the same test with Peekaboo before building more. If only Part B fails, keep the driver for this Mac and mark desktop control "unavailable" on the mini.

## 10. What I could not verify

- **Nothing was run.** All behaviour comes from docs, source, the project's own test records and issue reports.
- **A Mac without a monitor.** I found no Cua document or test for it.
- **The Mac mini's macOS version.** On macOS 14 the crash in #9642 applies. On 27.3+ the new permission screen applies.
- **Images over ACP.** I did not check whether each agent passes MCP images to its model.
- **OpenCode, Cursor and others with this server.** The project's stated client tests cover Codex and Claude Code.
- **Codex computer use over ACP or in the CLI.** OpenAI's page does not mention it.
- **Telemetry content.** I confirmed the endpoint and switches, but did not audit every event.
- **Current state of older bugs.** #4277 has not been retested on a recent version. For #9192 I read a summary of the page, and for #10449 only the title, because GitHub's public API limit was reached.
- **Alternatives' claims.** Background control and locked use come from their READMEs and docs.
- **Token figures** marked as estimates.
