# Desktops for agents: a small pool on each machine

Research date: 31 December 2026. Scope: one user, their own machines, one daemon per machine, a Mac app that reaches each daemon directly over Tailscale. Cua Driver is the accepted control layer ([11-cua-driver.md](11-cua-driver.md)).

**How to read this.** Linked statements come from the linked source. **[Inference]** marks my own reasoning. All time limits and sizes without a link are proposals. I installed and ran nothing. [Not verified](#not-verified) lists the gaps.

## Summary

**Desktops belong to the machine, not to the session.** Each machine has a pool. A session borrows a desktop when it first needs one, holds it while it works, and gives it back. The pool grows with demand up to a limit, then sessions wait in a queue. With no use, it shrinks to zero.

| Machine | Desktop | Scaling up means | Picture in the app |
| --- | --- | --- | --- |
| **(a) Ubuntu server** | TigerVNC's `Xvnc` with Openbox: a screen in memory that can also be watched | Start another one, up to 4 | Live view inside the app, over VNC |
| **(b) Mac mini** | The one real desktop of a logged-in user | **Wait in the queue.** There is only one | Screenshots in the app. A button opens Apple's Screen Sharing to take control |
| **(c) MacBook in use** | The same, lent only when you allow it. The agent's windows go on a virtual display beside yours | Wait. Or choose the Ubuntu server | Screenshots. You are already at the machine |

**The main rules**

1. **One session per desktop at a time.** Two sessions would share focus, keyboard and clipboard.
2. **On Linux, never clean a used desktop. Destroy it and start a new one.** It is safer, and probably about as fast.
3. **Keep zero desktops at rest.** After one is returned, keep one clean spare for 10 minutes, then stop it.
4. **Limit:** half the processor cores, or one per 2 GB of memory after 4 GB is set aside, whichever is lower. At most 4, at least 1.
5. **iOS simulators are a second pool.** They probably do not need the Mac's desktop to boot, so they can scale when the desktop cannot.

**Was your idea right?** Half of it. A virtual screen on Linux is right, but use `Xvnc` instead of Xvfb: it gives the screen, live viewing, clipboard and resizing in one process. macOS has no equivalent. A virtual display on a Mac adds a *screen* to the same desktop. It does not add a second desktop.

**Riskiest assumption:** that a Mac mini without a monitor, after a restart, gives Cua Driver a usable unlocked desktop. Nobody documents this. Test it before building anything for the mini.

**The first version leaves out:** containers, virtual machines, Wayland, sound, graphics cards, video streaming, saved sign-ins, and control of a Mac inside the app.

## 1. The pool

### Words

- **Desktop:** a screen with its own windows, clipboard and message bus.
- **Loan:** the right of one session to use one desktop. Software texts call it a lease.
- **Queue:** sessions waiting for a loan, first come first served.
- **Spare:** a clean desktop that no session has used yet.

This design is not new. [Simlock](https://incubator.callstack.com/simlock/docs/concepts/leases) does it for iOS simulators and Android emulators on developer machines, with loans, a queue, limits from memory, and a warm pool. [Selenium Grid](https://github.com/SeleniumHQ/seleniumhq.github.io/blob/trunk/website_and_docs/content/documentation/grid/configuration/cli_options.en.md) does it for browsers.

### When a desktop is in use

A loan starts at the first desktop action, not when the session opens. The daemon grants it, because every Cua Driver call already goes through the daemon.

**Use** means a desktop tool call, a program started on the desktop through the daemon, or your own mouse and keyboard. **Watching does not count as use.** Simlock [counts the same way](https://incubator.callstack.com/simlock/docs/concepts/leases).

**[Inference]** Defaults for how long a session keeps its desktop after the last use:

| The session is… | Nobody is waiting | Somebody is waiting |
| --- | --- | --- |
| Working in a turn | Keeps it for the whole turn | 10 minutes |
| Waiting for you (question, permission, hand-back) | 30 minutes | 10 minutes |
| Finished with its turn | 10 minutes | 2 minutes |
| Under your control | Until you hand it back | Until you hand it back. The app shows who waits |
| Marked **Keep for this session** | Up to 4 hours | Up to 4 hours. The app shows who waits |
| Closed, archived or crashed | Returned at once | Returned at once |

So the answer to both questions is yes: a session can keep a desktop across turns, and while it waits for you, but not without end.

For comparison:

- Selenium ends a session after [300 seconds without activity](https://github.com/SeleniumHQ/seleniumhq.github.io/blob/trunk/website_and_docs/content/documentation/grid/configuration/cli_options.en.md).
- Daytona stops a machine after [15 minutes](https://www.daytona.io/docs/en/sandboxes.md).
- Claude Code Desktop shuts a simulator down after [about 60 minutes without use, or about 10 when memory is short](https://code.claude.com/docs/en/desktop-ios-simulator).

### Losing a desktop

| Problem | What the daemon does |
| --- | --- |
| **The agent crashes** | It notices at once, because the agent is its child process. It returns the desktop |
| **The agent is stuck** | The table above decides. No desktop action means the time runs out |
| **The desktop crashes** | It ends the loan, says "the desktop stopped", and offers a new one. Open windows are lost |
| **Cua Driver hangs** | It restarts the driver once. If that fails, it destroys the desktop |
| **The daemon restarts** | Desktops keep running, because they are separate system services. The daemon reads its records, reconnects, and gives sessions 2 minutes to continue |
| **The machine restarts** | All loans end. No desktop starts until a session asks |

Give every loan a number, and check it on each call. A session that lost its desktop then gets "you no longer have this desktop" and cannot click in somebody else's.

### The queue

- First come, first served. You can move a session to the front.
- The tool call waits up to 60 seconds. Then it returns "You are 2nd in line. Do other work and ask again." **[Inference]** This avoids agents' unknown limits on how long a tool may take.
- The place in the queue stays while the session lives. When its turn comes, the desktop is held for 5 minutes.
- One loan per session in each pool. Subagents use their parent's desktop, one at a time. Simlock also [allows one per requester by default](https://incubator.callstack.com/simlock/docs/concepts/leases).
- Never move a session to another machine silently.

### Can two sessions share one desktop?

**No, not even in different windows.** Cua says it directly: "[Keep one controller per shared desktop](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/Skills/cua-driver/RUNTIME.md). Separate sessions/cursors do not isolate global keyboard focus, physical input, a single-instance application…"

| What breaks | Why |
| --- | --- |
| **Focus and keyboard** | All sessions [share one screen, keyboard and focus, and real input runs one action at a time](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/cua-driver/concepts/how-cua-driver-works.mdx). One session can type into the other's window |
| **Clipboard** | There is one per desktop. A copy in one session changes the paste in the other |
| **Apps that run once** | A second Chromium with the same profile [hands its request to the first one and exits](https://github.com/chromium/chromium/blob/main/chrome/browser/process_singleton_posix.cc) |
| **Background actions** | On Linux many are refused: in one full test on `Xvnc`, [39 of 154 cases were expected refusals](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/docs/action-support.md). The agent then needs the foreground |
| **Screenshots and video** | Each shows the other session's work |

### Cleaning or starting fresh

| | Clean and reuse | Destroy and start fresh |
| --- | --- | --- |
| **Speed** | Must still close every program | **[Inference]** One to three seconds on Linux. The desktop is four or five small programs. I found no published measurement |
| **Safety** | You must know everything that can remain. One missed item leaks into the next session | Everything on the desktop is gone |
| **Effort** | A list that never ends | Stop one system service, delete one folder |

**Choose fresh on Linux.** Simlock [deletes a simulator after one loan](https://incubator.callstack.com/simlock/docs/concepts/cleanup) too. systemd helps: by default, stopping a service [ends every process in its group](https://www.freedesktop.org/software/systemd/man/latest/systemd.kill.html), including ones that detached themselves.

| Item | After a loan on Linux | On a Mac |
| --- | --- | --- |
| Programs and windows on the desktop | Gone | The daemon quits the apps this session opened |
| Clipboard | Gone with the screen | Cleared |
| Browser profile and sign-ins | Gone. Each loan gets an empty profile | The agent's own profile is deleted. Yours is never touched |
| Downloads | Moved to the session's attachments | The same |
| Recording and screenshots | Kept with the session | The same |
| Project files | Kept. They belong to the session's worktree | The same |
| Servers the agent started in a terminal | Kept. They belong to the session, not the desktop | The same |
| Settings that apps write to the home folder | **Not cleaned** | **Not cleaned** |

**What you may keep:**

- **Keep for this session** (first version). The desktop stays for up to 4 hours.
- **Saved sign-ins** (later). You sign in once and choose **Save for this project**. The next loan gets a copy of that browser profile, never the original, because two desktops cannot open one profile. **[Inference]** On a server without a password store, such a copy holds readable sign-in cookies. Use test accounts only.

### Starting, memory and limits

| Question | Answer |
| --- | --- |
| **Start time** | **[Inference]** One to three seconds for the desktop, then the browser. For scale, a whole Linux virtual machine with this kind of desktop [answered in 13 to 17 seconds](https://github.com/trycua/cua/blob/625a883d/libs/images/linux/evidence/vm-arm64-hvf-boot.txt) on Cua's test Mac |
| **Memory, empty** | The picture itself is 4 MB at 1280×800. **[Inference]** With its helpers, 100 to 200 MB |
| **Memory, working** | The browser decides. Selenium plans [about 1 GB and one processor per browser session](https://github.com/SeleniumHQ/seleniumhq.github.io/blob/trunk/website_and_docs/content/documentation/grid/getting_started.en.md). Cua's Linux image [asks for at least 1 GB](https://github.com/trycua/cua/blob/625a883d/libs/images/linux/image.json). Plan 2 GB, for a browser and the app under test |
| **Disk** | About 320 MB installed on Ubuntu 24.04, 380 MB on 26.04, without a browser. I calculated this from Ubuntu's package lists |

**Default limit [Inference]:** `max(1, min(4, cores ÷ 2, (memory − 4 GB) ÷ 2 GB))`, rounded down.

| Server | Limit |
| --- | --- |
| 2 cores, 4 GB | 1, only if memory is free |
| 4 cores, 8 GB | 2 |
| 8 cores, 16 GB or more | 4 |

The parts have precedents. Simlock [sets aside 4 GB and uses half the cores for iOS](https://incubator.callstack.com/simlock/docs/concepts/queue-and-capacity). Cua allows other computers to run [4 Spaces by default](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/spaces/guides/add-a-computer.mdx).

Also check real memory before each start, because agents and builds use it too. Copy Simlock's steps: keep no spare [below 20% available memory, and start nothing below 10%](https://incubator.callstack.com/simlock/docs/concepts/queue-and-capacity). Give each desktop service a memory limit of 3 GB, so that a leaking app stops its own desktop and not the server.

**Keep one warm?** Not at rest. A few seconds are not worth memory all day. After a loan ends, start one clean spare in the background, and stop it after **10 minutes** without a request. Simlock uses [10 minutes for unused devices](https://incubator.callstack.com/simlock/docs/concepts/cleanup) too. Never keep a spare while memory is short.

### What the daemon stores

| Record | Fields |
| --- | --- |
| **Pool** | Kind (Linux desktop, Mac desktop, iOS simulator), limit, times, size |
| **Desktop** | ID, state, service name, screen number, folder, driver socket, start time, machine boot ID |
| **Loan** | Number, desktop, session, start, last use, "keep until", reason it ended |
| **Queue entry** | Session, time asked, needs, "held until" |

SQLite is enough, and the daemon already has it. After a restart, compare the records with the running services. Adopt a match. Destroy a desktop without a record. End a loan without a desktop.

### What the app shows

| State | Example text | Actions |
| --- | --- | --- |
| **None running** | "No desktop running" | – |
| **Starting** | "Starting a desktop…" | Cancel |
| **In use** | "In use by *Fix checkout*" | Open, Take control, Stop |
| **Held** | "Held for *Fix checkout* · returns in 8 min" | Keep, Return now |
| **Waiting** | "*Refunds* is waiting · 2nd in line" | Move to front, Use another machine |
| **Idle** | "Ready · stops in 6 min" | Stop now |
| **Not available** | "Mac mini is locked" or "Not enough memory" | How to fix it |

A Mac shows **Free** where Linux shows "None running". Its desktop is always there while the user is logged in.

## 2. Ubuntu server: which virtual screen

| Option | Watch and control built in | Accessibility tree | Graphics | Change size | Several without root | Verdict |
| --- | --- | --- | --- | --- | --- | --- |
| **Xvnc (TigerVNC)** | **Yes** | Yes. [Cua's full Linux test passed on it, with Openbox](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/docs/action-support.md) | Software. [Version 1.15 can use a graphics card](https://github.com/TigerVNC/tigervnc/blob/v1.15.0/unix/xserver/hw/vnc/Xvnc.man) | [Yes, from the viewer](https://tigervnc.org/doc/Xvnc.html) | Yes | **Use this** |
| **Xvfb** | No. Needs `x11vnc` as well | Yes, same tests | Software | Limited | Yes | Good fallback. The [most common choice](#7-how-others-do-it) |
| **KasmVNC** | Yes, in a browser only. [It left the VNC standard](https://github.com/kasmtech/KasmVNC) | **[Inference]** Same as Xvnc | [Can use open graphics drivers](https://github.com/kasmtech/KasmVNC) | Yes | Yes | Better picture, but a separate download, and [GPL-2.0](https://github.com/kasmtech/KasmVNC/blob/master/LICENSE.TXT) |
| **Xorg with the dummy driver** | No | Yes | Software | [Yes, and several monitors](https://github.com/Xpra-org/xpra/blob/master/docs/Usage/Xdummy.md) | [Yes](https://github.com/Xpra-org/xpra/blob/master/docs/Usage/Xdummy.md), with a config file | More setup, nothing we need |
| **Sway, headless** | With `wayvnc` | Yes, but [no real input to covered windows](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/cua-driver/concepts/platform-support.mdx) | Can use a card | With `wayvnc` | Yes | Later, if X11 dies |
| **GNOME, headless** | Remote Desktop, [with a certificate and password](https://github.com/GNOME/gnome-remote-desktop/blob/master/README.md) | Yes, with Cua's shell helper | Can use a card | Yes | One per user is the normal case | Heavy |
| **Weston, headless** | [Yes, one viewer only](https://manpages.ubuntu.com/manpages/resolute/en/man1/weston.1.html) | Not on [Cua's supported list](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/cua-driver/concepts/platform-support.mdx) | Software | Yes | Yes | No |
| **gamescope** | No. [It has a headless mode](https://github.com/ValveSoftware/gamescope/blob/master/src/main.cpp) | Not on the list | Needs a card | Yes | – | Made for games |

Cells without a link are general knowledge that I did not check for this report.

The clipboard works in both directions with `Xvnc` and is [on by default](https://tigervnc.org/doc/Xvnc.html).

**Is X11 a dead end?** Not soon. Ubuntu 26.04's own desktop [runs only on Wayland, but Xfce, MATE and others still use X.org](https://documentation.ubuntu.com/release-notes/26.04/summary-for-lts-users/). Both releases ship everything we need:

| Package | Ubuntu 24.04 | Ubuntu 26.04 |
| --- | --- | --- |
| `tigervnc-standalone-server` | 1.13.1 | 1.15.0 |
| `openbox` | 3.6.1 | 3.6.1 |
| `at-spi2-core` | 2.52 | 2.60 |
| `xvfb` | 21.1.12 | 21.1.22 |

Cua's test used TigerVNC **1.15.0**. The older 1.13.1 is untested with it. Ubuntu's public package lists also show updates for `xvfb` on 24.04 but none for TigerVNC, so old security fixes may be missing there. **Prefer 26.04.**

**Window manager:** Openbox. It is the smallest one with test evidence. Some manager is necessary, or dialogs, focus and moving windows fail. Xfce adds a panel, a file manager and about 95 MB for no gain to an agent.

**What must start together**

1. The screen (`Xvnc`).
2. A **private D-Bus session** for this desktop. The accessibility tree [lives entirely on it](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/Skills/cua-driver/LINUX.md). If all desktops used the user's normal bus, their trees would mix.
3. The accessibility service (`at-spi-bus-launcher`). It [starts its own second bus](https://github.com/GNOME/at-spi2-core/blob/main/bus/README.md).
4. Openbox, and `picom` (the tested setup had it).
5. Fonts: `fonts-dejavu-core` and `fonts-liberation`. Add `fonts-noto-cjk` (90 MB) for Chinese, Japanese and Korean.
6. Sound: leave it out. Add PipeWire with a silent output only when an app needs it.

**Chromium and Electron: three traps**

- **Sandbox.** Ubuntu [blocks the feature Chromium's sandbox needs](https://github.com/chromium/chromium/blob/main/docs/security/apparmor-userns-restrictions.md) for browsers it does not know, such as one a test tool downloaded. Install Google Chrome from its own package. Do not switch the sandbox off.
- **WebGL.** Without a graphics card, Chromium's software mode is [being removed as an automatic fallback](https://github.com/chromium/chromium/blob/main/docs/gpu/swiftshader.md). `--enable-unsafe-swiftshader` turns it on, for trusted pages only.
- **Profile.** Always pass `--user-data-dir` with a folder inside this desktop's folder. Otherwise a second browser opens on the first desktop.

**How the agent's own commands find the desktop.** The agent process started before the loan, so its environment does not name a screen, and it cannot be changed from outside. **[Inference]** Give agents one command, for example `desktop-run npm run electron`. It borrows a desktop if needed and starts the program inside that desktop's service. Cleaning then works too, because the program belongs to the desktop.

## 3. Isolation: what a separate screen does not protect

A separate X screen stops accidents: wrong window, wrong clipboard, stolen focus. **It is not a security wall.** All sessions run as the same Unix user, so an agent can still:

- read and change the other sessions' files, browser profiles and keys;
- read the secret that opens another X screen, because [anyone who can read that file gets access](https://www.x.org/releases/current/doc/man/man7/Xsecurity.7.xhtml), and then watch and type there;
- talk to another desktop's driver socket, which [accepts the same user](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/cua-driver/concepts/how-cua-driver-works.mdx);
- stop other processes, and reach every service on `localhost` and your Tailscale network.

| Level | Protects | Cost |
| --- | --- | --- |
| **Separate screens** | Against accidents | None. First version |
| **Separate Unix users** | Files, profiles, sockets | Needs root to set up. Shared project files get awkward |
| **Containers** | Also processes and network | An image to maintain. Desktop start stays fast |
| **Virtual machines** | Also the system kernel | Gigabytes of memory each |

For one user with trusted projects, separate screens are enough. Before you let an agent browse unknown pages with real accounts, move to containers.

## 4. macOS: what "scale up" means

**Plainly: a Mac has one desktop for each logged-in user, and we can use one of them. More demand means a queue.** Cursor, Devin and Claude also [use the real desktop](#7-how-others-do-it). Cursor states that [virtual displays are Linux only](https://docs.grok.com/build/agents-window/cloud-agent/self-hosted/computer-use.md).

| Way to add capacity | Works? | Why |
| --- | --- | --- |
| **Virtual display** | Adds a screen, not a desktop | Same user, clipboard, keyboard focus and running apps |
| **Second logged-in user** | Not for us | Apple's licence allows a separate session [only through its own Screen Sharing, from one Apple device](https://www.apple.com/legal/sla/docs/macOS27.pdf) (section 2I). Our own viewer would break that |
| **Spaces** | No | They only group windows. SwiftUI apps [lose their accessibility tree](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/cua-driver/concepts/platform-support.mdx) on another Space |
| **macOS virtual machines** | Yes, **at most 2** | Real separate desktops. Heavy. Later |
| **Linux container with a desktop** | Yes, for web and Electron work | Later. See [section 5](#5-would-one-linux-desktop-everywhere-be-simpler) |
| **iOS simulators** | Yes, as their own pool | **[Inference]** Booting one does not use the desktop |
| **The Ubuntu server** | Yes | The simplest overflow. The app offers it, you choose |

### Virtual displays

- **No public interface exists.** DeskPad uses the [private `CGVirtualDisplay` classes](https://github.com/Stengo/DeskPad/blob/c3349f0/DeskPad/CGVirtualDisplayPrivate.h). BetterDisplay offers [the same kind of screen](https://github.com/waydabber/BetterDisplay) as a product. Cua Driver uses the private classes for its [`agent_display`](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/crates/platform-macos/src/virtual_display.rs), so we need no code of our own.
- **Apple can break it in any release.** On macOS 27.2.1 a new display [took over as the main one and mirrored the built-in screen](https://github.com/trycua/cua/issues/9185). Current Cua code restores the layout.
- **New windows open on your screen first** and are then moved. A fix is [open, not finished](https://github.com/trycua/cua/issues/8604).
- **The display ends with the Cua session**, which also ends when idle ([macOS guide](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/Skills/cua-driver/MACOS.md)). Create one per loan.

### macOS virtual machines

- **Two at most.** The licence allows [two extra copies per Mac](https://www.apple.com/legal/sla/docs/macOS27.pdf), for software development, testing, or personal non-commercial use (section 2B). The text is the same for [macOS 26](https://www.apple.com/legal/sla/docs/macOSTahoe.pdf). The system [returns an error](https://developer.apple.com/documentation/virtualization/vzerror/code/virtualmachinelimitexceeded) above its limit.
- **Size:** Cua plans [8 GB of memory and 50 GB of disk each](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/spaces/guides/add-a-computer.mdx).
- **They can be thrown away:** clone a clean one, use it, delete it. This is the only true "fresh" Mac desktop.
- **Warnings:** windows [did not draw in some macOS 26 guests](https://github.com/trycua/cua/issues/912), and that report is still open. Tart needs [an unlocked login keychain](https://github.com/cirruslabs/tart/blob/main/docs/faq.md) on the host.
- **Tools:** Lume (MIT), VirtualBuddy (BSD-2-Clause), Tart ([source-available, FSL](https://github.com/cirruslabs/tart/blob/main/LICENSE)).

### iOS simulators as a second pool

Same loans and queue, different numbers. Claude Code Desktop uses [about one per 8 GB of memory](https://code.claude.com/docs/en/desktop-ios-simulator). Simlock plans [1.5 GB each and half the cores](https://incubator.callstack.com/simlock/docs/concepts/queue-and-capacity). Start with the careful number. Booting takes [tens of seconds to minutes](https://incubator.callstack.com/simlock/docs/concepts/warm-pool), so a spare is worth more here.

Simlock can [start before anyone logs in](https://incubator.callstack.com/simlock/docs/getting-started/macos.html), which suggests that simulators work without a desktop session. **Limit:** an agent that uses Cua Driver on the Simulator *window* needs the Mac desktop as well. Simulator tools that talk to the device directly do not. Consider using Simlock itself (MIT) instead of building this pool.

### A Mac mini with no monitor, and restarts

- **A logged-in user is necessary.** Programs reach the screen only from a [LaunchAgent in the desktop session](https://developer.apple.com/library/archive/technotes/tn2083/_index.html). A LaunchDaemon, or a LaunchAgent before login, cannot use the desktop. Cua says the same for [a headless mini](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/spaces/guides/add-a-computer.mdx).
- **No monitor:** macOS makes [a technical virtual display](https://github.com/waydabber/BetterDisplay/issues/986) of its own (seen in 2022). Whether Cua Driver works on it today is unknown. If not, try `agent_display`, then a cheap HDMI dummy plug.
- **Permissions:** a person must allow Accessibility and Screen Recording once. macOS 15 and later can [ask again for Screen Recording](https://docs.grok.com/build/agents-window/cloud-agent/self-hosted/computer-use.md), so a pending question can stop the mini. Apple's [permanent permission](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.persistent-content-capture) is for remote-desktop apps and needs its approval.
- **Locked screen:** Cua Driver [refuses](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/crates/cua-driver-core/src/screen_lock.rs) input and capture. Codex can work on a locked Mac, but only with [its own plug-in in the unlock process](https://learn.chatgpt.com/docs/computer-use). Do not build that.
- **FileVault:** it [turns automatic login off](https://support.apple.com/en-us/102316). Since macOS 26 on Apple silicon you can [unlock the disk over SSH](https://support.apple.com/guide/security/sec8447f5049/web) after a restart, with a password.

| After a restart | Security | Unattended? |
| --- | --- | --- |
| **FileVault on (recommended)** | Disk stays protected | No. Unlock over SSH, then log in with Screen Sharing. The app says "Mac mini needs you to sign in" |
| **FileVault off, automatic login** | A thief gets the data | Yes. Only for an account with nothing private in it |

Restarts are rare, so start with the first. For the mini, use a separate macOS account without your personal accounts, and turn off its automatic screen lock.

## 5. Would one Linux desktop everywhere be simpler?

**Simpler, yes. Enough, no.** Keep it as a later addition for Macs.

- **For:** one system, real isolation, a fresh desktop for each loan, and scaling on Macs too. Apple's own [`container` tool](https://github.com/apple/container) runs each Linux container in a small virtual machine, on Apple silicon with macOS 26 or later. The Linux design in this report would run inside it unchanged.
- **Lost:** Xcode, the iOS Simulator, Safari, every Mac app, and Mac-only bugs. These are the main reasons to have a Mac in the pool.
- **Cost:** an image to build and update. Your files, tools and sign-ins must be passed in. Freed memory [does not return to macOS](https://github.com/apple/container/blob/main/docs/technical-overview.md) until the container restarts.

Use the Ubuntu server for Linux desktops first. If you often want them on a Mac, add the container.

## 6. Getting the picture to the app

| Way | Delay | Data | Work | Take control | Licence |
| --- | --- | --- | --- | --- | --- |
| **VNC from Xvnc** | Low on a direct link | Only changed areas | **Small** | Built in: mouse, keyboard, clipboard, size | noVNC core [MPL-2.0](https://github.com/novnc/noVNC/blob/master/LICENSE.txt). RoyalVNCKit for Swift [MIT](https://github.com/royalapplications/royalvnc) |
| **Screenshots** | 0.5 to 2 s | **[Inference]** 0.1 to 0.3 MB each | **Smallest.** Cua Driver makes them | Poor | – |
| **Apple Screen Sharing** | Low | [75 Mbit/s for 4K in High Performance mode](https://support.apple.com/guide/mac-help/mchl1883115d/mac), less in Standard | **None** | Built in | Part of macOS |
| **ScreenCaptureKit with H.264** | Very low | Low | Large | You build it. Another permission | Apple |
| **WebRTC** ([Neko](https://github.com/m1k1o/neko), Apache-2.0) or [Selkies](https://github.com/selkies-project/selkies) (MPL-2.0) | Very low | Low | Large | Built in | As shown |
| **`cua-spacesd`** | Low | H.264, on Linux and Mac | Medium | Yes | [FSL](https://github.com/trycua/cua/blob/625a883d/libs/cua-spacesd/LICENSE), not open source |

WebRTC mainly solves difficult networks and lost packets. **[Inference]** Tailscale already gives a direct path in most cases, so it adds little here.

**First version**

- **Linux:** `Xvnc` listens on a private file socket, not on a network port. The daemon copies its bytes to a WebSocket on the connection it already has. In the app, show it with noVNC in a web view, which [accepts a WebSocket](https://github.com/novnc/noVNC/blob/master/docs/API.md), or with RoyalVNCKit in a native view.
- **Mac:** show Cua Driver's latest screenshot, about one per second while someone watches. **Take control** opens `vnc://<mac>` in Apple's Screen Sharing. You must turn Screen Sharing on by hand: since macOS 12.1 [a command cannot do it](https://support.apple.com/guide/remote-desktop/apd8b1c65bd/mac).
- **Taking control:** the daemon first stops passing on the agent's actions, then lets your input through. Watching is view-only. The daemon must drop input messages itself. It must not trust the viewer's setting. **[Inference]** An agent with a shell can still go around this.

**Recording.** Cua Driver records video on [Linux X11 with ffmpeg, and on macOS 15 or later](https://github.com/trycua/cua/blob/625a883d/libs/cua-driver/rust/Skills/cua-driver/RECORDING.md). It makes [one recording per driver](11-cua-driver.md), which fits one driver per desktop. Record only when asked. Stop while you have control, and end the recording before the desktop goes. `ffmpeg` adds about 160 MB.

## 7. How others do it

| Product | Desktop | How many | Viewing |
| --- | --- | --- | --- |
| **Codex cloud** | [A cloud computer per task](https://learn.chatgpt.com/docs/browser) | Per task | **Desktop** panel with **Take over** |
| **ChatGPT app with Codex** | [Your real Mac, in the background](https://learn.chatgpt.com/docs/computer-use) | One | You watch your own screen |
| **Claude Cowork** | [Your real desktop, "no sandbox"](https://support.claude.com/en/articles/14128542-let-claude-use-your-computer-in-cowork). Background windows on macOS 15 and later. Cannot click while locked | One | Your own screen |
| **Claude demo** | [Xvfb, Mutter, x11vnc, noVNC](https://github.com/anthropics/claude-quickstarts/tree/main/computer-use-demo/image) in a container | One per container | noVNC |
| **Cursor cloud** | [One virtual machine per agent](https://docs.grok.com/build/agents-window/cloud-agent/capabilities.md) | Per agent | Remote desktop |
| **Cursor on your machine** | [**TigerVNC with Xfce on Linux**. The real desktop on macOS](https://docs.grok.com/build/agents-window/cloud-agent/self-hosted/computer-use.md) | One per worker | Built in. View-only by default on macOS |
| **Devin** | [Full desktop](https://docs.devin.ai/work-with-devin/computer-use.md). On your machine: an X screen such as Xvfb, or the Mac's desktop | Per session | Computer tab |
| **OpenHands** | A desktop with a [noVNC link](https://docs.openhands.dev/sdk/guides/agent-server/api-reference/desktop/get-desktop-url.md) | Per server | noVNC |
| **E2B Desktop** | [Xvfb, Xfce, x11vnc, noVNC](https://github.com/e2b-dev/desktop/blob/main/template/template.py) | Per sandbox | noVNC |
| **Daytona** | [Xvfb, Xfce, x11vnc, noVNC](https://www.daytona.io/docs/en/vnc-access.md) | Per sandbox | noVNC |
| **Cua** | [Xvfb or Xvnc with Xfce](https://github.com/trycua/cua/blob/625a883d/libs/images/common/desktop/start-desktop.sh). Lume for macOS | Per Space, [4 by default](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/spaces/guides/add-a-computer.mdx) | H.264 |

Cursor is the closest match: your own machines, TigerVNC on Linux, the real desktop on a Mac. Most cloud products give each task its own machine. That is easy when machines are rented by the minute, and it does not fit a machine you own.

## 8. Recommendation in detail

### (a) Ubuntu server

One systemd user service per desktop, started by the daemon. The user needs [lingering](04-remote-servers.md) switched on. Each desktop has a private folder `$D` (mode 0700, short path) that also serves as its `XDG_RUNTIME_DIR`.

```sh
# Packages
tigervnc-standalone-server openbox picom dbus-daemon at-spi2-core libatk-adaptor \
fonts-dejavu-core fonts-liberation xclip x11-xserver-utils

# Inside the service, in this order
Xtigervnc -displayfd 3 -geometry 1280x800 -depth 24 -auth $D/xauth -nolisten tcp \
  -rfbport -1 -rfbunixpath $D/vnc.sock -SecurityTypes None -AlwaysShared
dbus-daemon --session --address=unix:path=$D/bus --nofork --nopidfile
/usr/libexec/at-spi-bus-launcher --launch-immediately
openbox
picom --backend xrender
cua-driver serve --socket $D/driver.sock
```

- `-rfbport -1` [closes the network port](https://github.com/TigerVNC/tigervnc/blob/v1.13.1/unix/xserver/hw/vnc/Xvnc.man), and the socket file is private to the user by default. That makes "no password" acceptable here.
- `-displayfd` lets the server choose a free screen number. Always create the secret for `-auth`.
- Set the accessibility variables from [Cua's start script](https://github.com/trycua/cua/blob/625a883d/libs/images/common/desktop/start-desktop.sh), or some apps show an empty tree.
- 1280×800 fits [Cua Driver's default picture size](https://github.com/trycua/cua/blob/625a883d/docs/content/docs/cua-driver/reference/mcp-tools/apps-windows-and-screen.mdx), so pictures need no shrinking.
- If any program in the list stops, end the whole service.

**Left out:** separate users, containers, sound, graphics card, saved sign-ins.

**First test:** on a fresh Ubuntu 26.04 server with a limit of 2, let three sessions ask for a desktop. Pass if two start in under 5 seconds, the third waits and then gets a *new* one, no file or process of the first remains, all are gone 10 minutes after the last return, and Cua Driver reads the full tree of an Electron app. Kill the daemon in the middle once. Also measure memory and correct the 2 GB.

### (b) Mac mini

- The daemon runs as a LaunchAgent in the logged-in session.
- `CuaDriver.app` runs in the same session.
- During a loan only: `caffeinate -d -i`, which [prevents display and idle sleep](https://keith.github.io/xcode-man-pages/caffeinate.8.html).
- If there is no usable screen: one `agent_display`.

Limit 1. Not free while the screen is locked, or while you use the mini yourself.

**Left out:** virtual machines, second user, control inside the app, automatic login.

**First test:** remove the monitor and restart. Unlock over SSH, sign in with Screen Sharing, disconnect. After one hour, let an agent open TextEdit, type, and take a screenshot. Pass if the picture is correct and nobody touched the mini. Repeat after two weeks to catch a returning permission question.

### (c) MacBook in use

- The same programs as the mini, but **off until you allow it for a session**.
- For each loan: one `agent_display` beside your screen. The agent's windows move there.
- Your own mouse or keyboard pauses the agent when they touch its windows. See [13-computer-use-experience.md](13-computer-use-experience.md).
- Locked, lid closed or asleep: not available. The app offers the server instead.

**Left out:** work while locked, an exact promise that windows never flash on your screen.

**First test:** type a document for 15 minutes while an agent tests an Electron app on the virtual display. Pass if you lose no keystroke, your clipboard changes only when the agent copied something, and the display disappears after the loan. Repeat with an external monitor plugged in and removed.

### Order of work

1. The pool, loans and queue in the daemon, tested with the Ubuntu server.
2. The live view and taking control on Linux.
3. The mini test. Build Mac support only if it passes.
4. The MacBook.
5. The simulator pool.
6. Only if needed: Linux containers on Macs, then macOS virtual machines.

## Not verified

- **I ran nothing.** Start times, memory per desktop, and data use over Tailscale are estimates.
- **All limits and times** in section 1 without a link are proposals.
- **A mini without a monitor** on macOS 26 or 27 with Cua Driver. The only evidence for a built-in virtual display is from 2022.
- **After unlocking FileVault over SSH,** whether macOS shows the login window or signs in. Apple's manual says only that services become available.
- **How often** macOS 27 asks again for Screen Recording. Cursor's documentation is my source for the repeat, not Apple.
- **TigerVNC 1.13.1** (Ubuntu 24.04) with Cua Driver, and several drivers on several screens under one user.
- **Whether `picom` is needed.** The passing test had it.
- **Whether the window-drawing bug** in macOS 26 virtual machines is fixed.
- **iOS simulators without any logged-in user.** Simlock's setup suggests it. Apple does not say so in what I found.
- **Two of my licence readings are not legal advice:** the second user session, and our app controlling the main session, which section 2I(i) seems to allow for one device.
- **Apple's developer forum** blocked automated reading, so I used Apple's documents and local manuals instead.
- **Codex cloud and Cursor cloud** do not publish which screen software they use. Daytona's public repository no longer shows its desktop code, so I used its documentation.

## Sources and versions

Read as source on 31 December 2026: `trycua/cua` 625a883d · TigerVNC v1.13.1 and v1.15.0 · KasmVNC 680256e · Selkies 5811a66 · Neko a398810 · noVNC 20549ae · RoyalVNCKit 090b96e · DeskPad c3349f0 · Tart 8d593cd · VirtualBuddy 584ca23 · `apple/container` bdd226e · E2B Desktop 941ada0 · claude-quickstarts 9089c6a. Ubuntu versions come from the 24.04 and 26.04 package lists for amd64, including updates.

**Read these first**

1. [Simlock: Leases and requesters](https://incubator.callstack.com/simlock/docs/concepts/leases), 10 minutes. The best model for the pool.
2. [Cursor: Computer use on your own machines](https://docs.grok.com/build/agents-window/cloud-agent/self-hosted/computer-use.md), 10 minutes. The closest product.
3. [Cua's desktop start script](https://github.com/trycua/cua/blob/625a883d/libs/images/common/desktop/start-desktop.sh), 200 lines. What must start, in which order.
