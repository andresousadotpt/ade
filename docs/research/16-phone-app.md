# Phone app: what it should do, screen by screen

Date: 2026-12-31. iPhone first, then Android. This builds on [07-chat-protocol.md](07-chat-protocol.md) (what agents send), [08-chat-experience.md](08-chat-experience.md) (request cards, result card, images), [13-computer-use-experience.md](13-computer-use-experience.md) (desktops) and [14-cross-machine-use-cases.md](14-cross-machine-use-cases.md). The technology choice is in a separate report.

## Summary

**The idea.** The phone is where you unblock agents, not where you program. It must answer three questions quickly: who needs me, what exactly do they want, and did it work?

1. **Three tabs: Sessions, Issues, Servers.** The app opens on Sessions, with "Needs you" at the top. Usage and settings sit inside Servers. The marketplace and the server map stay on the desktop.
2. **One request card, docked at the bottom**, with the agent's own button labels stacked for the thumb. It always names the server and shows the full command.
3. **Nothing is approved from the lock screen in the first version.** A notification offers **Reject**, and a tap opens the full request. Face ID guards the few answers that are hard to undo.
4. **Each daemon sends its own notifications straight to Apple.** No relay and no company server. The text is encrypted for the phone. This needs a paid Apple Developer account, 99 USD a year.
5. **Use the Tailscale app, not an embedded client.** Notifications arrive without Tailscale, but opening or answering anything needs it. The app must say so plainly.
6. **Results are read as pictures first, then checks, then the diff.** Code wraps by default and shows one file at a time.
7. **A desktop is view only until you take control.** Then the screen works as a trackpad, not as direct touch.
8. **Worth building early:** voice, camera, share sheet, and a "New session" shortcut. **Next:** a Live Activity for one session that you choose to follow. **Later:** widgets and an Apple Watch app.
9. **Left out:** editing code, an interactive terminal, the marketplace, installing servers, server links, and looser permission modes.

**The main limit.** iOS stops an app's live connection soon after you leave it. The app is therefore a viewer that catches up when opened, and a push is the only dependable way to reach you.

**How to read this.** Linked statements come from the linked source. Sections called "Recommendation" are my opinion. **[Inference]** marks a technical conclusion that no source states. "(seen)" means I looked at a screenshot on Mobbin. No product was run.

---

## 1. Jobs

### What others offer on a phone

| Product | From the phone | Kept elsewhere |
|---|---|---|
| [Codex in ChatGPT](https://learn.chatgpt.com/docs/remote-connections.md) | Start and continue chats on a connected computer, steer, answer questions, approve, read diffs, tests, terminal output and screenshots, switch computers | Setup starts on the computer |
| [Claude app, Remote Control](https://code.claude.com/docs/en/remote-control.md) | Continue or start sessions, answer, attach photos, get a push when the agent finishes or needs a decision | [Bypass permissions can't be selected](https://code.claude.com/docs/en/mobile.md#limitations), and terminal-only commands don't work |
| [Cursor mobile, docs now under Grok Build](https://docs.grok.com/build/agents-window/cloud-agent/mobile.md) | Start agents, follow, dictate, attach photos, review diffs and checks, merge | No editor, terminal or file browser. Secrets, MCP servers and rules are managed on the web |
| [GitHub Mobile](https://apps.apple.com/us/app/github/id1477376905) | Triage notifications, review and merge pull requests. [Live status of agent sessions](https://github.blog/changelog/2026-07-08-github-mobile-live-notifications-for-copilot-cli-sessions), including "Waiting for user input" | |
| T3 Code (source, `apps/mobile`) | Almost everything, including terminal, files, diffs, devices and pull requests. Its rule is that [every feature ships on every client](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/internals/18_client-parity.md) | Little |
| [Happy](https://github.com/slopus/happy) | The same sessions as on the desktop, end-to-end encrypted, on native iOS and Android apps | |
| [Termius](https://termius.com/blog/8-tips-for-using-ai-agents-on-mobile-in-termius) | A real terminal with an agent inside it | It has no request cards. You read the agent's own terminal screen |

[Omnara](https://github.com/omnara-ai/omnara) is no longer a match. Its README now describes a platform for running agents and mentions no phone app.

Two camps are visible. T3 Code copies the whole product to the phone. Codex, Claude and Cursor choose a set of jobs. With one developer building this app, the second camp is the only realistic one.

### Recommendation

| Rank | Job | How long it takes | First version |
|---|---|---|---|
| 1 | See who needs me | 2 seconds | Yes |
| 2 | Approve or reject one request | 5 to 30 seconds | Yes |
| 3 | Answer a question | 10 to 60 seconds | Yes |
| 4 | Check a result: pictures, checks, summary | 1 to 3 minutes | Yes |
| 5 | Steer or stop | 10 seconds | Yes |
| 6 | Start a task by voice, photo or issue | 1 minute | Yes |
| 7 | Read a small diff, comment, create a pull request, merge | 2 to 5 minutes | Yes |
| 8 | Look at an agent's desktop and do one small thing there | 1 to 2 minutes | View first, control next |

The ranking is my judgement. No source I found measures it.

**Leave out**

| Left out | Reason | What the phone shows instead |
|---|---|---|
| Editing code | A message to the agent is faster than a phone keyboard | "Ask for a change" on a line |
| Interactive terminal | Termius and Blink do it well, and it goes around every approval | Read-only output |
| Marketplace, connecting apps | Rare, and sign-in must often happen on the server's machine | "Linear needs you to sign in again", with "Do this on This Mac" |
| Installing a server, server links and map | Rare and risky | The list of servers and their state |
| Looser permission modes | A lost phone should not be able to remove protection. Claude blocks this too | A stricter mode can always be chosen |
| File browser, worktrees, themes, year in review | Not a job for one hand | Nothing |

---

## 2. Navigation

### What the sources say

- Apple: a tab bar is for [moving between sections, not for actions](https://developer.apple.com/design/human-interface-guidelines/tab-bars). Fewer tabs are easier, and an overflow "More" tab makes things hard to find.
- T3 Code uses one list of threads as its home, with a side column on wide screens. The [Working, snoozed and settled groups](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/mobile/src/features/home/HomeScreen.tsx) match the desktop.
- [Codex](https://mobbin.com/screens/760a26c6-bcae-480a-8757-7e58d975ea7b) (seen) puts the computer's name under the chat title. That one line answers "where is this running?".

### Recommendation

| Desktop | Phone |
|---|---|
| Session list, left sidebar | **Sessions** tab. All servers in one list |
| Issues and reviews | **Issues** tab. "Needs your review", "Assigned to you" and "Created by you" as filter chips |
| Servers | **Servers** tab: four rows with state and load |
| Usage | First card in Servers: the tightest limit only, "Claude weekly limit, 81% used". A tap opens limits and cost |
| Settings | Gear at the top right of Servers |
| Marketplace, projects, map | Desktop only. Projects appear as a filter |
| Right rail (changes, terminal, files, browser, agents) | One **Details** sheet, opened from the session's title |
| Two chats side by side | A row in the parent chat opens the child chat. Back returns |
| Hover and keys | Long press and swipe |

**Rules for one hand**

- **Everything you press often is in the bottom third.** "New session" is a round button above the tab bar, at the right.
- **The tab bar is hidden inside a session**, because the composer needs the bottom edge. This departs from Apple's advice to keep it visible. Its replacement is the Back button, which carries the number of other sessions that need you: "‹ 2".
- **After you answer a request**, a line offers the next one: "Next: Move invoices to the new API". It never opens by itself. Report 08 explains why an answer must not run into the next card.
- **Swipe left on a row** gives Settle and Stop. **Swipe never approves.** A swipe is too easy to do by accident.
- **Sort order** is the same as on the desktop: Needs you (oldest first), Done, Working, Settled.

**Details sheet:** "Changes, 3 files, +71 −12", "Images, 8", "Output", "Desktop", "Agents, 2", "Issue ACME-482", "Session settings".

---

## 3. Asking for permission

### What the phone systems allow

| Fact | Source |
|---|---|
| A notification button can be marked so that it works only on an unlocked phone. iOS then asks you to unlock | [Apple](https://developer.apple.com/documentation/usernotifications/unnotificationactionoptions/authenticationrequired) |
| Pressing a button starts the app in the background, without showing it | [Apple](https://developer.apple.com/documentation/usernotifications/handling-notifications-and-notification-related-actions) |
| A notification can have up to four buttons. Apple advises against buttons that only open the app, and prefers actions that destroy nothing | [Apple](https://developer.apple.com/design/human-interface-guidelines/notifications) |
| Apple says to avoid private information in notifications, and to show a harmless summary in Live Activities | [notifications](https://developer.apple.com/design/human-interface-guidelines/notifications), [Live Activities](https://developer.apple.com/design/human-interface-guidelines/live-activities) |
| Live Activity and widget buttons do nothing on a locked phone until you unlock it | [Apple](https://developer.apple.com/documentation/widgetkit/adding-interactivity-to-widgets-and-live-activities) |
| Android has the same kind of button, from Android 12 | [Android](https://developer.android.com/reference/androidx/core/app/NotificationCompat.Action.Builder#setAuthenticationRequired(boolean)) |
| Android can show a shorter public version on the lock screen | [Android](https://developer.android.com/develop/ui/views/notifications/build-notification#lockscreenNotification) |

### What others do

- **Codex** (seen): the question, the command in a grey box, **Approve**, **Always approve**, and a text field with **Deny** beside it ([screen](https://mobbin.com/screens/760a26c6-bcae-480a-8757-7e58d975ea7b)). The shape is right for a thumb. It does not name the server inside the card.
- **T3 Code** stacks full-width buttons. For very long text it shows the start and the end, and says how many characters in the middle are hidden ([source](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/mobile/src/features/threads/PendingApprovalCard.tsx)). I would never hide the middle, because that is where a bad command would hide.
- **Claude** can require a [trusted device](https://code.claude.com/docs/en/remote-control.md#trusted-devices): a sign-in not older than 18 hours, renewed with Face ID. It is off by default.
- In the T3 Code and Happy source I read, I found no approval buttons on notifications. I also found no Face ID step in T3 Code.

### Recommendation: what each place may show and accept

| Place | Shows | Accepts |
|---|---|---|
| Locked, previews hidden | "An agent needs you" | Nothing |
| Locked or unlocked, previews on | Session name, server, kind of request: "Wants to run a command" | **Reject**, after unlocking |
| The same, with "Show commands in notifications" on | The above plus the command, cut at 120 characters | **Reject**, after unlocking |
| Request card in the app | Everything | Every option the agent offers |
| Live Activity | State, time and step number | Nothing. A tap opens the session |
| Apple Watch, copied from the iPhone | The same text as the notification | **Reject** |
| Siri and Shortcuts | How many sessions need you | Never an approval |

**Why no "Allow" on the notification?** The tap that opens the card costs one second. In return you see the whole command, the folder, and whether it is still wanted. A command that is so safe that you would allow it unread belongs in the agent's "always allow" list instead. If this proves too slow in use, add a setting later for commands that fit completely in the notification.

**Which answers need Face ID**

| Answer | Face ID |
|---|---|
| Reject, stop, answer a question, allow a normal command or edit once | No, if the app was unlocked in the last 5 minutes |
| Any option that the agent marks as "always" | Yes |
| Deleting, force push, or a command on your list of sensitive words | Yes |
| Editing a secrets file, such as `.env.production` | Yes |
| Merge | Yes |
| Take control of a desktop | Yes |
| Let an agent use This Mac's real desktop | Not from the phone in the first version |

- Matching words such as `rm -rf` or `--force` may only **add** a Face ID step. It must never skip a question, since it can't judge what a command does. Report 13 uses the same rule.
- Fall back to the device passcode. Apple offers [one policy for both](https://developer.apple.com/documentation/localauthentication/lapolicy/deviceownerauthentication).
- **Make Face ID count on the server.** A Face ID check in the app alone protects only the screen. Instead, keep a signing key in the phone's [Secure Enclave](https://developer.apple.com/documentation/security/protecting-keys-with-the-secure-enclave) that works only [after Face ID or the passcode](https://developer.apple.com/documentation/security/secaccesscontrolcreateflags/userpresence). The daemon then checks the signature. **[Inference]** The signature should cover the request ID and a hash of the exact command, so that what runs is what you read.
- Report 04 explains the gap that remains: an agent that runs as the same user as the daemon could approve its own request.

**Reading a long command**

1. The card shows up to 6 wrapped lines, then "Show all 38 lines".
2. The full view uses the whole screen, wraps text, and numbers the lines.
3. The allow button stays grey until you reach the end: "Read to the end to allow". Reject always works.
4. Hidden and right-to-left characters are shown by name, as reports 07 and 08 ask.

**Reading a diff before approving:** the card shows the file names and the first 8 changed lines. "Open changes" shows every file. The same buttons stay at the bottom, with "1 of 3 files opened". If the agent sent only a path, the card says "Codex didn't send the change", and offers "Compare with Git".

**When an answer can't be delivered.** Never store an approval for later. Show "Not sent. hetzner-1 can't be reached", keep any typed text, and leave the request open. If another device was first: "Already allowed on This Mac at 14:02".

---

## 4. Notifications without a company server

### The rule that decides everything

Apple's push service, APNs, delivers only from a sender that [signs with your developer key](https://developer.apple.com/documentation/usernotifications/establishing-a-token-based-connection-to-apns). ntfy's author reached the same conclusion: instant push on iOS is ["impossible" without a central server](https://docs.ntfy.sh/config/#ios-instant-notifications). But for an app that you build yourself, **your own daemon can be that sender**. It needs outgoing internet access and nothing else.

### Options

| Option | Works when the app is closed? | Extra cost | Who sees what | Verdict |
|---|---|---|---|---|
| **Each daemon calls APNs directly** | Yes, usually at once. Apple calls it best effort | [99 USD a year](https://developer.apple.com/programs/whats-included/) for the developer account | Apple: device token, time, size, the server's address, and unencrypted parts | **Choose this** |
| One of your daemons sends for all | Yes, while that server is up | Same | Same | Adds one point of failure |
| Your own relay in a cloud, as [Happy](https://github.com/slopus/happy/tree/main/packages/happy-push-server) and [T3 Code](https://github.com/pingdotgg/t3code/tree/main/infra/relay) have | Yes | Same, plus hosting | The cloud host too | Needed when many people share one app. Not here |
| ntfy on your server | Yes, through ntfy.sh | None | ntfy.sh, Google and Apple see a [message ID and a hashed topic](https://docs.ntfy.sh/config/#ios-instant-notifications). The phone fetches the text from your server | **Good stopgap** before the app has push |
| Live connection over Tailscale | No. Only while the app is open | None | Nobody | Use it for the open app |
| [Background refresh](https://developer.apple.com/documentation/backgroundtasks/choosing-background-strategies-for-your-app) | Sometimes. The system decides when, for up to 30 seconds | None | Nobody | Only to freshen the list |
| [Silent push](https://developer.apple.com/documentation/usernotifications/pushing-background-updates-to-your-app) | Not guaranteed. Apple says not more than 2 or 3 an hour | As APNs | As APNs | Only to tidy up |
| [Local Push Connectivity](https://developer.apple.com/documentation/networkextension/local-push-connectivity) | Only on Wi-Fi networks you name, and Apple must grant the permission | As APNs | Nobody | No. It is made for places without internet |
| Live Activity updates | Yes, through APNs | As APNs | Apple reads the updated values **[Inference]** | Next phase, see section 7 |

**What to know about ntfy.** Its iPhone app is, in its author's words, ["very bare bones and quite frankly a little buggy"](https://docs.ntfy.sh/faq/). If the phone can't reach your server, you see only ["New message"](https://docs.ntfy.sh/known-issues/). That is exactly the case when Tailscale is off.

**What T3 Code does.** Alerts need its account and relay. [Direct pairing alone gives no push](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/remote-access.md#mobile-notifications), and thread titles, models and status go to the relay. Direct sending avoids both.

### Recommendation: direct and encrypted

1. **One key per server.** Apple now has [keys limited to chosen apps](https://developer.apple.com/documentation/usernotifications/establishing-a-token-based-connection-to-apns), up to 200 for production. Give each server its own. If `hetzner-1` is broken into, revoke only that key. A stolen key can send false notifications to this app if the thief also has the phone's token. It can't approve anything.
2. **Encrypt the text.** Apple tells developers to [encrypt sensitive data in the payload](https://developer.apple.com/documentation/usernotifications/generating-a-remote-notification). A small part of the app, the notification service extension, [decrypts it on the phone](https://developer.apple.com/documentation/usernotifications/modifying-content-in-newly-delivered-notifications) in about 30 seconds at most. The readable part says only "An agent needs you". That is also what appears if decryption fails.
3. **Put all the needed text in the push.** The limit is 4 KB. Do not make the phone fetch it, because Tailscale may be off.
4. **Send for four events only:** a question, a permission request, "your turn", and finished or failed. Questions and requests use the [Time Sensitive](https://developer.apple.com/documentation/usernotifications/unnotificationinterruptionlevel/timesensitive) level, which can pass through Focus. You can turn that off. "Finished" is a normal alert.
5. **Stay quiet when you are at the desk.** If the desktop app is in use, wait 60 seconds before you send. Claude Code also [skips the push while you type in the terminal](https://code.claude.com/docs/en/remote-control.md#mobile-push-notifications).
6. **One alert per request, no reminders.** Apple advises [against repeats](https://developer.apple.com/design/human-interface-guidelines/notifications).
7. **Never trust the notification list.** If the phone was offline, APNs normally [keeps only one notification per app](https://developer.apple.com/documentation/usernotifications/sending-notification-requests-to-apns). The app must ask every server when it opens.

**What leaves your machines:** to Apple, the phone's token, the time and size, the server's public address, the phrase "An agent needs you", and encrypted text. No code, command, project or session name is readable.

**Android.** The same plan works with Google's service, FCM. It has [no cost](https://firebase.google.com/pricing). Google says FCM [is not end-to-end encrypted by itself](https://firebase.google.com/docs/cloud-messaging/encryption), so encrypt here too, with data messages. Each daemon would hold a Google service credential. I did not check how narrowly that can be limited. Android also lets an app keep its own connection open with a [permanent notification](https://developer.android.com/training/monitoring-device-state/doze-standby), at a cost in battery.

**Other costs.** A free Apple account's installs [expire after 7 days](https://developer.apple.com/support/compare-memberships/). TestFlight builds last [90 days](https://developer.apple.com/help/app-store-connect/test-a-beta-version/testflight-overview).

---

## 5. Tailscale on a phone

| Topic | Fact | What the app does |
|---|---|---|
| **One VPN** | iOS and Android [run only one VPN at a time](https://tailscale.com/docs/reference/faq/other-vpns). Another VPN turns Tailscale off | Say "Tailscale is probably off" when every remote server fails at once |
| **Connecting by itself** | On iOS, Tailscale can [connect when something asks for a `*.ts.net` name](https://tailscale.com/docs/features/client/ios-vpn-on-demand), if its rule for that network is "Do Nothing" | Use full `.ts.net` names, never bare IP addresses. Setup offers this tip |
| **Other people's VPN rules** | Only one VPN app can have On Demand at a time, and connecting another one [switches it off for Tailscale](https://tailscale.com/docs/features/client/ios-vpn-on-demand#using-other-vpns) until you reconnect | Explain it once in Help |
| **Asleep** | The system suspends the app, so the live connection ends **[Inference]**. Tailscale itself runs as a separate system extension | On opening: show the saved list at once, then connect to all daemons at the same time |
| **Battery** | Tailscale calls drain a [known issue](https://tailscale.com/docs/reference/troubleshooting/mobile/battery-drains), mostly with an exit node. Its [public issue](https://github.com/tailscale/tailscale/issues/3363) was still open when I read it, with big iOS improvements reported in May 2024 | No background polling. Close connections when the app leaves the screen |
| **Expiry** | A device must sign in again after [180 days by default](https://tailscale.com/docs/features/access-control/key-expiry) | "Sign in to Tailscale again" as one possible cause |
| **Android** | [Always-on VPN](https://developer.android.com/develop/connectivity/vpn#always-on) keeps it connected | Suggest it in setup |

**Several daemons.** Each server has its own state, and one slow server never blocks the list. Rows from a server that can't be reached stay visible, in grey, with their age: "Last seen 2h". The list header says "3 of 4 servers" when one is missing.

**Off the tailnet**

- Notifications still arrive, because they travel over the normal internet.
- You can read everything that was saved on the phone. Keep the last 20 sessions, encrypted, without secrets.
- You can write a message, but Send says "Send when hetzner-1 is back" and you must press it again. Approvals are never kept.

**Embedded client or Tailscale app?**

| | Tailscale app | Embedded, such as TailscaleKit |
|---|---|---|
| Exists | Yes | Yes. Tailscale's own [Swift package](https://github.com/tailscale/libtailscale/tree/main/swift) builds for iOS |
| VPN slot | Takes it | Does not need it, because it runs [inside the program](https://github.com/tailscale/libtailscale) **[Inference]** |
| Set up | One more app | One more sign-in, and [one more device](https://tailscale.com/docs/features/tsnet) in your tailnet |
| Other uses | Preview pages in Safari and Termius work too | Only this app |
| Background | Runs by itself | Stops with the app **[Inference]** |
| Upkeep | None | A Go library in every build. Part of it is described as "experimental" |

**Recommendation:** start with the Tailscale app, which you already use. Hide the connection behind one small interface in the code. Move to the embedded client only if another VPN really gets in the way. Requests go through [an extension to the normal iOS web client](https://github.com/tailscale/libtailscale/tree/main/swift). I did not verify that a long-lived WebSocket works through it.

---

## 6. Reading code on a phone

### What others do

- [Codex](https://mobbin.com/screens/9206dbac-b3b3-4c1d-ab41-9b70eb627610) (seen) opens changes as a sheet named "Last turn", with **Modified** and **All Files**. Lines wrap.
- [Cursor](https://mobbin.com/screens/76e37a6f-4dfd-48a1-bf11-0c3b01bc8855) (seen) shows all files in one scroll, with "4 unmodified lines" folded. Lines do not wrap and run off the edge.
- T3 Code has a [native diff view with line selection and comments](https://github.com/pingdotgg/t3code/tree/67949218eaacc114109c912010a1f775cc15f9b1/apps/mobile/src/features/review), and optional wrapping.
- [Figma](https://mobbin.com/screens/39500093-097b-415f-b6e5-96a822d85cea) (seen) keeps the canvas visible above a comment sheet. This suits image comments.

### Recommendation

**Diffs**

- One column, never side by side. 12 pt type. Wrapped lines are indented under their own line number.
- Start with a file list: name first, folder in grey. One file per screen, with "Next file" at the bottom.
- Fold unchanged lines. Fold lock files and generated files, with the reason: "Lock file, 1,204 lines".
- Tap a line to comment. Drag its handles for more lines. Comments collect in "Send 2 comments".
- Pinch changes the type size. Rotating the phone turns wrapping off.
- For a diff over 400 changed lines, say "This is a lot for a phone" and offer **Read on This Mac**, which marks the session there. Do not block reading. The number is a guess to test.

**Output and logs**

- Open at the first error, if one can be found, else at the end. Load the last 200 lines first, then "Load earlier".
- Select lines, then **Ask about this**. That is the phone's answer to an interactive terminal.

**Terminal.** Read-only in the first version. If one is added later, copy proven parts: [Blink's](https://docs.blink.sh/) row of Ctrl, Alt, Esc and arrow keys, and pinch to resize; and Termius' [drag for the arrow keys](https://termius.com/blog/8-tips-for-using-ai-agents-on-mobile-in-termius).

**Images**

- Tap opens the full screen. Pinch zooms, double tap switches between fit and actual size, swipe goes to the next image, and pull down closes.
- **Comment** starts comment mode. Tap for a point, or drag for an area with corner handles. A sheet with a text field and microphone covers the lower part, and the image moves so the area stays visible.
- What the agent gets is the same as in report 08: the image, a crop, coordinates and your words.
- **Hold to compare:** press and hold the image to see "Before".

**Live desktop**

- **Watching** has no input at all. Pinch and drag only move your view.
- **Control** works like a trackpad: drag moves the pointer, tap clicks, two-finger tap is a right click, two-finger drag scrolls, and press-then-drag drags. A finger covers the thing you want to press, so direct touch is wrong for small desktop buttons.
- **Exception:** a phone simulator uses direct touch. T3 Code sends [begin, move and end positions](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/mobile/src/features/devices/device-stream.browser.ts) for its device view in this way.
- A 1280 x 800 desktop fits an upright 402 pt screen at 31%, and a sideways one at 50% at most. So start zoomed in on the window in use, with a small map in the corner.
- Say how fresh the picture is, as report 13 asks: "Live", "Delayed 3 s", "Last picture 14:02".

---

## 7. What only a phone can do

| Feature | Limits that matter | When |
|---|---|---|
| **Voice** for a new session, an answer or a comment | iOS can turn speech into text [on the device](https://developer.apple.com/documentation/speech/speechanalyzer). T3 Code defaults to this [from iOS 26](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/voice-input.md). Always show the text before sending. Bias it with project names and words such as "pnpm" | **First** |
| **Camera and photos** | Photo of a whiteboard, or of a bug on another device. Upload it to the session's server first (report 07) | **First** |
| **Share sheet** | A screenshot or link from any app goes to a new session or an open one | **First** |
| **"New session" shortcut** | [App Shortcuts](https://developer.apple.com/documentation/appintents/app-shortcuts) appear in Siri, Spotlight and Shortcuts without setup. It opens the app with the microphone on | **First**, small |
| **Live Activity and Dynamic Island** | Ends after [8 hours, and leaves the lock screen after 12](https://developer.apple.com/documentation/activitykit/displaying-live-data-with-live-activities). 4 KB. It can't use the network. High-priority updates [have an hourly budget](https://developer.apple.com/documentation/activitykit/starting-and-updating-live-activities-with-activitykit-push-notifications) | **Next** |
| **Widget** | [40 to 70 refreshes a day](https://developer.apple.com/documentation/widgetkit/keeping-a-widget-up-to-date) is typical, so it is often out of date. A wrong "0 need you" is worse than no widget | Later |
| **Apple Watch app** | Normal notifications already [move between iPhone and Watch](https://developer.apple.com/documentation/watchos-apps/taking-advantage-of-notification-forwarding). A Watch app [can't use WebSockets](https://developer.apple.com/documentation/technotes/tn3135-low-level-networking-on-watchos) for this, and I don't know if it could reach the tailnet | Not planned |
| **Voice conversation** | Cursor and Claude have it. It needs a speech service | Not planned |

**Live Activity: follow one session.** T3 Code shows [all agents in one activity](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/mobile/src/widgets/AgentActivity.tsx) with up to five rows. That needs one sender that knows every server, which is its relay. Here, let the user press **Follow on Lock Screen** in a session. Only that session's server sends updates, so nothing has to be combined.

It also protects names. **[Inference]** The app sets the session's title on the phone when the activity starts, as fixed data. The server then sends only changing values: state, step number and time. Apple's servers never carry the title. I did not test this.

---

## 8. Tablet and landscape

- **iPad:** the session list on the left and the chat on the right. Changes, images and the desktop open as a third column in landscape and as a sheet in portrait. The three tabs become a sidebar, which Apple's [tab bar supports](https://developer.apple.com/design/human-interface-guidelines/tab-bars). T3 Code keeps the same screens and lets the frame [choose a sheet or a column](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/internals/11_mobile-layout.md). Copy that.
- **iPad with a keyboard:** reuse the shortcuts from report 08.
- **iPhone sideways:** made for changes, images, output and the desktop. Lists and chats rotate, with no special design.
- **Android:** the same screens with a Material navigation bar and the system Back gesture. A followed session uses [Live Updates](https://developer.android.com/develop/ui/views/notifications/live-update) on Android 16, and a normal ongoing notification before that.

---

## Mockup screens, in order of priority

**Shared setting.** 402 x 874 pt, dark, same colours as the desktop: page `#141414`, cards `#1B1B1B`, amber for "needs you", blue for running, green for done. Sides 16. Buttons at least 48 high. Body text 16, details 14, code 13, diffs 12. Top 62 and bottom 34 stay free for the system. All sizes are proposals.

**Story.** The same moment as in the desktop mockups: two approvals wait, one session is done, four are working, `mac-mini` is reconnecting and `homelab` is offline.

### 1. Sessions

**Decision to judge:** do you know who needs you within 2 seconds?

| Element, top to bottom | Content |
|---|---|
| Title row | "Sessions" at 28 semibold. Search and filter icons at the right |
| Connection line | "3 of 4 servers · homelab is offline" in grey. Hidden when all are connected |
| Group "Needs you", 2 | Rows as below |
| Row, 84 high | Line 1: project badge and "acme-api", at the right amber "Approve 2m". Line 2: "Fix login redirect loop". Line 3: server icon and "hetzner-1", at the right "+71 −12" and the agent's icon |
| Second row | "acme-api", "Approve 14m", "Move invoices to the new API", "This Mac", "+204 −88", Codex |
| Group "Done", 1 | "Cut CI time in half", This Mac, "+19 −47" |
| Group "Working", 4 | "Add rate limits per API key" (Running 11m, 2 agents), "Check nightly backups" (Running 3m), "Tidy up the product page" (mac-mini, amber "Reconnecting"), "Update npm packages" (homelab, grey "Last seen 2h") |
| "Settled", 42 | One closed row |
| Round button | Plus sign, 56, at the bottom right above the tabs |
| Tabs | Sessions (badge 2), Issues, Servers |

**States**

- Nothing needs you: "Nothing needs you. 4 agents are working."
- Opening with saved data: "Updating…", with rows readable at once.
- Every remote server fails: a card with "Can't reach your servers", "Tailscale is probably off, or another VPN is on.", buttons **Open Tailscale** and **Try again**. Saved rows stay below, in grey.
- Swipe left on a row: **Settle**, and **Stop** for a running one.
- First start: "Add your servers", "On This Mac, open Servers and choose Add phone. Then scan the code.", button **Scan code**.

### 2. A request

**Decision to judge:** are the server and the full effect clear before the thumb moves?

**Header, 52:** "‹ 1", "Fix login redirect loop", and under it "hetzner-1, fix-login". A tap on the title opens Details. Stop icon at the right.

**Transcript, shortened:** "The loop is fixed and the tests pass. Session lookups are slow without an index, so I added a migration for it." Then amber "Waiting for you, 2 min".

**Card, joined to the composer**

- "Run this command on hetzner-1?" at 17 semibold
- "In ~/ade/worktrees/acme-api/fix-login"
- Code box: `pnpm db:migrate`
- **Allow once**, white, full width, 50 high
- **Always allow this command**, grey, full width, with a small Face ID symbol
- **Reject**, text button, full width
- Field: "Type a reason to reject, or what to do instead", with a microphone

**States to draw**

| State | Copy |
|---|---|
| Long command, full screen | "Run this on hetzner-1?", numbered lines, "38 lines", grey button "Read to the end to allow" |
| File edit | "Change 2 files on hetzner-1?", names, first 8 lines, **Open changes** |
| Sensitive file, Face ID | "Edit a secrets file on This Mac?", "Codex wants to change .env.production", **Allow once with Face ID** |
| From a child agent | "DeepSeek V4.1 Flash is asking, for “Write a benchmark”" above the command `pnpm bench orders --rows 50000` |
| Can't reach the server | Buttons grey: "hetzner-1 can't be reached. You can answer when it is back." |
| Answered elsewhere | "Already allowed on This Mac at 14:02" |
| Sent | "Allowed once", then a line: "Next: Move invoices to the new API" |

### 3. Lock screen

**Decision to judge:** is it useful without giving anything away?

**Frame A, default.** Notification, Time Sensitive:

- Title: "Fix login redirect loop"
- Text: "Claude Agent on hetzner-1 wants to run a command."
- Opened with a long press: button **Reject**

**Frame B, previews hidden:** "An agent needs you".

**Frame C, finished:** "Cookie banner hides Pay button", "Done on hetzner-1. 4 files changed, tests passed." No buttons.

**Frame D, Live Activity (next phase):** "Add rate limits per API key", "Working · step 3 of 5 · 11 min", thin progress line. When it needs you, amber: "Needs you". Dynamic Island: a small ring and "3/5" when small; the title, state and time when large.

**States to draw:** three requests grouped ("3 agents need you"); a failed reject ("Not sent. hetzner-1 can't be reached"); a Live Activity with no news ("No update since 14:02").

### 4. A question

**Decision to judge:** can you answer three questions with one thumb?

- Header: "‹ 1", "Move orders to a new table", "hetzner-1, orders-table"
- Text: "The new table is ready on a branch. Nothing has moved yet. I need three decisions from you before I continue."
- Card, at most 70% of the height, with a handle to put it away
- Progress: "2 of 3 · Existing orders", with three short bars
- Question: "How should existing orders move to the new table?"
- Options, full width, at least 64 high, the whole row can be pressed:
  - "Copy them in the background", "Recommended", "The shop stays open. It takes about two deploys."
  - "Copy them during a pause", "Simpler, but checkout closes for about 5 minutes."
  - "Start with an empty table", "Old orders stay where they are. Reports read both tables."
- **Back** and **Continue**, with "Let the agent decide" as a text button above them
- Field: "Or type your own answer", with a microphone

**States to draw:** several choices ("Continue with 2"); own answer by voice, with the text shown; review step with three lines and **Send answers**; put away ("Question waiting · Answer"); expired ("This question has expired. Send your answer as a message?").

### 5. A finished run

**Decision to judge:** can you trust "Done" without a computer?

- Header: "Cookie banner hides Pay button", "hetzner-1, fix-94"
- "Worked for 21 min", "64 steps, 8 images"
- "You chose: keep the banner, but make it shorter"
- Agent text: "The Pay button is visible again on all six phone sizes that I tried."
- Two pictures side by side, 177 wide each: "Before" and "After"
- Result card:
  - "4 files changed, +31 −58" and **See changes**
  - Green: "Checkout tests: 48 passed", "after the last change"
  - Amber: "End-to-end tests were not run", "no browser on hetzner-1"
  - **Create merge request**, white, full width
- Composer: "Ask for changes", with camera and microphone

**Second frame, image with a comment:** dark full screen, "checkout-after.png", "7 of 8, from hetzner-1", an area marked 2 around the two cookie buttons, and a sheet: "Make both buttons look the same. Nobody should feel pushed to accept.", **Add comment**. Bottom bar: "Compare", "Comment", "Save". After closing, the composer shows the chip "checkout-after.png, 2 comments".

**Merge, as a sheet:** "Merge !97 into main?", "storefront on GitLab", "5 of 5 checks passed", "Approved by tomas-r", "This may start a deploy", **Merge with Face ID**, **Cancel**. The app sends the exact commit that you reviewed. If it changed: "New commits since you looked. Review them first."

**States to draw:** a failed check with **Ask to fix**; no tests run; checks still running with **Merge when ready**; merge blocked, with the host's reason.

### 6. Changes

**Decision to judge:** is the code readable without scrolling sideways?

- Header: "Changes", "3 files, +71 −12", and a menu "All changes / Last turn"
- File list: "auth.ts, src/middleware, +9 −3", "auth.test.ts, test, +48 −9", "0042_session_index.sql, db/migrations, +14"
- Open file: name on a bar that stays in view, one number column, wrapped lines, folded part "12 unchanged lines"
- A selected line with blue handles, and a sheet: "Comment on line 17", "Use a constant for the cookie name", **Add comment**
- Bottom bar: "Previous", "File 1 of 3", "Next". With comments: **Send 1 comment**
- If a request is open for these files, its buttons take the place of the bottom bar

**States to draw:** list; file; comment; sideways without wrapping; lock file folded; very large ("1,840 changed lines. This is a lot for a phone", **Read on This Mac**); path only ("Codex didn't send the change", **Compare with Git**).

### 7. New session

**Decision to judge:** can you start real work in under a minute while standing?

- A sheet that covers most of the screen. The microphone is ready but does not record until pressed
- Large field: "What should the agent do?"
- Attached: one photo of a phone with the cookie banner, 72 square, with a remove button
- Chips in one row that scrolls: "storefront", "hetzner-1", "Opus 5.6", "Ask before commands"
- Line under the chips: "New branch from main"
- Row above the keyboard: camera, photos, issue, microphone, and **Start session**

**States to draw**

- Recording: moving sound bars, live text, **Stop**. Then the text can be edited: "Fix the cookie banner on storefront. It covers the Pay button on small phones."
- From an issue: chip "storefront #94", and "The agent will read text from people outside the project. It asks before every command in this session."
- From the share sheet: the screenshot, with "New session" or "Add to: Cookie banner hides Pay button"
- Chosen server offline: "homelab is offline", with "hetzner-1 has this project"
- Upload running: "Sending photo to hetzner-1, 60%"
- No connection: the draft is kept, "Saved on this phone"

### 8. Watching and controlling a desktop

**Decision to judge:** can you do one small thing, such as a sign-in, without frustration?

**Upright, watching**

- Header: "Desktop on hetzner-1", "Testing refunds in Acme Admin"
- Control line: "Claude Agent is in control"
- Live picture at the full width, "Live" with a green dot, drawn pointer with "Clicking Refund item"
- Step list below: "14:02:11 Opened order 1042", "14:02:19 Clicked Refund item"
- Bottom: **Pause**, **Take control**, **Stop** in red text

**Sideways, in control**

- The picture fills the screen, zoomed to the active window, with a small map in a corner
- Amber line: "You are in control. Claude Agent is waiting" and **Hand back**
- One-time hint: "Drag to move the pointer. Tap to click. Two fingers to scroll."
- Bar: keyboard, right click, Esc, Tab, Ctrl

**Private sign-in:** amber edge, "Private. Claude Agent can't see this screen", **Done**, then "Is anything secret still on screen?" with **Hand back** and **Keep private**.

**States to draw:** starting; delayed ("Delayed 3 s"); last picture; paused; connection lost ("Connection lost. The desktop is paused"); phone simulator with direct touch. When you leave the app while in control, it pauses: "You left, so the desktop is paused."

If only four are drawn, draw 1, 2, 3 and 5.

---

## Not verified

- **No app was run, on any device.** Product behaviour comes from docs, changelogs, source and Mobbin previews. Many web pages were read through a summarising tool, so check exact wording before you quote it.
- **Mobbin:** 4 searches used. I saw one Codex approval, and one diff each from Codex and Cursor. I found no list of coding sessions and no lock screen from these apps.
- **Direct APNs from several daemons**, with one key each, follows from Apple's docs. I have not tried it. I also did not confirm that a free Apple account can't use push. Apple's table lists push, but I could not read its ticks.
- **Rejecting from a notification:** pressing it starts the app in the background, but I did not measure whether Tailscale and the daemon answer in time. I also did not verify how such a button behaves on a Watch.
- **Tailscale:** current battery use, connecting by `.ts.net` name in practice, opening its app from ours, and whether the Watch can reach the tailnet.
- **TailscaleKit:** WebSockets, app size, memory, App Store review, and use inside a notification extension.
- **Live Activity:** that fixed data set on the phone stays off Apple's servers, and the size of the hourly budget, which Apple does not publish.
- **ntfy on iPhone:** whether its action buttons work there.
- **Android:** how narrowly an FCM credential can be limited to one server, and differences between phone makers.
- **Touch as a trackpad, "read to the end", and all numbers without a link** (5 minutes, 60 seconds, 120 characters, 400 lines, 20 sessions, sizes) are proposals to test.
- **Cursor's docs** now redirect to docs.grok.com and describe "Grok Build". Its behaviour may differ from the June 2026 Cursor app.

## Sources read as code

T3 Code at `67949218` (MIT). Happy at `95790303`, two iOS files and the push server's README only. TailscaleKit: README on the main branch.
