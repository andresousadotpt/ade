# Computer use: how to show it, control it and limit it

Date: 2026-12-31. Input for mockups at 1440x900. This builds on [02-connections.md](02-connections.md) (gateway and rules), [07-chat-protocol.md](07-chat-protocol.md) (what ACP carries) and [08-chat-experience.md](08-chat-experience.md) (request card, result card, image viewer). Colours and type come from [05-ui-references.md](05-ui-references.md). Two other reports cover the Cua Driver and where virtual desktops come from.

## Summary

**The idea.** Let agents borrow a desktop from the server they run on, let you watch or take over at any time, and ask you about a few real decisions instead of every click. Treat your own Mac as a separate, stricter case.

**Decided after this report was written:** desktops belong to the server, not to a session. A session borrows one, uses it alone, and gives it back. The server starts and stops desktops as needed. [12-virtual-desktops.md](12-virtual-desktops.md) has the details. Where this report says "own desktop", read "a desktop borrowed from the server, not your real one".

1. **One Computer panel.** It opens from the right rail and has a live view, one line saying who is in control, and a list of steps with screenshots.
2. **The chat stays quiet.** A run is one folded row, "Tested checkout · 14 steps · 1 failed". A small floating preview appears only while the panel is closed.
3. **One driver at a time.** Either the agent or you control the desktop. Watching never gives control.
4. **Sign-ins are private.** While you type a password, the agent gets no screenshots, and nothing is recorded.
5. **You approve apps, then risky moments.** One card approves the apps for this session. Separate cards cover sending, deleting and similar steps. Buying and passwords are handed to you.
6. **Some things are always blocked:** this app, password managers, and system security windows.
7. **This Mac is off until you turn it on for a session.** While it is on, a bar stays on screen, and your own mouse or keyboard pauses the agent.
8. **Stop acts on the machine, not on the agent.** It works even if the agent ignores it.
9. **Computer use is the last resort.** Order: connected app, command line, test runner, built-in browser, then the desktop.
10. **Proof is a result line, a before and after pair, and a short clip.** You check them before anything goes on a pull request.

**The main limit.** The app can enforce *which app* gets input, *when*, and *whether input is allowed at all*. It cannot know what a click means. "Ask before sending" therefore depends on the agent saying that it is about to send. The strong protection is a separate machine or account with little to lose on it.

**How to read this.** "What others do" is sourced. "Recommendation" is my opinion. **[Inference]** marks a technical conclusion that no source states. I read documentation and source code, and did not run any of these products.

## 1. Watching

### What others do

| Product | While the agent works | Afterwards |
|---|---|---|
| [Codex cloud](https://learn.chatgpt.com/docs/browser.md) | A Desktop side panel, with "Codex has control" next to **Take over** | Results in the task |
| [Claude Cowork](https://support.claude.com/en/articles/14128542-let-claude-use-your-computer-in-cowork) | Works in background windows on macOS 15 and later; asks before it needs the full screen | Screenshots are saved with the chat |
| [Cursor cloud agents](https://docs.grok.com/build/agents-window/cloud-agent/capabilities.md) (docs now under Grok Build) | A remote desktop you can control | Screenshots, videos and logs, optionally on the pull request |
| [Devin](https://docs.devin.ai/work-with-devin/testing-and-recordings.md) | A Computer tab and a [Progress tab](https://docs.devin.ai/work-with-devin/devin-session-tools.md) that lists events | An edited video with captions, zoom on clicks, and idle time cut |
| [Google Antigravity](https://antigravity.google/docs/browser.md) | A side panel with a drawn cursor and a label for the current step; it does not take focus | [A recording](https://antigravity.google/docs/ide/browser-recordings), not guaranteed |
| [Manus](https://manus.im/docs/features/cloud-browser.md) | A real-time browser view | Not confirmed |
| [OpenHands](https://docs.openhands.dev/sdk/guides/browser-session-recording.md) | A [noVNC desktop link](https://docs.openhands.dev/sdk/guides/agent-server/api-reference/desktop/get-desktop-url.md) | A browser replay stored as page events, not video |
| T3 Code, released | [Browser](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/browser.md) and [device](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/devices.md) panels; a floating preview over the chat | Recordings |
| T3 Code, [open pull request #54979](https://github.com/pingdotgg/t3code/pull/54979) | A Computer panel: "Agent driving", app and window name, **Take control**, **Stop** | An action journal under the view; a recording with step markers |

- **Google Jules** is not a model to follow. It [shuts down today](https://jules.google/docs/changelog/2026-10-29.md). Antigravity is its successor.
- **ChatGPT agent mode** [is no longer available](https://help.openai.com/en/articles/20001275-agentic-tools-in-chatgpt). ChatGPT Work and its cloud browser replace it.
- **The T3 Code pull request is the closest reference** for this app: many agents, several machines, and Cua Driver underneath. It is unmerged and off by default. Its author lists real Mac and Windows testing as still to do.
- **Capture only when someone watches.** That pull request does no capture work without a viewer. It drops from one frame every 0.5 s to one every 1.5 s when idle, and sends frames on a separate connection from the chat.
- **The best timeline is not from an agent product.** [Playwright's trace viewer](https://playwright.dev/docs/trace-viewer) has a film strip, a Before / Action / After picture for each step, and a red mark at errors.
- **Limit storage.** One user [reported more than 60 GB](https://discuss.ai.google.dev/t/antigravity-ide-saving-more-than-60gb-of-browser-recordings-of-jpg-files-and-is-continuing-to-grow/179384) of saved recording frames.

### What lets a developer check a result fastest

This order is my judgement. Devin's stated aim supports it: a short recording that makes a reviewer ["immediately" think it works](https://docs.devin.ai/work-with-devin/testing-and-recordings.md).

1. A result line for each claim: "Order total updates: passed".
2. A before and after pair at the same size and state.
3. A clip of 20 to 40 seconds with step captions.
4. The step list, opened at the failed step.
5. The live desktop, to try it yourself.

### Recommendation

- **Computer panel** (472 px, right side), from top to bottom: machine and desktop type, control line, live view, steps.
- **Live view:** draw the agent's cursor in the app, with a short label such as "Clicking Place order". Fit to width by default, with an expand button.
- **Always say how fresh the picture is:** "Live", "Delayed 3 s", or "Last picture 14:02". Never show an old frame as live.
- **Steps:** one row per action, with time, app, action and status. Selecting a row shows its before and after pictures in place of the live view, and "Back to live" returns.
- **Floating preview:** 240x150, shown only when the panel is closed. You can close it, and it stays closed for that session. It never takes focus.
- **Chat:** one folded row per run, plus pictures the agent chose to show. Not one row per click.
- **Take pictures from the gateway, not from ACP.** Report 07 found that agents deliver images in different ways, and some hide them in raw output. The gateway sees every action **[Inference]**.
- **No viewer, no stream.** Keep one picture per step so the timeline still works.

## 2. Taking over

### What others do

- **Taking control is always a separate step from opening the view.** This is true for [ChatGPT computers](https://learn.chatgpt.com/docs/dots/computers-and-apps.md) and for an agent's tab in T3 Code.
- **T3 Code has the best-defined rule.** [One owner at a time](https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/server/src/preview/SessionControl.ts). Each change of owner raises a counter, and old queued actions fail with "Browser control changed. Refresh the snapshot before trying again."
- **Cursor enforces it on the machine.** On [self-hosted computers](https://docs.grok.com/build/agents-window/cloud-agent/self-hosted/computer-use.md), an input filter blocks everything if it fails, and clipboard transfer stays off. An isolated Linux desktop defaults to view and control. A real Mac desktop defaults to view only.
- **Telling the agent is often left to you.** Devin says to [tell it what you changed](https://docs.devin.ai/work-with-devin/devin-session-tools.md) when you resume, and to pause it first.
- **Sign-in, three patterns:**
  - *A password manager fills it.* [1Password for Claude](https://support.claude.com/en/articles/15936181) fills passwords and one-time codes after a fingerprint check. The values never reach the model.
  - *A private form in the app.* ChatGPT shows [the site address and a form](https://learn.chatgpt.com/docs/browser.md) and sends the values straight to the browser.
  - *You take over.* OpenAI said of Operator that it did [not collect or screenshot](https://openai.com/index/introducing-operator/) what you type in this mode.
- **A private form is not perfect.** Claude's help warns that Claude [may see the value if the site displays it](https://support.claude.com/en/articles/16607400).
- **CAPTCHA:** Claude offers "Let Claude try", "Go to the page" and "Dismiss". Manus notifies you to take over.
- **Agents do not reliably hand over.** In [T3 Code's own test](https://github.com/pingdotgg/t3code/issues/68634), an agent at a sign-in page handed over in 1 of 6 tries, and otherwise asked in chat. A change to the tool's text fixed it.

### Recommendation: control states

| State | Label | Who can act | Buttons |
|---|---|---|---|
| Agent driving | "Claude Code is in control" | Agent | Pause, Take control, Stop |
| Paused | "Paused. Nobody is in control" | Nobody | Resume, Take control, Stop |
| You driving | "You are in control. Claude Code is waiting" | You | Hand back, Private, Stop |
| Private | "Private. Claude Code can't see this screen" | You | Done |
| Checking | "Check the screen before Claude Code sees it" | Nobody | Hand back, Keep private |
| Stopped | "Stopped by you at 14:06" | Nobody | Allow again |
| Connection lost | "Connection lost. The desktop is paused" | Nobody | Try again |

Rules:

- **Input from both at once is never mixed.** The machine accepts input from the current owner only. If you click in the live view while the agent drives, show "Take control to click here".
- **Taking control** cancels the agent's queued actions. If an action is half done, such as a drag, release the button first, then switch.
- **On this Mac,** any real mouse or keyboard input pauses the agent. You can't be refused control of your own computer.
- **If your connection drops while you are in control, stay paused.** T3 Code releases control in this case. I advise against that, because a half-finished sign-in could be on screen.
- **Pausing the desktop does not pause the agent.** It can still edit files and run commands. Say so: "Claude Code can still use the terminal."

### What the agent is told

The gateway answers the agent's waiting or next desktop call with a fixed message, plus your note:

> The user had control from 14:02 to 14:05. Earlier screenshots and element references are out of date. Take a new screenshot before you act. The user's note: "Signed in as the test buyer. Don't change the address."

Never include what you typed or clicked. If a long wait would make the agent's call time out, return "The user has control. Wait for them." at once. Which one works best for each agent needs a test.

### Recommendation: secrets

1. **Use a test account.** Suggest this first for any app you are building.
2. **Let a password manager fill it,** if one supports this desktop.
3. **Take control in Private mode and type it.** This is the general method for the first version.
4. **Never ask for a secret in chat.** Report 07 notes that ACP forms must not request secrets either.

**Private mode** stops the agent's screenshots, page text and element lists. It also stops step pictures and the recording, and clears the desktop's clipboard at the end. It must also stop other sessions from viewing the same desktop.

After "Done", the app shows you the current screen and asks you to confirm that it shows no code or password. Only then does the agent get a picture.

**What this does not protect:** the agent is now signed in as you. It does not need your password to act. [OpenAI warns](https://learn.chatgpt.com/docs/enterprise/dots-security) that code on the computer can read a cookie or token that is exposed to it. An agent with a terminal in the same account can also log keys or take its own screenshots **[Inference]**. Private mode limits our tools, not a hostile program.

For **CAPTCHAs**, hand over to you by default. For **two-factor codes**, type the code in Private mode. Approve on your phone where possible.

## 3. Permission

### What others do

- **Per app is the common unit.** [Codex](https://learn.chatgpt.com/docs/computer-use.md) asks for each app and keeps a removable list. [Claude](https://code.claude.com/docs/en/desktop.md#let-claude-use-your-computer) adds a fixed level by type of app: browsers are view only, terminals and code editors click only, most others full.
- **Approvals end.** In Cowork, an app approval ends [after 2 unused hours, or 24 hours at most](https://support.claude.com/en/articles/14128542-let-claude-use-your-computer-in-cowork).
- **OpenAI has the clearest list of risky moments.** Its [API guide](https://developers.openai.com/api/docs/guides/tools-computer-use-integration.md#handle-user-confirmation-and-consent) has three levels:
  - *Hand over:* the last step of a password change, or passing a browser security warning.
  - *Ask at that moment:* delete, change sharing, create keys, solve a CAPTCHA, install, send, post, pay, change system settings.
  - *Approval in advance is enough:* sign in to a site you named, upload, rename.
- **Page text can't grant permission,** and a request from the model is [not permission from you](https://developers.openai.com/api/docs/guides/tools-computer-use.md).
- **People stop reading.** Claude Code users [accept 93% of prompts](https://www.anthropic.com/engineering/claude-code-auto-mode). T3 Code had a bug where [ten clicks meant ten approvals](https://github.com/pingdotgg/t3code/pull/68979).
- **Models miss some moments.** Operator asked in [92% of the cases where it should](https://openai.com/index/operator-system-card/). That is a January 2025 figure.
- **Site rules have a gap.** OpenAI says its website rules [do not apply](https://learn.chatgpt.com/docs/enterprise/chatgpt-work-local-security) when computer use drives a browser as an ordinary app.
- **Typing in a terminal is running a command.** Devin therefore [also applies the command rule](https://docs.devin.ai/desktop/devin-local/computer-use.md).

### Recommendation: ask at three points

1. **Start of a run.** One card lists the machine, the apps, the level for each, and how long. It lasts for this session, and ends after 2 unused hours or 24 hours.
2. **A new app or website.** The same card, with one row.
3. **A risky moment.** A card describes the exact action: what, where, to whom, how much. It covers that action once. Do not offer "Always".

**Levels:** See, Click, Full. "Click" allows clicking and scrolling. "Full" adds typing, shortcuts and dragging. Say on the card that a click can still do harm.

**How the risky moment works.** The agent must call a gateway tool, for example `confirm_action`, before it sends, deletes and so on. The card shows the agent's description next to a picture that the *app* took. After you allow it, the gateway lets the agent continue in that one window for 60 seconds. This depends on the agent calling the tool, so the card says "Claude Code says it will…".

**No answer means no.** If you are away, the run waits. There is no countdown that approves. A scheduled run can use only apps you allowed permanently. The [T3 Code policy](https://github.com/pingdotgg/t3code/pull/54979) does the same.

### How this maps to Allow / Ask / Block

| Rule | Meaning for the desktop | Can the gateway enforce it? |
|---|---|---|
| See the screen, by app | Pictures of the approved windows only | Yes, if the driver can capture single windows |
| Click, type, shortcut, by app | Input goes only to an approved app at its level | Yes, if the driver checks the target window just before each input |
| Batches | Every action in a batch is checked, not only the first | Yes |
| Clipboard, upload, download, record | Separate rules | Yes for our tools; not for what an app does itself |
| Website | An address rule, checked after each redirect | Only in the built-in browser, or by a network filter |
| Text typed in a terminal | Uses the command rules | Partly; block it and use the terminal tool |
| Send, buy, delete, sign in | Ask, or hand over | **No.** Depends on the agent, plus hints such as a button name |
| Time limit, pause, stop | Refuse every call | Yes, for calls through the gateway |

As in report 02, the narrower rule wins and Block always wins. Identify Mac apps by bundle ID and signature, not by name. T3 Code notes that a shared display name [shares a grant](https://github.com/pingdotgg/t3code/pull/68979).

**What cannot be enforced:**

- What a click does. "OK" can delete a database.
- What happens next. A link in an approved app [can open an app you did not approve](https://support.claude.com/en/articles/14128542-let-claude-use-your-computer-in-cowork).
- That the agent asks first.
- Other routes. An agent with a terminal can open apps and use other input tools without our gateway. It can also load its own computer-use tools. Show those as "Configured in Codex, not managed here".

Guess from button names ("Send", "Pay", "Delete") only to *add* a question, never to skip one.

### Default permissions

"Own desktop" means one that only agents use. "This Mac" also covers any computer where you are signed in with your own accounts, such as a Mac mini you use yourself.

| Action | Own desktop | This Mac |
|---|---|---|
| Use the computer at all | Ask once per project | Ask every session |
| See the screen | Allow | Ask, approved apps only |
| Click and type in the app being built | Allow | Ask per app, per session |
| Click and type in other apps | Ask per app, per session | Ask per app, per session |
| Browser through the desktop | See only | See only |
| Built-in browser: local ports of this project | Allow | Allow |
| Built-in browser: a new website | Ask once per site | Ask once per site |
| Terminals and code editors | See only | See only |
| Finder or another file manager | Ask, with a warning | Ask, with a warning |
| System settings | Ask every time | Block |
| Clipboard | Allow, separate from yours | Ask |
| Upload or download a file | Ask | Ask |
| Install software | Ask every time | Ask every time |
| Send, post, submit to other people | Ask every time | Ask every time |
| Delete something outside the project | Ask every time | Ask every time |
| Change sharing or access, create a key | Ask every time | Ask every time |
| Buy, pay, subscribe | Hand over to you | Hand over to you |
| Sign in, two-factor code, CAPTCHA | Hand over to you | Hand over to you |
| Password managers, keychains | Block, can't be changed | Block, can't be changed |
| System security prompts, lock screen | Block, can't be changed | Block, can't be changed |
| This app and its web address | Block, can't be changed | Block, can't be changed |
| Keep step pictures | Allow, 7 days on that machine | Allow for the session, then delete |
| Record video | Allow, 7 days on that machine | Off |
| Attach pictures or video to a pull request | Ask every time | Ask every time |

"Hand over to you" is Block for the agent plus a request card. The rows for sending, deleting, sharing, buying and signing in rely on the agent or on hints, as explained above. The numbers are proposals.

## 4. Safety

| Risk | What the app can prevent | What it can only reduce | Default |
|---|---|---|---|
| **Instructions hidden in a page or app** | Input to blocked apps; calls after Stop | The agent being misled. Anthropic says of a 1% attack success rate that it [still represents meaningful risk](https://www.anthropic.com/research/prompt-injection-defenses) | Own desktop, few accounts, risky moments ask |
| **Reading other windows** | Our captures of unapproved windows, if the driver captures single windows | A shell taking its own screenshots | Own desktop: whole screen. This Mac: approved windows |
| **Clipboard** | Passing your clipboard to a remote desktop | On this Mac, any program can read it **[Inference]** | Never sync. Ask on this Mac |
| **Notifications** | Nothing on an own desktop with no personal accounts | On this Mac, a banner can cover an approved window | Capture windows, not the screen. Suggest a Focus |
| **Password managers** | Our tools opening or seeing them | An unlocked manager can fill a form inside an approved browser | Block. Do not install one on an agent desktop unless it is made for agents |
| **Saved browser sessions** | Our browser using your real profile | Whatever is signed in on the agent's desktop can be used | Separate, empty profile per project |
| **Agent approves its own request** | Our driver clicking in this app; high-risk approval without Touch ID | A program in the same account, see below | Block, plus the measures below |
| **Local network and tailnet** | Addresses in the built-in browser | Other apps and shells, unless the network blocks them | Local ports only; block private addresses |
| **Recordings that hold secrets** | Recording in Private mode; automatic upload | Finding secrets in pictures. No detection is complete | Keep on the machine, 7 days, 2 GB per machine |

### The agent clicking "Allow" in our own app

Use several measures, because each has a gap:

1. **The driver refuses this app** by bundle ID, and refuses its web address in any browser. [Codex](https://learn.chatgpt.com/docs/computer-use.md), [Devin](https://docs.devin.ai/desktop/devin-local/computer-use.md) and the T3 Code pull request all block their own app.
2. **The driver leaves our window out of pictures.** The capturing program can [exclude windows](https://developer.apple.com/documentation/screencapturekit/sccontentfilter). Our window can't hide itself: Apple says the old setting [no longer does this](https://developer.apple.com/documentation/appkit/nswindow/sharingtype-swift.enum/none.md).
3. **Approval buttons ignore clicks made by software.** macOS events carry [the ID of the process that made them](https://developer.apple.com/documentation/coregraphics/cgeventfield/eventsourceunixprocessid). A press through accessibility may not be a mouse event at all **[Inference]**, so this is only a second line. It could also block assistive tools, which needs a test.
4. **Touch ID for high-risk approvals** on this Mac, such as turning on computer use for a session. macOS has [a standard call for it](https://developer.apple.com/documentation/localauthentication/lapolicy/deviceownerauthenticationwithbiometrics).
5. **Buttons ignore the first 500 ms,** as report 08 already says.

**The remaining gap:** report 04 states that an agent running as the same user as our server program could approve its own request. Only a different user account or machine closes it. On a server, run the desktop and the agent as a different user from the program that holds approvals.

### Network

A new tailnet [lets all your devices reach each other](https://tailscale.com/docs/features/access-control/acls). An agent's desktop on a server could therefore open services on your other machines. Our app can't stop that by filtering clicks.

- Give agent machines a [tag](https://tailscale.com/docs/features/tags), allow you to connect to them, and give that tag no access to your other devices.
- Tailscale rules [do not cover the local network](https://tailscale.com/docs/features/access-control/acls). Use the machine's firewall for that, and for cloud metadata addresses.
- The machine page can show a warning: "`build-01` may be able to reach your other devices." Change nothing by itself.
- In the built-in browser, copy [Antigravity](https://antigravity.google/docs/browser.md): check each redirect, treat each local port separately, and block public pages that redirect to private addresses.

## 5. Your real desktop, or a desktop of its own

### What others do

- **Cursor on Windows** has the most complete [visible bar](https://docs.grok.com/build/agents-window/cloud-agent/self-hosted/computer-use.md): "Cursor is using your computer" with a stop button, and then "You stopped Cursor. Resume?". Only that button resumes it, not a new message. The bar is left out of the agent's screenshots. Screenshot-only tasks show no bar, which I would change.
- **Codex** on macOS can work in the background while you work. It [covers every display](https://learn.chatgpt.com/docs/computer-use.md) when it works on a locked Mac, and pauses if someone touches the keyboard.
- **Claude Code** allows [one session at a time](https://code.claude.com/docs/en/computer-use.md) and hides other apps in full control.
- **Real failures reported by users:** typing went into [another window](https://github.com/anthropics/claude-code/issues/39558) after focus changed, and overlays [stayed on screen](https://github.com/openai/codex/issues/46847) so the user could not tell whether the agent had stopped. Each is one public report.
- **Do not expect the agent's own safeguards.** A [public issue](https://github.com/anthropics/claude-code/issues/106877) says that Claude's built-in computer use does not load through the Agent SDK. A third-party driver then runs without those checks. Our gateway must supply them.

### Recommendation

| | Own desktop | This Mac |
|---|---|---|
| Name in the interface | "Own desktop on build-01" | "Your real desktop" |
| Colour | Neutral | Amber |
| Start | Ask once per project | Ask every session, with Touch ID |
| Your mouse and keyboard | Not connected until you take control | Always yours; using them pauses the agent |
| Several agents | One desktop each | One agent at a time; others wait |

**What you must be told before the first use on this Mac:**

- The agent uses your apps, your files and the accounts you are signed in to.
- It sees the windows of the apps you allow, including private content in them.
- It acts as you. Other people can't tell the difference.
- Stop does not undo what was done.

**Show that it is active, in three places:**

- An amber bar at the top centre of every display, on top of other windows, with Pause and Stop.
- A menu bar item that stays after you close our window.
- An amber dot on the session in the list.

Show all three also when the agent only takes pictures. Remove them only when the driver confirms that it has let go. If it does not confirm, say "Not sure it has stopped" and offer "Force stop".

**Stop, in this order:**

1. The driver refuses all input and capture for that session.
2. It releases any held key or mouse button.
3. The app asks the agent to cancel its turn. In ACP this is only a request, so it comes last.
4. If the driver does not answer within 1 second, the app ends the driver process.

Stop is reachable from the bar, the menu bar item, the panel and one system-wide shortcut. Suggested shortcut: `Control+Option+Command+Esc` (not tested for conflicts). Do not use plain Esc, because agents press it too. Only you can lift a stop, from the bar or the panel.

**When a Mac is busy:** "mac-mini is in use by *Fix login on iPad*. This session starts after it." Offer "Use an own desktop on build-01 instead".

## 6. When computer use is the wrong tool

Claude and Codex both put the screen last. Claude's order is [connectors, then browser, then screen](https://support.claude.com/en/articles/14128542-let-claude-use-your-computer-in-cowork). Codex says to prefer [a plugin or MCP server](https://learn.chatgpt.com/docs/computer-use.md), and the built-in browser for local web apps. It suggests [Playwright](https://learn.chatgpt.com/docs/browser.md) for tests you repeat.

| The task | Use |
|---|---|
| Read or change something in a service | Connected app (MCP or API) |
| Files, git, builds, servers | Terminal |
| A check you will repeat | A test in the project |
| Look at or try a web app | Built-in browser |
| A native app, a simulator, a system dialog, a task across apps | Computer use |

**How the app steers agents:**

1. **Do not offer the tools by default.** Add computer-use tools only when the project or session has them on. This also saves context.
2. **Offer few tools with clear text.** The T3 Code pull request replaced 66 driver tools with 5. Tool descriptions should say when not to use them.
3. **Refuse with a better route.** Example: "Slack is connected to this project. Use the Slack tools." Another: "Websites are view only here. Use the browser tools."
4. **Prefer text over pixels.** Let the agent read an element list first and take a picture when it needs one. [Devin does this](https://docs.devin.ai/desktop/devin-local/computer-use.md).
5. **Tell you too.** If an agent asks for Linear on the desktop and you have the Linear connection, the card says "The Linear connection can do this without the screen" with **Use Linear instead**.

Steering is advice, except for a refusal. A refusal is only as good as the app and address checks in section 3.

## 7. Evidence for code work

### What others do

- **Cursor** says cloud agents make [more than 30% of its merged pull requests](https://cursor.com/blog/agent-computer-use) and attach videos, pictures and logs. Posting them to GitHub is [off by default](https://docs.grok.com/build/agents-window/cloud-agent/capabilities.md), because the links work without signing in.
- **Devin** shows [a short test plan](https://docs.devin.ai/work-with-devin/testing-and-recordings.md) first, records one main flow, and leaves wide coverage to tests. It offers a [Test the app](https://docs.devin.ai/work-with-devin/computer-use.md) button after the pull request.
- **Claude Code desktop** [checks its edits](https://code.claude.com/docs/en/desktop.md#let-claude-use-your-computer) in its preview by default.

### Recommendation

1. **Start with a plan of 3 to 5 checks.** You can edit it, but it does not block the run.
2. **Capture "before" first.** Use the base commit, the same window size, the same test data and the same theme. If "before" could not be captured, say so. Never pass off a design image as "before".
3. **Run the app from the session's own folder,** and show the commit next to every picture.
4. **Separate who says what.** "Seen by the app" is for exit codes, test results and pictures taken by the gateway. "Claude Code says" is for the agent's own judgement that the screen looks right.
5. **Mark old proof.** If files change after the run, show "Taken before the last 2 edits" and offer **Run again**.
6. **Make a short clip.** Cut idle time, add step captions, use H.264 MP4, and aim for less than 10 MB.

**Attaching to a pull request.** GitHub's command line can [attach files](https://docs.github.com/en/github-cli/github-cli/attaching-files-with-github-cli) with `--attach`. Limits are [10 MB for images, and 10 or 100 MB for video](https://docs.github.com/en/get-started/writing-on-github/working-with-advanced-formatting/attaching-files) depending on the plan. In a public repository, anyone can open the file without signing in. GitLab has an [upload API](https://docs.gitlab.com/api/project_markdown_uploads/). The app always shows you the chosen files, the repository and whether it is public before it uploads.

## Mockup screens, in order of priority

Shared setting: 1440x900, project `acme-api`, session "Move orders to a new table", Claude Code. Left rail 48, session list 264, chat x 312 to 920, panel x 920 to 1392 (472 wide), right rail 48. Add one icon, a monitor named "Computer", to the right rail between Browser and Agents.

### 1. Watching a run

**Shows:** the chat and the Computer panel, with the agent testing a checkout page of a native admin app on its own desktop.

**Chat, from top to bottom**

- User message: "Check that refunds still work in the admin app."
- Agent text: "I'll build the admin app and test one refund."
- Plan, 4 lines: "Open the order", "Refund one item", "Check the new total", "Check the refund in the list".
- Run row with a spinner: "Testing refunds in Acme Admin · step 9 · 1m 12s", and a "Show" link.
- Composer, with the text "Claude Code reads this at its next step".

**Computer panel**

| Element | Copy or content |
|---|---|
| Header, 40 high | "Computer", expand button, close button |
| Machine line | Dot in the server colour, "Own desktop on build-01" |
| Control line | "Claude Code is in control" · buttons **Pause**, **Take control**, **Stop** (red text) |
| Live view, 448x280 | Acme Admin window, drawn cursor, label "Clicking Refund item"; bottom left "Live" with a green dot |
| Film strip, 56 high | Small step pictures; the current one has a light border |
| Steps heading | "Steps", "9 so far" |
| Step rows, 32 high | "14:02:11 Opened order 1042", "14:02:19 Clicked Refund item", "14:02:24 Typed 1 in Quantity" |

**States to draw:** starting ("Starting a desktop on build-01…"); live; delayed ("Delayed 3 s"); paused; a past step selected ("Step 6 of 9 · Before / After", "Back to live"); failed step (red mark, "Total stayed at $48.00"); no desktop yet ("Claude Code hasn't used a computer in this session"); connection lost.

**Inset:** panel closed, with the 240x150 floating preview at the bottom right of the chat. It has "Claude Code · Acme Admin", and buttons Open panel, Stop and Close.

### 2. Permission to use a computer

**Shows:** the request card from report 08, docked on the composer. The panel behind it shows an empty desktop.

**Card A: start of a run on an own desktop**

- Header: "Use a computer?" · "1 of 1"
- Line: "Claude Code wants to use these apps on **its own desktop on build-01**."
- Reason, labelled "Claude Code says": "Test a refund in the app I just built."
- App rows with a level menu:
  - "Acme Admin · built in this session" · **Full**
  - "Files" · **See**, with the note "In Files, a click can open or run things"
  - "Firefox" · **See**, with the note "Web pages use the built-in browser"
- Time: "Until this session ends, 2 hours without use, or 24 hours."
- Small text: "It will ask again before it sends, deletes or installs. That depends on Claude Code telling us. Stop works at any time."
- Buttons: **Allow for this session**, **Don't allow**, and "Use another way" as a text link.

**Card B: a risky moment** (inset)

- Header: "Send an email?"
- "Claude Code says it will send this email from Acme Admin."
- Facts: "To: buyer@example.com", "Subject: Your refund", "Account: Test store".
- A picture with a box around the Send button, captioned "Screen at 14:04, taken by the app".
- Buttons: **Allow once**, **Don't allow**, **I'll do it**.

**Card C: a better way** (inset): "Claude Code wants to open Linear on the desktop. The Linear connection can do this without the screen." Buttons: **Use Linear instead**, **Allow the desktop**, **Don't allow**.

**States to draw:** default; level menu open; blocked app in the request ("1Password is always blocked", row greyed, no menu); first 500 ms with inactive buttons; expired ("This access ended after 2 hours without use").

### 3. Your turn: sign in

**Shows:** the panel in wide mode, so the desktop is large enough to type in, with the chat narrow beside it.

**Card in the chat, amber edge, before you take control**

- Header: "Your turn: sign in"
- "Claude Code needs you to sign in to Acme Admin on build-01."
- "Your password stays private: Claude Code gets no pictures and nothing is recorded. After you sign in, it can act as this account."
- Tip: "Use a test account if you have one."
- Buttons: **Take control privately**, **Skip this step**.

**Panel while you are in control**

- Control line, amber: "Private. Claude Code can't see this screen" · button **Done**.
- Live view with an amber border and the sign-in form.
- Under it: "Clipboard is not shared with your Mac."
- Steps list: one row, "14:02 Private, no pictures".

**After Done**

- Title over the view: "Is anything secret still on screen?"
- "Claude Code will see this screen when you hand back."
- Note field: "Tell Claude Code what you changed (optional)", with the example "Signed in as the test buyer."
- Buttons: **Hand back**, **Keep private**.

**States to draw:** waiting for you; private; check before handing back; handed back (chat row "You had control for 3 min · note sent"); connection lost while private ("Still private and paused. Claude Code can't continue"); CAPTCHA version ("Your turn: the site wants to check you are a person").

### 4. An agent is using this Mac

**Shows:** a full macOS desktop with another app in front, not our window.

**Elements**

- Bar at the top centre, 44 high, on top of all windows, amber dot: "Claude Code is using this Mac · Simulator" · **Pause** · **Stop**.
- Menu bar item, amber, with an open menu: "Claude Code · Move orders to a new table", "Using: Simulator", "Since 14:10", "Pause", "Stop  ⌃⌥⌘⎋", "Open session".
- Thin amber outline around the window that the agent uses.

**Before it starts** (inset, sheet in our window)

- Title: "Let Claude Code use this Mac?"
- "This is your real desktop, not a separate one."
- "It can use: Simulator (Full)". "It sees only the windows of these apps."
- "It acts as you, in the accounts you are signed in to."
- "Using your mouse or keyboard pauses it."
- "Stop does not undo what it already did."
- Buttons: **Allow with Touch ID**, **Use its own desktop on build-01**, **Cancel**.

**States of the bar**

| State | Copy | Buttons |
|---|---|---|
| Working | "Claude Code is using this Mac · Simulator" | Pause, Stop |
| Only looking | "Claude Code is looking at Simulator" | Pause, Stop |
| Paused by you | "Paused because you used the mouse" | Resume, Stop |
| Needs you | "Claude Code needs you" | Open, Stop |
| Stopped | "Stopped. Nothing is using this Mac" | Allow again, Close |
| Not confirmed | "Not sure it has stopped" | Force stop |

After Stop, the session shows: "You stopped computer use at 14:12. Claude Code can still edit files and run commands." with **Stop the whole turn**.

### 5. Proof and pull request

**Shows:** the end of the run. The chat has the result card, and the panel shows the proof.

**Result card**

- "Refunds in Acme Admin · 3 of 4 passed · 1m 48s · commit 4f2a91c"
- "Opened the order: passed", "Refunded one item: passed", "New total: failed. Expected $24.00, saw $48.00", "Refund in the list: passed".
- Small text: "Pictures taken by the app. Results are Claude Code's reading of them."
- Buttons: **Fix the total**, **Show proof**, **Add to pull request…**

**Proof panel**

- Tabs: "Before and after", "Clip", "Steps".
- Before and after: two pictures with labels "Before · main 81c0d2e" and "After · 4f2a91c", and a switch for side by side or slider.
- Clip: 0:32, step marks on the time bar, the failed step in red, caption "Step 3: check the new total".
- "Open the desktop" to try it yourself.

**Add to pull request** (sheet)

- "Add proof to #218 in acme/acme-api"
- Files with checkboxes and sizes: "Before and after, 2 pictures, 640 KB", "Clip, 0:32, 6.1 MB".
- Amber line for a public repository: "This repository is public. Anyone can open these files."
- "Look for names, tokens and email addresses first."
- Buttons: **Add to pull request**, **Cancel**.

**States to draw:** all passed; one failed; out of date ("Taken before the last 2 edits", **Run again**); no "before" ("Couldn't run main: the build failed"); file too large ("Clip is 14 MB. This plan allows 10 MB", **Make it smaller**); pictures deleted after 7 days.

## Not verified

- **No product was run.** Descriptions come from documentation, public source code, and three screenshots in the T3 Code pull request.
- **The Cua Driver must be checked** for single-window capture, leaving an app out of capture, checking the target just before input, releasing held keys, and refusing calls in the middle of a batch. Many "Yes" answers above depend on this.
- **On macOS:** ignoring clicks made by software, the effect on assistive tools, Touch ID against accessibility presses, the shortcut, and telling your input apart from the agent's.
- **Agents:** how Claude Code, Codex and OpenCode react to a long wait, a refusal, or the hand-back message, and their time limits for a tool call.
- **Whether agents call `confirm_action` reliably.** T3 Code's sign-in test suggests that tool wording matters a lot.
- **Claude's built-in computer use through the SDK:** based on one open issue.
- **T3 Code #54979 is unmerged** and can change. I read its description, screenshots and most of the policy file.
- **Seen only as a forum report:** the 60 GB of recordings.
- **Streaming quality over Tailscale** was not measured.
- **`gh --attach`** was not tried with private repositories or video.
- **All numbers without a link are proposals:** 7 days, 2 GB, 60 seconds, 1 second, and sizes. The 2 hour and 24 hour limits copy Claude.
