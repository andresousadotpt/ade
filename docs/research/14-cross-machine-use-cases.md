# Cross-machine use cases: what agents on several machines are for

> **Changed later:** test values are now typed once and shared with the machines you choose, not typed once per machine. See [19](19-environment-and-secrets.md).

Research date: 31 December 2026. Scope: one developer, their own machines, joined by Tailscale, with one daemon on each.

**How to read this.** Linked statements come from the linked source. **[Inference]** marks my own reasoning. Rankings and recommendations are opinion. Nothing was installed, built or run. Source code was read at the commits listed at the end. Gaps are in [Not verified](#not-verified).

Not covered here: Cua Driver (document 11), virtual desktops (12), and computer-use experience and safety (13).

## Summary

**The pattern.** Almost every useful case has the same shape: *one machine writes the code, another machine has something the first one lacks, and proof comes back.* Build that once and most of the list follows.

**Support these three first**

| | Use case | Why |
| --- | --- | --- |
| 1 | **Check an iOS app on the Mac mini.** Mac apps follow | Impossible on Ubuntu, so the second machine is not a luxury. Mature tools can drive a simulator without moving a mouse |
| 2 | **Run a build or test on another system** | Same code transport, no screen. The simplest version of case 1, and probably the most frequent |
| 3 | **Check a web page in real Safari and an iPhone simulator** | Often no code has to travel: the Mac opens the Ubuntu dev server over the tailnet |

**How the code should travel.** The daemons send a Git snapshot directly to each other: the commits that the other side lacks, plus one temporary commit with the uncommitted work. No push to GitHub, no file sync. The result names that snapshot, so "passed" always refers to an exact version.

**Who fixes.** The machine that wrote the code owns the branch. The Mac tests in a throwaway checkout, never pushes, and can return a patch. Two agents never write to one branch.

**What the Mac mini needs.** The Simulator does not need a monitor, and there is good evidence that it does not need a logged-in user. Testing a *Mac* app does need a logged-in, unlocked session. The safe setup for both is a user who stays logged in.

**Three findings that change the design**

1. **"Edit without asking" is the wrong level for testing.** A build is a command that runs the project's own scripts. That link level would still ask every time. The app needs "approve this check once" on a link.
2. **Many checks do not need a second agent.** If the steps are known, the Mac's daemon can run them and return the result. Use an agent there only when someone must look and judge.
3. **T3 Code already has most of the pieces**, but a task delegated to a linked machine starts from the remote default branch, and its docs tell the agent to paste a patch for unpushed work. Carrying the exact version automatically is the clearest way to be better.

## Ranked use cases

**Often**: how often one developer would use it, 5 = daily. **Effort**: what we must build beyond linked machines and `delegate_task`, 1 = almost nothing. Both are my estimates.

| Rank | Use case | Group | Often | Effort | Decision |
| --- | --- | --- | --- | --- | --- |
| 1 | iOS app: build, run and check on a simulator | UI, phones | 4 | 3 | **First** |
| 2 | Run tests or a build on another system or chip | Build and test | 5 | 2 | **First** |
| 3 | Web page in real Safari and an iPhone simulator | UI | 4 | 2 | **First** |
| 4 | Long job on the machine that never sleeps | Long jobs | 5 | 1 | Mostly works once 2 exists |
| 5 | Mac app: build, launch, click through | UI | 3 | 4 | Next, with document 11 |
| 6 | React Native or Expo: code served by Ubuntu, app on the Mac's simulator | Phones | 3 | 2 | Next |
| 7 | Android emulator on the Ubuntu server | Phones | 3 | 3 | Next |
| 8 | Reproduce a bug that happens on one system only | Bugs | 3 | 2 | Next |
| 9 | Read logs and state on another machine | Bugs | 4 | 2 | Next. Needs read tools in the daemon |
| 10 | Clean-machine test of an installer or setup guide | Build and test | 2 | 4 | Next. Needs a disposable desktop (12) |
| 11 | Use a GPU or more memory elsewhere | Long jobs | 2 | 2 | Next |
| 12 | Screenshots for the App Store, docs or a release | UI | 2 | 2 | Next. Reuses 1, 3 and 5 |
| 13 | A real iPhone on a cable | Phones | 2 | 4 | Later |
| 14 | Second opinion: review on another machine, other agent | Long jobs | 3 | 1 | Works with plain delegation |
| 15 | Sign, notarise and upload a release from the Mac | Build and test | 2 | 3 | Later. High-value secrets |
| 16 | Admin work in a web console without an API | Admin | 2 | 4 | Later. Needs 13 |
| 17 | App with no API: export, convert, fill in | Everyday | 2 | 4 | Later |
| 18 | Look after machines: updates, disk, services | Admin | 3 | 2 | Later. Ask first, always |
| 19 | Personal tasks in signed-in apps: mail, messages, bookings | Everyday | 2 | 5 | Leave out |

### What each one needs

"You" means a prompt from the user. "Agent" means an agent already at work on another machine. "Link" is the lowest useful level.

**Build and test on another system**

| Use case | Who starts, where | Steps | Needs | Proof | What goes wrong |
| --- | --- | --- | --- | --- | --- |
| **2. Tests or build elsewhere** | Agent. Ubuntu to Mac, or Mac to Ubuntu | Send version, prepare, run one command, return | Toolchain. No screen. Link: automatic, or an approved check | Command, exit code, log, version, system | Missing dependency or `.env`. Slow first build. "Passed" on an older version |
| **10. Clean install** | You, before a release. Any to a virtual machine | Reset, install as a new user, start, check | Disposable machine, installer | Recording, log, list of files added | Old state hides a bug. Password dialogs block |
| **15. Release** | You only. Mac | Check tag, archive, sign, notarise, upload | Signing identity, App Store Connect key, paid account | Build number, notarisation log | Locked keychain. Wrong commit. Cannot be undone |

**Look at and check a UI**

| Use case | Who starts, where | Steps | Needs | Proof | What goes wrong |
| --- | --- | --- | --- | --- | --- |
| **3. Web in real Safari** | Agent. Ubuntu serves, Mac looks | Start dev server, open the tailnet address, use the page, capture | Safari with remote automation on; simulator. Link: automatic | Before and after images, browser version, console errors | Server listens only on localhost. Sign-in cookies tied to a host. Only [one Safari WebDriver session at a time](https://developer.apple.com/documentation/webkit/about-webdriver-for-safari) |
| **5. Mac app** | Agent. Ubuntu to Mac | Send version, build, launch, inspect the accessibility tree, click, capture | Logged-in unlocked session; Accessibility and Screen Recording permission | Images, UI tree, log, crash report | Locked screen, permission dialog, another agent using the desktop |
| **12. Screenshots** | You. Mac | Load sample data, set device, language and theme, capture all | Simulators, sample data | Image set, named by device and language | Real data on screen. Clock and battery differ |

**Phones**

| Use case | Who starts, where | Steps | Needs | Proof | What goes wrong |
| --- | --- | --- | --- | --- | --- |
| **1. iOS on a simulator** | Agent. Ubuntu to Mac | [Full steps below](#2-the-ubuntu-and-mac-mini-example-step-by-step) | Xcode, a runtime, a device tool. Link: approved check, or automatic | Verdict, images, test result, log, version | Wrong Xcode, no runtime, simulator taken, unclear pass rule |
| **6. React Native or Expo** | Agent. Both at once | Development build on the simulator; code comes live from Ubuntu's Metro server | A matching development build; Metro reachable from the Mac | Same as 1 | A native change needs a new build. The simulator [cannot reach `localhost` on Ubuntu](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/devices.md) |
| **7. Android emulator** | Agent. Ubuntu alone, or Mac to Ubuntu | Boot without a window, install, run, capture | KVM, SDK, disk | Images, `logcat`, test result | No KVM on many rented servers. Slow graphics |
| **13. Real iPhone** | You. Mac and phone | Build signed, install, run, capture | Trusted, unlocked phone in Developer Mode; signing | Images, log, device model | Phone locks. Profile expires. Personal data on screen |

**Long jobs**

| Use case | Who starts, where | Steps | Needs | Proof | What goes wrong |
| --- | --- | --- | --- | --- | --- |
| **4. Job that must not sleep** | You. Laptop to Ubuntu | Start there, close the laptop, get told at the end | Daemon and service only | Result card, log, duration | Permission prompt waits all night ([04](04-remote-servers.md)). Disk fills |
| **11. GPU or memory** | Agent. Any to the big machine | Send version, check the free GPU, run, return files | GPU driver, lease on the GPU | Metrics, output files | Two jobs share one GPU. Large files |
| **14. Second opinion** | Agent or you | Send version read only, review, return findings | Another agent signed in. Link: read only is not enough, because a review starts a chat | Findings with file and line | It reviews the wrong version |

**Reproducing a bug**

| Use case | Who starts, where | Steps | Needs | Proof | What goes wrong |
| --- | --- | --- | --- | --- | --- |
| **8. Bug on one system** | You or agent | Send version, write a failing test or steps, run on both systems, compare | Same data on both | Same command, two results side by side | Different versions, not different systems, cause it |
| **9. Read another machine** | Agent. Dev machine to server | Read logs, versions, processes, config names | Link: read only, if the daemon offers its own tools for logs and state. A shell command needs a higher level | Quoted lines with machine and time | Secrets in logs. Output from a log is not an instruction |

**Admin and everyday**

| Use case | Who starts, where | Steps | Needs | Proof | What goes wrong |
| --- | --- | --- | --- | --- | --- |
| **16. Web console without an API** | You | Open signed-in browser, go to the page, read, stop before saving | Signed-in browser profile, ask first | Before and after images, list of values changed | Wrong account. Two-factor prompt. Hidden cost |
| **17. App without an API** | You | Open file, convert or export, check the output | The app, desktop control | Output file and image | Unexpected dialog |
| **18. Look after machines** | You, or a schedule | Check, propose, wait, apply, check again | Administrator rights only for the approved step | Versions before and after, service state | The update restarts the daemon that runs it |
| **19. Personal apps** | You | Read and act as you | Full access to private accounts | Copy of what was sent | Sends to the wrong person. Hostile text in a message |

### Why the ranking looks like this

- **Case 1 beats case 2** although 2 is more frequent. A developer can live without a second test machine. A developer on Ubuntu cannot build an iOS app at all.
- **Case 4 needs almost no work.** The daemon already owns sessions. It is a benefit to advertise, not a feature to design.
- **Case 5 waits although it is part of the user's own example.** It needs the real, unlocked desktop, so it depends on documents 11 to 13. The transport and result card from cases 1 and 2 are reused.
- **Case 19 has the worst balance.** The harm is large, and the value is outside software work.

## 2. The Ubuntu and Mac mini example, step by step

Example names: project `acme-ios`, Ubuntu server `build-01`, Mac `mac-mini`.

### The steps

| # | Machine | What happens | What can stop it |
| --- | --- | --- | --- |
| 1 | `build-01` | The agent changes Swift files. It cannot build them | |
| 2 | `build-01` | The agent asks for a machine with "iOS Simulator". Its daemon answers `mac-mini`, or says why none fits | Mac asleep, no runtime |
| 3 | `build-01` | The daemon makes a **snapshot**: branch tip plus a temporary commit of the uncommitted work. The agent's own index and branch do not move | Unpushed submodule, file too large |
| 4 | Both | The daemon sends only what the Mac lacks, over the existing tailnet connection | Different repository on the Mac |
| 5 | `mac-mini` | The daemon checks the snapshot ID and puts it in a clean checkout reserved for tests of this project | Disk full |
| 6 | `mac-mini` | The daemon lends one simulator to this task and shows who has it | All busy: wait in a queue |
| 7 | `mac-mini` | Build, install, launch. If the build fails, stop here and return the first errors | Missing package access, wrong Xcode |
| 8 | `mac-mini` | Run the project's tests. Then, if asked, an agent goes through the screens and compares them with the goal | Unclear goal |
| 9 | Both | Return the result: verdict, images, test summary, log files, snapshot, Xcode and simulator version | Connection lost: keep the result and send later |
| 10 | `build-01` | The first agent wakes up, reads the result, fixes, and sends a new snapshot. The Mac reuses its checkout and build cache | More than 3 rounds: stop and ask |
| 11 | You | You see one result card in the first chat, and can open the Mac's chat | |

**The verdict has two parts.** Facts come from the daemon: exit code, tests passed, version, images. Judgement comes from the agent: "the total is cut off on iPhone SE". Show them apart, in line with [08-chat-experience.md](08-chat-experience.md). Four outcomes are enough: *Passed*, *Failed*, *Needs your eye*, and *Could not check*. "Could not check" must never look like a failure of the code.

### One command or a second agent?

| | The Mac's daemon runs a known check | An agent on the Mac |
| --- | --- | --- |
| Good for | Build, unit tests, UI tests, saved flows | "Does this look right?", exploring, odd failures |
| Cost | No model use | A second conversation |
| Same result twice | Usually | Not certain |
| Sign-in on the Mac | None | Claude, Codex or other must be signed in there |
| Permission | One approval for the check | The link level |

**[Inference]** Offer both through one tool: `run_check` for the first and `delegate_task` for the second. A good order is check first, agent only if it passes and someone asked for a look. A check is a short file in the repository: machine needs, commands, files to return. The first run on each link asks for approval; a changed file asks again.

A third way exists. The Ubuntu agent can drive the Mac's simulator from a distance. T3 Code does this with [SSH device hosts](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/devices.md), and agent-device has a [remote proxy](https://agent-device.dev/docs/remote-proxy). One agent then keeps the whole story, and the Mac needs no agent sign-in. The cost is a network trip per step, and the build must still happen on the Mac. **[Inference]** This is a good second version for case 1.

### How the code gets there

| | Push a branch to GitHub | Git directly between daemons | File sync (Mutagen, rsync) |
| --- | --- | --- | --- |
| **Exact version** | Yes, a commit | Yes, a commit | No name for the state. It can change during a build |
| **Uncommitted work** | Must commit first | Yes, as a temporary commit | Yes |
| **Side effects** | Public or shared history; may start CI; messy "wip" commits | None outside your machines | Deletes and overwrites on the other side |
| **Without internet** | No | Yes, if the tailnet path works | Yes |
| **Mac needs GitHub access** | Yes | Not for the code; yes for private packages | Same |
| **Ignored files: `.env`, builds** | Stay behind | Stay behind | Copied unless excluded, so secrets travel by accident |
| **Committed secrets** | Go to GitHub | Go to the Mac | Go to the Mac |
| **Submodules** | Normal | Each commit must be on its remote, or be sent too | Files copied, Git state confused |
| **Large files (LFS)** | Normal | Git carries only pointers. The file comes from the LFS server, or needs a separate copy | Copied in full |
| **Built files from Linux** | Not sent | Not sent | `node_modules` for the wrong system can arrive |

Supporting facts:

- **T3 Code's "continue on another machine" works this way.** It sends [one Git bundle with commits that no remote has, plus a snapshot commit of the working tree](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/server/src/peer/handoff/HandoffGit.ts). It refuses more than 50 MB, and [turns off Git hooks](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/server/src/peer/handoff/HandoffGit.ts#L374-L378) when it applies what arrived. Its docs say that [ignored files stay behind, submodule edits must be pushed first, and LFS arrives as pointers](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/remote-access.md).
- **Git has a format made for this.** [`git bundle`](https://git-scm.com/docs/git-bundle) moves objects without a server, and can hold only what the other side lacks.
- **Do not push into a checked-out branch.** Git [refuses that by default](https://git-scm.com/docs/git-config). Send to a private reference such as `refs/ade/tasks/<id>` and check out from it.
- **Do not sync `.git`.** Mutagen's own docs [warn against it](https://mutagen.io/documentation/synchronization/version-control-systems): hooks can run code, and Git does not expect others to change its files.

**Recommendation: Git directly between daemons.** Keep "push a branch" as the fallback when the Mac cannot be reached directly or the snapshot is too big. Do not offer file sync.

Rules for the snapshot **[Inference]**:

1. Include changed files and new files that Git does not ignore. Say how many of each.
2. Before the first send, list new files that look like secrets and ask.
3. List what stays behind. "`.env.local` is not on mac-mini" is a better message than a failed build.
4. **Never copy secrets as part of a task.** Values for tests are entered once per machine, through the daemon's own secret field. Use test values, not production ones.
5. Send LFS files that the Mac lacks and the server does not have, separately, with the size shown. If that is not built, say "Push LFS files first".
6. Submodules: allow only commits that exist on their remote, and name the one that fails.
7. Turn hooks off on arrival. A snapshot is data until someone runs the build.

### Who fixes, and how to avoid a fight over a branch

- **One owner per branch.** `build-01` owns `fix-total`. The Mac has a checkout without a branch, and no push rights in this task.
- **Default: the Mac reports, Ubuntu fixes.** The first agent knows why the code looks like that.
- **Exception: problems only the Mac can work on**, such as signing, project settings or a crash that needs a debugger. The Mac's agent may edit its throwaway checkout, prove the fix, and return a **patch**. The first agent reads it and commits it.
- **Results carry the snapshot ID.** If Ubuntu has moved on, show "Checked an older version: 2 files changed since".
- **Limit the loop.** Stop after 3 failed rounds and ask the user. A child must not delegate again.
- **Keep one test checkout per project on the Mac.** Incremental builds need stable paths. A second task gets a second checkout, not the same one.

### What each link level means here

The five levels match T3 Code's [link access list](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/contracts/src/auth.ts#L274-L280).

| Level | In this example |
| --- | --- |
| Read only | Sees the Mac's abilities and state. Cannot test |
| Ask first | Each build and launch asks you |
| Edit without asking | File edits are free, but **builds still ask** |
| Automatic | The agent's own review lets routine commands pass and asks about risky ones. Not every agent has this |
| Full access | No questions |

Claude Code Desktop makes the same distinction. Controlling an allowed simulator is free, but a build [follows the permission mode, because `xcodebuild` runs your project's build scripts](https://code.claude.com/docs/en/desktop-ios-simulator).

**[Inference]** Therefore add a second setting to a link: "Checks that may run without asking". Be honest beside it: whoever can choose the code and start a build can run anything as that Mac user. A link that allows builds trusts `build-01` with the Mac account. Details belong in document 13.

## 3. iOS and Mac apps without clicking blindly

Current versions: [Xcode 27.2](https://developer.apple.com/documentation/xcode-release-notes/xcode-27_2-release-notes) needs macOS 26.6 or later. Use these in mockups, not "Xcode 26".

### The tools

| Tool | Good for | Simulator | Real iPhone | Mac app | Notes |
| --- | --- | --- | --- | --- | --- |
| **`xcodebuild`** | Build, tests, result bundle | Yes | Yes | Yes | The base of everything |
| **`simctl`** | Boot, install, launch, screenshot, video, open a link | Yes | No (`devicectl` instead) | No | Cannot tap |
| **XCTest** | Logic and unit tests | Yes | Yes | Yes | Best proof for the least work |
| **XCUITest** | Repeatable UI tests | Yes | Yes | Yes, needs a desktop session | Written in Swift, kept in the project |
| **[agent-device](https://github.com/callstack/agent-device)** | An agent explores an app through the accessibility tree; can save the steps to replay | Yes | Yes, signed | Yes, with a plugin | MIT. Used by T3 Code. Has device claims and a remote proxy |
| **[MobileBuildMCP](https://github.com/getsentry/XcodeBuildMCP)**, formerly XcodeBuildMCP | Build, run, test, tap, log as MCP tools | Yes | Build, run, test | Build, run, test | MIT. [Renamed in 2.7.1](https://github.com/getsentry/XcodeBuildMCP/blob/main/CHANGELOG.md) |
| **Xcode's own MCP server** | Build, test, debug, render SwiftUI previews, [boot simulators, touch, take screenshots](https://developer.apple.com/documentation/xcode-release-notes/xcode-27-release-notes) | Yes | Not checked | Previews and build | See below |
| **[Maestro](https://github.com/mobile-dev-inc/Maestro)** | Short, readable flows in YAML; has an MCP server | Yes | [Not supported](https://github.com/mobile-dev-inc/Maestro/blob/main/README.md) | No | One format for iOS, Android and web |
| **[Appium](https://github.com/appium/appium-xcuitest-driver)** | Large existing test suites | Yes | Yes | Separate driver | [Can drive a real iPhone from Linux](https://github.com/appium/appium-xcuitest-driver/blob/master/docs/guides/non-macos-hosts.md), but not a simulator |
| **[idb](https://github.com/facebook/idb)** | Remote control by command | Yes | Yes, by its README | No | Active, and depends on private Apple frameworks |
| **SwiftUI previews** | One view in many variants, fast | Rendered | No | Yes | Through Xcode's `RenderPreview` tool |

**Recommendation.** Use `xcodebuild` and `simctl` for the fixed check, and agent-device when an agent must look and tap. Both work from a command line, so every ACP agent can use them. Offer Xcode's MCP server as an extra, not as the base.

### Apple's own agent features

- Normal mode: an outside agent connects with `xcrun mcpbridge`. Apple says to [open the project in Xcode first](https://developer.apple.com/documentation/xcode/giving-external-agents-access-to-xcode).
- Xcode 27 has a **preview** of a server that [needs no open workspace](https://developer.apple.com/documentation/xcode-release-notes/xcode-27-release-notes). You turn it on with `sudo xcrun mcp-server enable`. For unattended machines there is `--unsafe-always-allow-all-agents`, which Apple does not recommend "for at-desk use". Apple also warns that parts may not work in all setups.
- One developer's test found that unanswered permission requests [failed after about a minute](https://blakecrosley.com/blog/xcode-headless-mcp-server-permissions). On a Mac without a person, grant access before the first task.
- Xcode 27 also [supports the Agent Client Protocol](https://developer.apple.com/documentation/xcode-release-notes/xcode-27-release-notes), so agents can run inside Xcode. That does not help a remote task.

### Without a monitor, without a user

| Task | No monitor, user logged in and unlocked | Screen locked | Nobody logged in |
| --- | --- | --- | --- |
| Build, unit tests | Yes | Yes | Likely. Signing needs an unlocked keychain |
| Simulator: boot, install, tap, capture | Yes | Likely | **Yes, by Simlock's docs** |
| Mac app UI tests or clicking | Yes. Display size may need care, see 12 | No | No |
| Safari through WebDriver | Yes | Not verified | Not expected |
| Real iPhone | Yes, phone unlocked | Likely | Depends on signing |

"Likely" and "not expected" are **[Inference]**. Evidence for the rest:

- **Simulator without login.** Simlock runs simulators from a service that [starts before anyone logs in, with no device window](https://incubator.callstack.com/simlock/docs/worker/daemon). This is the best evidence I found, and it is a third-party document.
- **Mac apps.** Apple's older technical note says a system daemon [may not connect to the window server](https://developer.apple.com/library/archive/technotes/tn2083/_index.html). In an Apple forum thread, a search summary quotes an Apple engineer saying that UI tests on a [locked session are prevented by design](https://developer.apple.com/forums/thread/840965). I could not open the thread itself.
- **First UI test asks for a password.** macOS ships `automationmodetool enable-automationmode-without-authentication` for test machines. An administrator runs it once.
- **FileVault conflicts with automatic login.** Apple lists FileVault as a reason that [automatic login is unavailable](https://support.apple.com/en-us/102316). After a power cut, such a Mac waits for a person.

**Setup to recommend for the Mac mini:** a separate macOS user for agents, logged in, daemon as a LaunchAgent in that session, sleep off. The user chooses between FileVault and restarting without help, with the trade-off in plain words. If only simulators are needed, the screen can be locked.

### Simulator or real iPhone

| | Simulator | Real iPhone |
| --- | --- | --- |
| Setup | Xcode and a runtime | Pair, tap Trust, [turn on Developer Mode and restart](https://developer.apple.com/documentation/xcode/enabling-developer-mode-on-a-device), sign |
| Connection | None | Cable first. From iOS 27, [wireless pairing on the same Wi-Fi](https://developer.apple.com/documentation/xcode/managing-your-simulated-and-physical-devices-in-device-hub). The tailnet does not replace that, so the phone stays near the Mac |
| Account | None | Free: [profiles and app IDs last 7 days, 3 devices, 3 apps per device](https://developer.apple.com/help/account/basics/about-your-developer-account). Paid: long-lived profiles, TestFlight |
| Without a person | Yes | Only if the phone stays unlocked. An [App Store Connect key](https://agent-device.dev/docs/installation) lets signing work without an Xcode sign-in |
| Good for | Layout, flows, languages, sizes | Camera, speed, notifications, Bluetooth. Apple says the simulator [does not copy a device's performance or features](https://developer.apple.com/documentation/xcode/running-your-app-on-simulated-or-physical-devices) |
| Risk | None | Private data on screen. Simlock [removes apps added after enrolment](https://incubator.callstack.com/simlock/docs/worker/enrol-phones) and says to use a test phone only |

**Decision:** simulator first. A real iPhone later, paid account recommended, never your daily phone.

## 4. Android

- **On Ubuntu:** the emulator needs KVM. `emulator -accel-check` [tells you](https://developer.android.com/studio/run/emulator-acceleration). A rented virtual server works only with [nested virtualization](https://incubator.callstack.com/simlock/docs/getting-started/linux). Check this before you offer Android there.
- **Without a screen:** `-no-window` is [meant for servers without a display](https://developer.android.com/studio/run/emulator-commandline). Google's [test device images](https://developer.android.com/studio/test/gradle-managed-devices) use less memory, but do not support screenshot tests that need hardware rendering.
- **Without KVM:** Redroid runs Android in containers, but [the containers are privileged](https://incubator.callstack.com/simlock/docs/worker/redroid). Do not build this in.
- **Keep the tools beside the device.** Run adb, Maestro and agent-device on the machine with the emulator, and send results. An adb server open to the network is [not encrypted](https://github.com/Genymobile/scrcpy/blob/master/doc/tunnels.md) by itself. Tailscale encrypts the path, but every allowed device on the tailnet could still control the phone.
- **Real phone:** wireless debugging needs [Android 11, pairing, and the same Wi-Fi](https://developer.android.com/tools/adb). A USB cable to the server is simpler.
- **To watch:** scrcpy works [through an SSH tunnel](https://github.com/Genymobile/scrcpy/blob/master/doc/tunnels.md) and can [record without a window](https://github.com/Genymobile/scrcpy/blob/master/doc/window.md). For our app, screenshots and a recording come first. Live video is a later feature.

## 5. Web: is Ubuntu enough?

| Question | Where |
| --- | --- |
| Does the page work? Forms, routes, errors | Ubuntu, Playwright, no window |
| Layout in Chrome, Firefox and phone sizes | Ubuntu |
| Early sign of a Safari problem | Ubuntu, Playwright's WebKit |
| Real Safari behaviour, video, fonts | **Mac**. Playwright [does not work with branded Safari](https://playwright.dev/docs/browsers), and says WebKit on a Mac is the closest |
| iPhone: on-screen keyboard, safe areas, bars, viewport height | **Mac, iPhone simulator** |
| Touch feel, speed, camera, installed web app, push | **Real phone** |

A phone preset in Playwright changes size and identity, not the browser engine's platform. **[Inference]** Suggest the Mac only when the change touches layout or CSS on small screens, media, inputs, or when the user reports a Safari bug. Otherwise the Mac adds waiting and no information.

**Reaching the page.** The Mac opens the dev server by its tailnet name. If the server listens only on `localhost`, the daemon forwards the port for the length of the task. This also gives the simulator a normal address. Some features need HTTPS; [Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve) can supply it.

## 6. Machine abilities and sharing

### How others do it

| System | How a machine is described | If nothing matches |
| --- | --- | --- |
| **GitLab** | Free-text tags typed by a person. A runner must have [every tag the job lists](https://docs.gitlab.com/ci/yaml/#tags) | The job waits |
| **GitHub Actions** | [System and chip added automatically](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/use-in-a-workflow), the rest typed. All labels must match | It [waits, then fails after 24 hours](https://docs.github.com/en/actions/reference/runners/self-hosted-runners) |
| **Buildkite** | [Key and value](https://buildkite.com/docs/agent/cli/reference/start), such as `xcode=8`, plus host facts | Waits |
| **Cursor's personal machines** | A name and the repositories found on the machine | [Fails with the reason, and does not run elsewhere](https://docs.grok.com/build/agents-window/cloud-agent/self-hosted/my-machines) |
| **T3 Code** | Devices [per host, with "available" and a reason](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/contracts/src/device.ts), plus [CPU, memory and disk pressure](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/server/src/mcp/toolkits/environment/tools.ts) | Says so |
| **Simlock** | Models and system versions per worker | [Fails at once if it can never work, waits if it is only busy](https://incubator.callstack.com/simlock/docs/concepts/queue-and-capacity) |

Typed tags become wrong when software changes. The daemon can look for itself.

### Our list

Keep it short. Every item is **found by the daemon**, has a version where that matters, and has one of three states: *Ready*, *Needs setup* with the reason, *Busy* with the holder.

| Ability | Example shown | How "Ready" is known |
| --- | --- | --- |
| System | macOS 27.2, Apple silicon | Always |
| Size | 24 GB, 310 GB free | Always |
| Xcode | Xcode 27.2 | Selected, licence accepted |
| iOS Simulator | iOS 27.2, 26.4 | At least one runtime installed |
| Real iPhone | iPhone 15, iOS 27.2 | Paired, unlocked, signing set up |
| Android emulator | API 36 | KVM usable, one image installed |
| Real Android phone | Pixel 8 | Authorised in adb |
| Desktop | 1920 × 1080, unlocked | Session open, permissions given (11 to 13) |
| Browsers | Safari 27, Chromium | Safari automation on |
| Docker | Docker 29 | Daemon answers |
| GPU | RTX 4090, 24 GB | Driver answers |
| Agents and projects | Claude Code signed in; `acme-ios` cloned | From document 04 |

The user can add one line of plain text per machine, such as "Use me for iOS. Do not run load tests here." The agent reads it.

**[Inference] Rules for choosing**

1. The tool takes needs, not names: `needs: ["ios-simulator >= 27"]`. The user can always name a machine.
2. Remove machines that lack an ability or a link. Then prefer the one that has the project, then the least busy.
3. Show the choice and the reason in one line. The user can change it.
4. **Never move to another machine silently**, and never drop a need. If nothing fits, name the closest machine and what is missing.
5. Check again just before the start. An ability list is a memory, not a promise.
6. Do not report signed-in accounts or window titles as abilities. They are private, and a linked machine does not need them.

### When two agents want the same thing

Both good examples use a **lease**: exclusive use for a limited time. Simlock ends a lease that is [not renewed, and keeps a fair queue](https://incubator.callstack.com/simlock/docs/concepts/leases). agent-device [claims a device per worktree](https://github.com/callstack/agent-device/blob/main/README.md) and can release stale claims. Claude Code Desktop shows the weak version: if your prompt names a simulator that another session uses, [Claude uses it anyway](https://code.claude.com/docs/en/desktop-ios-simulator).

| Resource | How many at once | If busy |
| --- | --- | --- |
| Simulator or emulator | Several, limited by memory. Claude Desktop uses [about one per 8 GB](https://code.claude.com/docs/en/desktop-ios-simulator) | Start another, then wait |
| Desktop | One per logged-in user | Wait. Document 12 may offer more |
| Safari automation | One per Mac | Wait |
| Real phone | One | Wait |
| GPU | One job by default | Wait |
| Processor and disk | Shared | Limit heavy builds, such as two at once |

The daemon that owns the thing keeps the leases. A lease has a holder (chat and machine), a purpose, a start and an end. It is renewed while the task works, and ends with the task, a crash or a timeout. **The person comes first:** taking over the desktop pauses the agent. Show both sides: "Used by *Fix total* on build-01 since 14:02", and "Waiting for iPhone 17 · 2nd in line".

## 7. What existing products do

| Product | Across machines today | Learn from it |
| --- | --- | --- |
| **T3 Code** | One-way [links with five levels](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/remote-access.md) that do not chain and end after 30 idle days. Delegation, moving a chat, device panel | Closest to this product. See below |
| **Codex** | [Hands off a chat with its Git state](https://learn.chatgpt.com/docs/remote-connections) between a computer and an SSH host. Phone access through a relay | Moving a chat is not delegating. The original agent should stay |
| **Claude Code** | Sessions can [message sessions on your other machines](https://code.claude.com/docs/en/cross-session-messaging), through Anthropic. A message never counts as your consent. Text only, no files. A [simulator panel](https://code.claude.com/docs/en/desktop-ios-simulator), for local sessions only | Copy the consent rule word for word |
| **Cursor (Grok Build)** | [Your machine as a worker](https://docs.grok.com/build/agents-window/cloud-agent/self-hosted/my-machines), with optional computer use. The agent itself runs in the vendor cloud | Clear refusal when machine and repository do not match |
| **Orca** | [`worker-start --on <server>`](https://github.com/stablyai/orca/blob/495b5cfa7ad0671f9ea15d654764478b3632e119/src/cli/skills/guides/orchestration/references/placement-and-remote.md). New worktrees start from the default base branch | Only the coordinator places work. A worker may not send work on |
| **Paradev (Superset)** | [Agents and workspaces on a chosen host](https://github.com/superset-sh/superset/blob/e5e4d9a1661d3332a766e542e892797e5368b5b9/apps/docs/content/docs/orchestration.mdx) through its relay. A computer skill with Cua Driver | "Done or blocked" as a structured ending |
| **Simlock** | [A pool of simulators and phones behind one address](https://incubator.callstack.com/simlock/) | Leases, queues, "can never work" against "busy" |

### T3 Code in detail

**Good, copy it**

- The Device panel sits beside the chat. Its first-run setup checks iOS and Android tools and asks if agents may control devices. A platform that cannot work [gives a reason](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/contracts/src/device.ts).
- Agents get four small tools: [list, open, screenshot, close](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/server/src/mcp/toolkits/device/tools.ts). `device_open` returns a command that is tied to that device, so an agent cannot tap the wrong one by accident.
- The agent is told [not to go around the tool](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/provider-core/src/server/orchestrationInstructions.ts) with `simctl` or `adb` for taps, but may use them for builds.
- The target machine enforces the link level. Below full access, a linked agent can change only chats that it started.
- Starting a task returns at once, and the end of the child wakes the parent.

**Gaps we can fill**

- **Delegated code.** A remote worktree [starts from the target's default branch](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/subagents.md), and you give the agent "a patch or a commit it can fetch". The snapshot method exists there, but only for moving a whole chat.
- **Machine choice.** I found processor and memory per machine, and devices per device host. I found no single list of abilities.
- **Device hosts and linked machines are two separate settings.** A user with one Mac mini must understand both. We should have one machine with abilities.
- **Proof.** I found no result object that binds a verdict, images and a version. That is an opportunity, not a proven gap.

## 8. Recommendation

### The three to support first

**1. Check an iOS app on another Mac**

- Snapshot transfer between daemons, with the "stays behind" list.
- Abilities: system, Xcode, iOS Simulator.
- A lease on the simulator, with a queue.
- `run_check` and `delegate_task`, both returning the same result object.
- Result card with facts, judgement, images, logs and version.
- Setup page for the Mac: Xcode, runtime, stay logged in, sleep off, automation password.

**2. Run a build or test on another system**

- The same snapshot, `run_check` and result card, without simulator or images.
- Approval of a check once per link, and again when it changes.
- Limit on builds at once, stop, and a live log.

**3. Check a web page in real Safari and an iPhone simulator**

- Port forwarding for the length of the task.
- Abilities: browsers, plus the simulator lease from 1.
- Before and after images with machine, browser version and size.

**Build order: 2, then 1, then 3.** Case 2 proves the transport with the fewest unknowns. Case 1 is the one to show people.

### Test before design is final

1. Boot, tap and capture a simulator with the screen locked, and with nobody logged in, from our own daemon.
2. Snapshot of a real project with a submodule, LFS and new files.
3. The same check started by Claude Agent, Codex and OpenCode.

### Leave out for now

- Live video and remote tapping in the first version. Screenshots and a recording are enough proof.
- Real phones, release signing, pools of machines, and cloud devices.
- File sync between machines.
- Automatic balancing between machines. Choose by ability only.
- Work that chains from machine to machine.
- Personal accounts: mail, messages, shopping, banking.

## 9. Storyboard for case 1

One story in six moments. Names and numbers are examples. The approval and result cards follow [08-chat-experience.md](08-chat-experience.md).

**The story:** on `build-01`, Claude Agent fixes a checkout total that is cut off on small iPhones. `build-01` cannot build iOS apps.

### Moment 1. The agent picks a machine

Chat on `build-01`, still running. A new row appears in the transcript.

```text
 fix-total · build-01 · Claude Agent                             Working 4m

 The total now wraps instead of being cut off. I can't build iOS apps
 on build-01, so I'll check it on a Mac.

 ┌ Check on mac-mini ─────────────────────────────────────────────┐
 │ Build, run tests and look at Checkout on iPhone SE              │
 │ Chosen because it has Xcode 27.2 and iOS Simulator    [Change]  │
 └────────────────────────────────────────────────────────────────┘
```

"Change" opens the list: `mac-mini · Ready`, `This Mac · No iOS Simulator`, `homelab · Linux`.

### Moment 2. First time only: approve the check

The request card is docked on the composer.

```text
 Allow build-01 to run this check on mac-mini?

 xcodebuild test -scheme Acme -destination "iPhone SE"
 This runs build scripts from acme-ios as the user "agent" on mac-mini.

 Sending     fix-total, 3 changed files, 1 new file
 Not sending .env.local (ignored by Git)

 1  Allow once
 2  Always allow this check from build-01
 3  Deny
```

Small text under option 2: "Asks again if the check changes."

### Moment 3. The Mac works

The row grows. The panel on the right shows the latest image from the simulator, marked with its age.

```text
 Check on mac-mini                                         2m 10s   [Stop]
 ✓ Received the exact version     a41c9e2 + 4 uncommitted files
 ✓ Built                          Xcode 27.2
 ✓ Tests passed                   48 of 48
 ● Looking at Checkout            iPhone SE · iOS 27.2

 Right panel:  iPhone SE on mac-mini · image from 6 s ago
```

Variant, simulator busy: "Waiting for a simulator · Used by *Onboarding* on This Mac · 1st in line".

### Moment 4. The Mac finds a problem

```text
 Checked on mac-mini                                              Failed
 iPhone SE · iOS 27.2 · version a41c9e2 + 4 uncommitted files

 [ image 1 ]   [ image 2 ]   [ image 3 ]

 Tests passed          48 of 48                                   Output
 What the agent saw    With large text, the total covers "Pay now".
                       Pin 1 on image 2

 build-01 is fixing this.                             Open chat on mac-mini
```

Tests passed, yet the verdict is *Failed*. This moment shows why someone has to look.

### Moment 5. Fixed and checked again

```text
 Checked on mac-mini · 2nd time                                   Passed
 iPhone SE and iPhone 17 · iOS 27.2 · version c07d5b1

 [ Before | After ]                                   Compare

 Tests passed          48 of 48                                   Output
 What the agent saw    Total and "Pay now" are both visible at the
                       largest text size.

 4 files changed                                       +18 −6    [Review]
```

Variant: "Checked an older version · 1 file changed since", with "Check again".

### Moment 6. The Mac cannot do it

The failure state matters most, because it will happen on day one.

```text
 Could not check on mac-mini
 Your code was not tested.

 iOS 27.2 Simulator is not installed on mac-mini.
 It has iOS 26.4.

 [ Use iOS 26.4 ]   [ Install iOS 27.2 on mac-mini ]   Skip the check
```

Other causes, same layout: "mac-mini is asleep. Last seen 14:02", "Xcode's licence has not been accepted on mac-mini", "mac-mini can't download the package acme-design. Its GitHub sign-in is missing".

**If only four are drawn:** 2, 3, 4 and 6.

## Not verified

- **Nothing was run.** Above all: our own daemon using a simulator with a locked screen or nobody logged in.
- **Simulator without login** rests on Simlock's documentation, not on Apple's.
- **Locked-screen rule for Mac UI tests** comes from a search summary of an Apple forum thread. The page refused my request (429).
- **Xcode's `mcp-server`:** whether it works with nobody logged in, on a real iPhone, or over SSH. The one-minute failure is one person's test.
- **Safari WebDriver** with a locked screen.
- **Nested virtualization** at any specific hosting company.
- **LFS transfer between daemons.** T3 Code sends only pointers. A direct copy of missing files is my proposal.
- **Mac app support in agent-device**: read in the docs, depth not checked. Compare with document 11 when it is ready.
- **`cmesh`**, described in a search result as handing tasks between machines over a tailnet, looks like the closest rival after T3 Code. Its repository returned "not found".
- **Frequency and effort scores** are estimates. I found no data on how often solo developers do these things.
- **T3 Code gaps** come from a targeted reading of docs and source, not from use. A feature may exist that I did not find.
- **Storyboard text** has not been tested with users. I did not check that iOS 27.2 supports iPhone SE; use another small model if not.

## Sources and versions

| Source | Commit or version | Date |
| --- | --- | --- |
| [pingdotgg/t3code](https://github.com/pingdotgg/t3code/tree/67949218eaacc114109c912010a1f775cc15f9b1) | `6794921` | 2026-12-31 |
| [callstack/agent-device](https://github.com/callstack/agent-device/tree/1630884055c0d07a7017b9da1dddb0cc124413a7) | `1630884` | 2026-12-31 |
| [getsentry/XcodeBuildMCP](https://github.com/getsentry/XcodeBuildMCP/tree/2998ac77ebbca59544e88a27f34bfb830db9d924) | `2998ac7` | 2026-10-22 |
| [mobile-dev-inc/Maestro](https://github.com/mobile-dev-inc/Maestro/tree/a5f62a7a0681501572fb69f066cb073fae677f12) | `a5f62a7` | 2026-12-30 |
| [appium/appium-xcuitest-driver](https://github.com/appium/appium-xcuitest-driver/tree/e309045b410be795bdf242442509bf24d074a85d) | `e309045` | 2026-12-31 |
| [facebook/idb](https://github.com/facebook/idb/tree/039320e96738cc18d42a16089a42ce31995815ca) | `039320e` | 2026-12-28 |
| [Genymobile/scrcpy](https://github.com/Genymobile/scrcpy/tree/04ef9f60945843dd14b3a10ae8c1c6d40d71a224) | `04ef9f6` | 2026-12-27 |
| [stablyai/orca](https://github.com/stablyai/orca/tree/495b5cfa7ad0671f9ea15d654764478b3632e119) | `495b5cf` | 2026-12-31 |
| [superset-sh/superset](https://github.com/superset-sh/superset/tree/e5e4d9a1661d3332a766e542e892797e5368b5b9) | `e5e4d9a` | 2026-12-30 |
| Apple, Android, GitLab, GitHub, Buildkite, Playwright, Simlock, Claude, Codex and Cursor docs | Live pages | Read 2026-12-31 |

Links to `main` or `master` can change. `automationmodetool` comes from the manual page on a Mac.

**Read these first**

1. [T3 Code: Devices](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/devices.md) and [Link another environment](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/remote-access.md). The nearest product.
2. [Simlock: Leases](https://incubator.callstack.com/simlock/docs/concepts/leases). How to share a device fairly.
3. [Claude Code: Test iOS apps in the simulator](https://code.claude.com/docs/en/desktop-ios-simulator). Good wording for consent.
