# First run: roles, setup and macOS permissions

Research date: 31 December 2026. Nothing was built or run, and System Settings was not opened. This report comes from reading source code, documentation and bug reports.

**How to read this.** Linked statements come from the linked source. **[Inference]** marks my own reasoning. Example machines are This Mac, build-01 (a Linux server) and mac-mini.

**Decided later.** Screen access is its own step in the onboarding, not a card at the end. People can skip it and turn it on later in Settings. The role names are approved, and both versions of the permission helper will be built. See the [plan](../README.md).

## Recommendation

1. **Ask one question on first run: will agents run on this computer?** Everything else is detected, or waits until it is needed.
2. **The drag animation has a limit you should know about.** macOS 27.3, released in December 2026, no longer accepts apps dropped into its privacy lists. The animation works on macOS 15 to 27.2. From 27.3, the same helper must show "click +, then choose the app".
3. **Build one helper with both versions.** Adapt [T3 Code's helper](https://github.com/pingdotgg/t3code/tree/f1f621b2e73ba77ad7c25002926b280ba6b5e955/apps/desktop/src/permissions). It is Electron and TypeScript, under the MIT licence. OpenBot's looks better, but its licence is noncommercial, so take the idea and not the code or artwork.
4. **Drag Cua Driver, not our app.** Cua Driver controls the screen, so it needs the permissions. It is also properly signed, so its permissions survive updates.
5. **Don't ask for screen access as a required step.** Offer it as an optional card at the end of setup, once computer use exists. A client-only computer never needs it.
6. **Sign our app with the same certificate from the first build.** Otherwise macOS can forget its permissions on each update.
7. **A single computer doesn't need Tailscale.** Ask for it when a second device joins.

## Roles

### What to call them

Ask "What will this computer do?" and show two choices:

| Choice | Description on screen | Small label |
| --- | --- | --- |
| **Run agents here** | Agents work on this computer, even when the app is closed. You can follow them from your other devices. | Server and client |
| **Only control other computers** | See and guide agents that run somewhere else. No agents run here. | Client only |

"Run agents here" is preselected, because it is the only choice that works with no other computer. "Server" and "client" stay as small labels, since the rest of the app uses them.

### What each role means

| | Server and client | Client only | Phone |
| --- | --- | --- | --- |
| Installed | App and server | App only | Web app on the Home Screen |
| Starts at login | Server yes, app optional | Nothing | Nothing |
| Runs agents | Yes | No | No |
| Shared settings | Keeps a full copy | Reads and changes them through a server **[Inference]** | Same as client only |
| Own settings, such as appearance | On this computer | On this computer | On the phone |
| Tailscale | Only with a second device | Yes | Yes |
| macOS permissions at first run | None. macOS may show its own notice about a background item | None | None |

**A client is not a spare copy of your configuration.** With one server and one client, losing the server loses the settings unless you have a backup. **[Inference]** The app should say this when it offers the backup.

### How other products explain it

| Product | How it handles roles | What to take from it |
| --- | --- | --- |
| [OpenBot](https://github.com/openbot-hub/openbot/blob/3d3b620f2fd04b8a0ff3a6686a5938ece98ae443/src/renderer/src/features/onboarding/InitialSetup.tsx) | "Use this computer" or "Connect to a host" | One question with two large choices |
| [T3 Code](https://github.com/pingdotgg/t3code/blob/f1f621b2e73ba77ad7c25002926b280ba6b5e955/apps/web/src/components/HostedEmptyState.tsx) | The local server can be turned off. The empty screen says "Your agents run on your computer. Start T3 Code there first." | Say what to do next when there is no server |
| [OpenCode](https://opencode.ai/docs/web/) | `opencode pair` prints a link and QR code that work once and expire in 5 minutes | Short-lived pairing codes |
| [Plex](https://support.plex.tv/articles/200264746-quick-start-step-by-step-guides/) | Separate server and player apps. You install the server first | Two apps add a step, so keep one |
| [Home Assistant](https://www.home-assistant.io/getting-started/onboarding/) | Create a new home or restore a backup. Setup resumes where you stopped | Resume, and offer restore early |
| [Syncthing](https://docs.syncthing.net/intro/getting-started.html) | No roles. Everything is a "device", local or remote | Name computers, not roles, after setup |
| [VS Code tunnels](https://code.visualstudio.com/docs/remote/tunnels) | A switch, "Turn on Remote Tunnel Access". It stops with VS Code unless installed as a service | A role can be a switch in Settings |
| Tailscale | No roles. Every device joins the same network **[Inference]** | No "main" computer |

### Changing the role later

Put one switch in **Settings > This computer: Run agents here**.

- **Turning it on** installs the server and starts it. If you already have other servers, one of them approves this computer.
- **Turning it off** lists what will stop: running sessions, schedules, desktops and links. The choices are **Turn off when agents finish**, **Stop now** and **Cancel**.
- **Sessions stay on disk.** They become unavailable, not deleted, and come back when you turn the server on. Deleting them is a separate action.
- **The last server gets a stronger warning.** No other computer holds a live copy of the settings, so offer a backup first.

## The flow in each case

### 1. First computer, as a server

1. **Choose the role.** "Run agents here" is already selected.
2. **See what was found.** The app looks for agents and shows whether each is signed in. Both `claude auth status` ([docs](https://code.claude.com/docs/en/cli-reference)) and `codex login status` ([docs](https://learn.chatgpt.com/docs/cli/reference)) report this through their exit code.
3. **Choose a folder and write the first task,** on the same screen.

That is two screens. Tailscale, notifications, screen access and the recovery kit are not in the way.

Without a paid Apple account there is an extra step before all this. macOS blocks a downloaded app that Apple has not checked, and you must choose [Open Anyway](https://support.apple.com/en-us/102445) in System Settings. An app built on the same Mac normally avoids this **[Inference]**.

### 2. First computer, client only

1. **Choose the role.**
2. **Look for servers.** The app reads [`tailscale status --json`](https://tailscale.com/docs/reference/tailscale-cli) and asks each online device if it runs ADE **[Inference: we build this]**.
3. **If one is found,** select it and approve this computer there.
4. **If none is found,** offer three choices: set up another computer over SSH, run agents here instead, or look again.

Never end on an empty session list.

### 3. Another computer joins

1. **Choose the role.** If the app finds an existing ADE server, it names it: "Found mac-mini. Join it?"
2. **Compare a short code** and approve on a computer that already belongs to the group.
3. **Done.** Shared settings copy over. Show which agents still need sign-in, because sign-ins belong to each computer.

Being on the same tailnet is not enough to join. Otherwise any device on it could read shared settings. **[Inference]**

**A Linux server with no screen** is set up from another computer over SSH, as in [report 04](04-remote-servers.md). It needs no macOS permissions. The computer that installs it also approves it.

**A Mac with no monitor** can be set up over SSH too, except for screen access. Someone must connect once with Screen Sharing and approve it. Even managed company Macs [can't allow Screen Recording remotely](https://github.com/apple/device-management/blob/release/mdm/profiles/com.apple.TCC.configuration-profile-policy.yaml), only deny it. The user must also stay logged in.

### 4. Phone

1. On a computer, open **Add a phone** and scan the QR code.
2. If the page doesn't open, install Tailscale on the phone and sign in to the same network.
3. In Safari, choose **Share > Add to Home Screen**, then open ADE from there.
4. Type the code shown on the computer.

Pair inside the Home Screen app, as it may not share Safari's storage **[Inference]**. Ask about notifications after the first session is open. On an iPhone, web notifications work only [from the Home Screen, after you tap a button](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/).

### Rules for every case

- **Tailscale has four useful states:** not installed, signed out, stopped, and running. Its [`BackendState`](https://pkg.go.dev/tailscale.com/ipn/ipnstate) value separates the last three. Show one button for each.
- **"Skip for now" is on every step** except the role. Skipping leaves a card in **Settings > Finish setup**, not repeated pop-ups.
- **Closing the app is safe.** Each finished step is saved, and setup resumes there.
- **No agent found?** Offer to install one, or continue without.

### When to offer the recovery kit

Not during the first run. With one computer and no secrets, there is little to recover. Offer it at the first of these moments:

- a second server joins
- you create the first shared secret
- you turn on a backup

If you choose **Later**, keep one quiet line in Settings: "No recovery kit yet". A user who chose to restore a backup needs the kit at once, so the role screen has a small **Restore from a backup** link.

## When to ask for permissions

Apple's advice is clear. Ask [only when the app clearly needs access](https://developer.apple.com/design/human-interface-guidelines/privacy), and avoid asking at launch unless the app can't work without it. Onboarding should be [fast and optional](https://developer.apple.com/design/human-interface-guidelines/onboarding), with other setup postponed. If you explain before a system prompt, use one button named "Continue", not "Allow".

| Moment | What to ask |
| --- | --- |
| First run | Nothing |
| End of setup, optional card | Screen access for computer use, once that feature exists |
| First task finishes, or first needs an answer | Notifications |
| First use of dictation | Microphone |
| An agent first contacts a device at home | macOS asks for Local Network itself |
| macOS refuses a file | Explain, and offer Full Disk Access as the last option |

OpenBot also works this way. Its [changelog](https://github.com/openbot-hub/openbot/blob/3d3b620f2fd04b8a0ff3a6686a5938ece98ae443/CHANGELOG.md) and code show no required permission step in the main first run. Screen access appears in Settings and as a compact section on one setup screen.

## Permission table

"Drag" means that you can drop an app into the list in System Settings.

| Permission | Needed for | Drag, macOS 15 to 27.2 | macOS 27.3 and later | How to check it | Restart |
| --- | --- | --- | --- | --- | --- |
| **Accessibility** | Clicks and typing | **Yes** | Click +. Renamed "System & App Protection Override" | `AXIsProcessTrusted`, or the driver's status command | [No](https://github.com/arpitagarwal1301/PermissionPilot/tree/903586d6f345d8fe3f1b8287b4309c3efe05f344) |
| **Screen Recording** | Seeing the screen | **Yes** | Click + | `CGPreflightScreenCaptureAccess`, or the driver | Sometimes |
| **Full Disk Access** | Protected folders | **Yes** | Click +. The link opens only the main Privacy page | No API. Try to read a protected file | Usually |
| **Developer Tools** | Running unsigned local programs | Probably | Not checked | Not found | Not checked |
| **Automation** | Controlling one named app | No, a prompt for each app | Same | Only by trying | Not checked |
| **Notifications** | Alerts | No, a prompt | Same | Yes, through macOS's notification settings | Not checked |
| **Local Network** | Devices at home | No, a prompt | Same. + and - buttons since 27.2 | [No API](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy) | Not checked |
| **Microphone** | Dictation | No, a prompt | Same | [`getMediaAccessStatus`](https://www.electronjs.org/docs/latest/api/system-preferences) | If changed after a refusal |
| **Background item** | Server at login | No, allowed by default | Same | [`SMAppService` status](https://developer.apple.com/documentation/servicemanagement/smappservice/register()) | Not checked |

**Evidence for "drag".** Apple only documents the [+ button](https://support.apple.com/guide/mac-help/change-privacy-security-settings-on-mac-mchl211c911f/mac). Dropping an app was never an official method, but shipping apps rely on it for the first three rows.

**Evidence for 27.3.** Apple announced [a single method: choosing the app from a list](https://developer.apple.com/news/?id=oqng0zjk). [A tester](https://wheelclick.app/learn/system-app-protection-override) and [a Mac developer](https://mjtsai.com/blog/2026/11/17/full-disk-access-in-macos-27-3/) report that dropping does nothing. A [T3 Code bug report](https://github.com/pingdotgg/t3code/issues/68569) says the same for all three lists on 27.3.1, even with apps dragged from Finder.

### Which program needs it

- **Accessibility and Screen Recording: `CuaDriver.app`.** Neither our app nor our server needs them. Check with `cua-driver permissions status --json`, which [never shows a prompt](https://github.com/trycua/cua/blob/1e5c874b18e3ce909d34bfbdcab45f8138642be4/libs/cua-driver/rust/Skills/cua-driver/MACOS.md). Electron's own check would answer for the wrong app.
- **Files: whichever program macOS holds responsible.** This can surprise you. One report found that macOS checked [Claude Code's own app bundle](https://github.com/pingdotgg/t3code/pull/58531), not the app that started it. Keep projects outside Desktop, Documents and Downloads to avoid the problem **[Inference]**.
- **Microphone and notifications: our app.**
- **Local Network: usually our server.** macOS exempts system daemons, but not agents that start at login. Tailscale addresses should not trigger the prompt, because Apple's definition leaves out VPN connections **[Inference]**.

### Links to the right page

These open System Settings directly. Apple does not document them, so always show the page's name in text too.

| Page | Link |
| --- | --- |
| Accessibility | `x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility` |
| Screen Recording | Same, ending in `?Privacy_ScreenCapture` |
| Full Disk Access | Same, ending in `?Privacy_AllFiles` |
| Microphone, Automation, Developer Tools | Same, ending in `?Privacy_Microphone`, `?Privacy_Automation`, `?Privacy_DevTools` |
| Login items | Use Apple's [`openSystemSettingsLoginItems()`](https://developer.apple.com/documentation/servicemanagement/smappservice/opensystemsettingsloginitems()) |
| Local Network | No confirmed link. Open Privacy & Security and explain the rest |

I found these names inside macOS 26.5's own files, and OpenBot or T3 Code use the first three. I did not open any link, and I did not test macOS 15.

### What happens when our app updates

macOS remembers an app by a rule in its signature, called the [designated requirement](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements).

| Signature | After an update | Cost |
| --- | --- | --- |
| Ad hoc (no certificate) | macOS sees [a different app](https://developer.apple.com/forums/thread/795739), and asks again | Free |
| Self-signed certificate | The rule stays the same, so permissions should remain | Free. Losing the certificate means asking again |
| Free Apple certificate | Should remain **[Inference]** | Free. It may put your Apple account name in every public build |
| Developer ID | Remains. Also removes the "Open Anyway" step | 99 USD a year |

Start with a self-signed certificate. Apple says parts of macOS that only need a stable signature [accept one by default](https://developer.apple.com/library/archive/technotes/tn2206/_index.html). Two things may still fail without an Apple certificate. Electron needs [a signed app for notifications](https://www.electronjs.org/docs/latest/api/notification), and reports disagree on whether self-signed is enough. Local Network is also unreliable for ad hoc apps.

## How the drag animation works

### OpenBot, step by step

Links go to commit `3d3b620`.

1. You select a missing permission. OpenBot [opens the matching page](https://github.com/openbot-hub/openbot/blob/3d3b620f2fd04b8a0ff3a6686a5938ece98ae443/src/main/mac-permission-urls.ts) and then shows its helper.
2. **It finds the System Settings window.** It asks macOS for [the list of windows](https://github.com/openbot-hub/openbot/blob/3d3b620f2fd04b8a0ff3a6686a5938ece98ae443/src/main/mac-system-settings-window.ts) and checks that the owner really is System Settings. Reading window positions needs no permission.
3. **It places [two windows](https://github.com/openbot-hub/openbot/blob/3d3b620f2fd04b8a0ff3a6686a5938ece98ae443/src/main/main-window.ts).** A small panel at the bottom holds the app's icon. A transparent window over the list shows a target, a dotted trail and a robot hand that carries the icon, in a 3.2-second loop. Clicks pass through it.
4. **It follows System Settings** by checking its position every 180 ms. It hides if another window or page is in front.
5. **You drag the icon.** The [panel](https://github.com/openbot-hub/openbot/blob/3d3b620f2fd04b8a0ff3a6686a5938ece98ae443/src/main/computer-use-permission-help-window.ts) starts a real file drag with Electron's `startDrag`. It carries the app's file address, as if you dragged the app from Finder.
6. **It notices the change** by [checking each second](https://github.com/openbot-hub/openbot/blob/3d3b620f2fd04b8a0ff3a6686a5938ece98ae443/src/renderer/src/features/computer-use/ComputerUsePermissionHelp.tsx), then says "is on" and shows **Done**.
7. **If it doesn't work,** a **Reset entry** button clears the old permission and opens the page again. A separate message asks for a restart when macOS still blocks clicks.

OpenBot starts Cua Driver inside its own app, so the permission goes to OpenBot. It supports macOS 13 and later. I found no handling for an app that was moved after the permission was given.

**On macOS 27** it hides the animation for Accessibility, but the text [still tells you to drag](https://github.com/openbot-hub/openbot/blob/3d3b620f2fd04b8a0ff3a6686a5938ece98ae443/src/renderer/src/features/computer-use/ComputerUsePermissionHelp.tsx). From the code, that instruction fails on 27.3. I did not see it run.

**Licence:** [PolyForm Noncommercial 1.0.0](https://github.com/openbot-hub/openbot/blob/3d3b620f2fd04b8a0ff3a6686a5938ece98ae443/LICENSE). Our repository is MIT, which allows commercial use, so its code can't go in.

### Other implementations

| Project | Licence and state | Use it? |
| --- | --- | --- |
| [T3 Code](https://github.com/pingdotgg/t3code/tree/f1f621b2e73ba77ad7c25002926b280ba6b5e955/apps/desktop/src/permissions) | MIT, updated daily | **Yes, as our starting point.** Same Electron method, no extra native code, no looping animation |
| [PermissionFlow](https://github.com/jaywcjlove/PermissionFlow/tree/64ccfc2acb9585681cdb30281d9dd057f39e027f) | MIT, active, Swift | For ideas. It already has a 27.3 guide |
| [PermissionPilot](https://github.com/arpitagarwal1301/PermissionPilot/tree/903586d6f345d8fe3f1b8287b4309c3efe05f344) | MIT, active, small, Swift | For its notes on each macOS version |
| [permission-flow](https://github.com/EzraEllette/permission-flow/tree/38a64e3704aa32e692bab95cffe704859e191a51) | MIT, Rust and Tauri | No. It needs Swift tools, and I found no 27.3 handling |
| [Permiso](https://github.com/zats/permiso/tree/77afe0eb5251d6da8756aac1b24e3c01c1433f87) | **No licence** | No. Its README credits OpenAI's Codex app for the idea |

I found no ready-made npm package for Electron.

### How to build ours

1. **Copy T3 Code's window tracker and panel,** and keep its MIT notice. It uses a small script run by macOS's own `osascript` to find the window, so it needs no native module.
2. **Change the dragged file** to `/Applications/CuaDriver.app`. `startDrag` accepts any file path.
3. **Add our own animation** in a second transparent window that ignores the mouse.
4. **Choose the mode by full version number,** not only "27". Before 27.3, show the drag. From 27.3, show the + guide.
5. **In the + guide, stay out of the way.** Put the panel over the System Settings sidebar, so it doesn't cover the + button. T3 Code's [open fix](https://github.com/pingdotgg/t3code/pull/70281) does this. Hide it while a dialog is open.
6. **Check the driver's status each second** while the helper is open, and stop after it closes.

**The steps on 27.3** are longer. You click +, choose the app, choose how much it may control, then enter your password. Apple offers [chosen apps only, or everything](https://support.apple.com/en-us/149699), and "Ask First" or "At Any Time". Cua Driver's guide uses [Choose Apps](https://github.com/trycua/cua/blob/1e5c874b18e3ce909d34bfbdcab45f8138642be4/libs/cua-driver/rust/Skills/cua-driver/MACOS.md), the narrower option. An unattended mac-mini needs "At Any Time", since nobody is there to answer **[Inference]**. For This Mac, suggest "Ask First".

## Accessibility

- **Dragging must never be the only way.** [WCAG 2.2](https://www.w3.org/WAI/WCAG22/Understanding/dragging-movements.html) asks for an alternative that needs no dragging. Offer **Show in Finder** and written steps for the + button.
- **Keyboard:** the panel's app card is a button. Return shows the app in Finder. Escape closes the helper, and focus returns to ADE.
- **VoiceOver:** hide the animation from it. Announce the page name, the steps, and "Screen Recording is on". The panel appears over another app, so also keep the steps in the main ADE window.
- **Reduced motion:** show a still arrow and target. Electron reports this setting through `getAnimationSettings()`.

## When something goes wrong

| Problem | What the app does |
| --- | --- |
| You refuse or close the page | Mark it "Off". Everything else keeps working. Don't ask again until you use the feature |
| Permission looks on, but doesn't work | Offer **Reset and try again**, for Cua Driver only, after a confirmation |
| Restart needed | Restart Cua Driver, not the ADE server, so sessions continue |
| The app is running from Downloads or a disk image | Offer to move it to Applications before any permission |
| System Settings can't be found, or its layout changed | Close the overlay. Show written steps and **Open System Settings** |
| Cua Driver is not installed | Install it first, with its own setup window turned off |
| Permission is for the wrong app | The driver reports who holds it. Restart it as its own app |
| Background item is turned off | "Agents stop when you log out. Turn on ADE in Login Items." |
| Setup is for another Mac | Explain that a person must approve it on that Mac, for example with Screen Sharing |

An agent must never click through these screens, even if it already controls the computer.

## Smallest first version

1. Role question, with "Run agents here" selected.
2. Agent detection and sign-in status.
3. Folder and first task.
4. **Settings > This computer**, with the role switch and "Finish setup".
5. A stable signing certificate.

**Second, with the second computer:** Tailscale states, finding servers, joining by code, the "no server yet" screen, and the recovery kit offer.

**Third, with the phone:** QR pairing and notifications.

**Fourth, with computer use:** the permission helper, both modes together. Don't build it earlier, because nothing would use the permission. Check the macOS version on mac-mini first. If both Macs are on 27.3 by then, build only the + guide.

## Mockup briefs

### 1. Choose the role (1440x900)

Centred content on an empty window, with no sidebar. Two large choices, the first selected.

- Title: **What will this computer do?**
- **Run agents here** · "Agents work on this computer, even when the app is closed. You can follow them from your other devices." · label "Server and client"
- **Only control other computers** · "See and guide agents that run somewhere else. No agents run here." · label "Client only"
- Below: "You can change this later in Settings."
- Button: **Continue** · Link: **Restore from a backup**
- State to draw: ADE already found. Banner: "Found mac-mini on your network. This computer can join it."

### 2. Ready to start (1440x900)

- Title: **This Mac is ready**
- List: "Claude · Signed in" · "Codex · Not signed in · **Sign in**" · "OpenCode · Not installed · **Install**"
- Field: "Folder" · **Choose folder**
- Composer: "What should the agent do first?" · **Start**
- Quiet cards below: "Add a phone or another computer" · "Let agents use this Mac's screen"
- Link: **Skip for now**
- States to draw: no agent found ("Install an agent to start. You can also skip this and look around."), and still checking.

### 3. Client only, no server yet (1440x900)

- Title: **No computer is running agents yet**
- Text: "This Mac only controls other computers, so it needs one to connect to."
- Choices: **Set up another computer** "Install ADE on a Mac or Linux computer over SSH." · **Run agents here instead** · **Look again**
- Status line: "Tailscale is connected. 3 devices checked."
- States to draw: "Tailscale is signed out. Sign in to find your computers." · **Open Tailscale**. And "Tailscale is not installed." · **Get Tailscale**.

### 4. Permission helper (1440x900)

System Settings in the middle, with our panel attached to it. Draw two states side by side.

**A. macOS 27.2 and earlier.** Panel at the bottom of the list, animated icon moving up into it.

- Title: **Let agents see this Mac's screen**
- Text: "Drag Cua Driver into the list above, then turn it on."
- Card: Cua Driver icon and name · **Show in Finder**
- Progress: "1 of 2: Screen Recording" · Close button

**B. macOS 27.3 and later.** Panel over the sidebar, still arrow pointing towards the +.

- Text: "1. Click + below the list. 2. Choose Cua Driver. 3. Enter your password."
- Link: **Which option should I choose?**

Finished state for both: "Screen Recording is on" · **Next: Accessibility**.

### 5. Join from a phone (393x852)

- Title: **Connect to This Mac**
- Text: "Type the code shown on your computer."
- Six large boxes · **Connect**
- Below: "This phone can follow and guide agents. No agents run on it."
- States to draw: opened in Safari ("Add ADE to your Home Screen first. Tap Share, then Add to Home Screen."), wrong code ("That code didn't work. Check it, or make a new one on your computer."), and connected ("You're connected. Get a notification when an agent needs you?" · **Turn on notifications** · **Not now**).

## Conflicts with earlier decisions and reports

| Source | It says | This report |
| --- | --- | --- |
| [Plan](../README.md) | Onboarding shows how to drag the app into the list | True up to macOS 27.2 only. The app to drag is Cua Driver, not ADE |
| [Plan](../README.md) | Every machine keeps a full copy of shared settings | Every *server* does. Client-only computers and phones do not |
| [18](18-shared-configuration.md) | The first machine shows the recovery kit at once | Offer it with the second server, first shared secret or backup |
| [15](15-multiplatform-and-speed.md) | Signing is part of the paid account decision | A free, stable certificate is needed from the first build |

## Decisions for you

1. Is screen access an optional card at the end of setup, or a required step? I recommend the optional card.
2. Do you accept a "click +" guide on macOS 27.3 and later?
3. Is a self-signed certificate acceptable for now?
4. Can the recovery kit wait until the moments above?
5. Are the two role names right?

## Not verified

- **No animation or permission was tested on a device.** Behaviour comes from code and other people's reports.
- **Permissions surviving updates with a self-signed certificate.** Apple's documents support it, but I found no independent test. This is the riskiest assumption for our own app.
- **Notifications from a self-signed app.** Reports conflict. Test this early.
- **Dragging another app's bundle** (Cua Driver) from our window. The code allows it.
- **Links on macOS 15**, and any Local Network link.
- **Developer Tools** accepting a dropped app.
- **The macOS version on mac-mini**, which decides the mode it needs.
- **OpenCode's command for checking sign-in.**
- **Free Apple certificate:** how long it lasts for a Mac app, and what it reveals.

## Sources

Links are inline and were read on 31 December 2026. Source code was read in part, at these commits:

| Project | Commit |
| --- | --- |
| OpenBot | `3d3b620f2fd04b8a0ff3a6686a5938ece98ae443` |
| T3 Code | `f1f621b2e73ba77ad7c25002926b280ba6b5e955` |
| Cua | `1e5c874b18e3ce909d34bfbdcab45f8138642be4` |
| PermissionFlow | `64ccfc2acb9585681cdb30281d9dd057f39e027f` |
| PermissionPilot | `903586d6f345d8fe3f1b8287b4309c3efe05f344` |
| permission-flow (Rust) | `38a64e3704aa32e692bab95cffe704859e191a51` |
| Permiso | `77afe0eb5251d6da8756aac1b24e3c01c1433f87` |
| Electron | `54b8578b4db6f629df14f2ee884235863ef710c8` |
