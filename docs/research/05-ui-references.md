# UI references and design direction

Date: 2026-12-31. Input for the high-fidelity mockups. Frame size used throughout: 1440x900 at 1x.

## 1. What this is based on

**Looked at as images**

- The user's reference screenshot, including pixel sampling.
- Mobbin web screens and flows, as low-resolution previews. Every Mobbin link below was seen.
- Conductor: [homepage app screenshot](https://www.conductor.build/conductor-app-hero-dark.webp).
- Superset, now called Paradev (`superset.sh` redirects to `paradev.com`): [home composer](https://docs.paradev.com/) and [diff viewer](https://docs.paradev.com/diff-viewer).
- Emdash: [main window](https://emdash.com/docs) and [agents settings](https://emdash.com/docs/providers). `emdash.sh` redirects to `emdash.com`.
- T3 Code: [README hero image](https://github.com/pingdotgg/t3code).
- Zed: [ACP Registry page screenshot](https://zed.dev/blog/acp-registry).

**Read as documentation text only, no screenshot seen**

- Claude Code desktop: [desktop reference](https://code.claude.com/docs/en/desktop.md), [SSH sessions](https://code.claude.com/docs/en/desktop-ssh.md).
- Codex app: [review pane](https://learn.chatgpt.com/docs/code-review?surface=app), [remote connections](https://learn.chatgpt.com/docs/remote-connections). The old `developers.openai.com/codex/app` pages redirect here.
- Zed: [agent panel](https://zed.dev/docs/ai/agent-panel.md), [tool permissions](https://zed.dev/docs/ai/tool-permissions.md).
- Emdash: [connect a machine](https://emdash.com/docs/remote-development/ssh-connections), [manage machines](https://emdash.com/docs/remote-development/machines), [remote projects](https://emdash.com/docs/remote-projects).
- ACP: [tool calls](https://agentclientprotocol.com/protocol/tool-calls).

Most doc pages were read through a summarising fetch tool. Check exact label wording before quoting it in the product.

**Not verified**

- Raycast: no result on Mobbin, and its site was not opened. Nothing here relies on it.
- Linear: seen only as a light-mode integrations settings page on Mobbin.
- Cursor: seen as its web agents page on Mobbin, not the desktop editor.
- Points tagged **[from memory]** or **[proposal]** have no source in this pass.

Most Mobbin results are light mode. They are cited for structure, not colour.

## 2. References per screen

### (a) Session workspace

| Reference | Take | Avoid |
|---|---|---|
| [T3 Code](https://github.com/pingdotgg/t3code) (image) | Session rows with project, title, branch and agent icon. The time slot is replaced by a status word when it matters: amber "Approval", green "Done". A finished turn collapses to "Worked for 2m 14s >". A "3 changed files +71 -2, Open diff" card ends the turn. | Three-line rows at about 85 px each in the image. Only eight sessions fit. |
| [Conductor](https://www.conductor.build/conductor-app-hero-dark.webp) (image) | Three columns: sessions, chat, changes. Tool calls fold into one line ("17 tool calls, 3 messages"). User messages are right-aligned blocks; agent text has no bubble. The right pane has All files / Changes 74 / Checks tabs. | A coloured full-width header band for "Ready to merge". It outshouts the chat. |
| [Superset / Paradev diff viewer](https://docs.paradev.com/diff-viewer) (image) | File header with path, copy, +11 -9 and Viewed. Muted diff backgrounds with a stronger word-level highlight. Hatched filler for missing lines. File list with change counts. | Three dense panes plus commits and ports in one view. |
| [Snowflake](https://mobbin.com/screens/f63ee0d2-39f5-4d48-a6d5-cd8dccff64a4) (Mobbin) | A "Changed 1 file, Undo, Keep all" bar docked on top of the composer, plus Undo / Keep per hunk and "1 of 3" navigation. | Blue primary buttons repeated on every hunk. |

Also useful:

- [GitHub agents](https://mobbin.com/screens/f621ecbc-de97-4a84-b0e0-0ca92fc3fdc3): setup steps shown as plain monospace lines, and the placeholder "Steer active session while agent is working".
- [Devin review](https://mobbin.com/screens/e48cb198-fd26-4a92-b17a-a988aa5cbef8): file tree in the sidebar, collapsed "All 362 lines" context rows.
- [Cursor agents](https://mobbin.com/screens/ef7c23a0-61cc-4d41-8988-7c3d84610f2f): session list grouping by project, date or status, with filters.

**Permission prompt**

- T3 Code's phone image shows an "APPROVAL NEEDED" label, the command, then Allow once / Allow session / Decline. The composer stays usable: "Send a message to decline an...".
- Zed documents Allow once, Deny once, Always for the tool, and Always for the pattern.
- ACP defines four option kinds: `allow_once`, `allow_always`, `reject_once`, `reject_always`. The agent stores an "always" decision and decides its scope, so the UI must not promise a scope that the agent did not state. Render the agent's own option names **[from memory: each option carries a name]** and use the kind only for order and style.
- [Gumloop](https://mobbin.com/screens/a0c0e7b0-88bb-4a89-904a-d88ee892a8dd) puts waiting sessions in a "Pending Approval" group in the sidebar. Take this.
- Avoid the modal approval in [Relevance AI](https://mobbin.com/screens/cf5634be-2e4c-4499-97c3-e761293bdd80). It hides the context that the user needs to decide.

**Tool call states** come straight from ACP: `pending`, `in_progress`, `completed`, `failed`. Kinds such as `read`, `edit`, `search`, `execute` and `fetch` map to icons.

### (b) Marketplace > Apps

| Reference | Take | Avoid |
|---|---|---|
| User's screenshot | Two-column rows with no card borders, section title plus count, "See all", quiet grey Connect. | Descriptions cut to about 28 characters. The Connect button repeats 18 times with equal weight. |
| [Perplexity connectors](https://mobbin.com/screens/0ec58242-0f9f-4c7a-b341-16eda9d63d67) (Mobbin, dark) | A "Connected" section first, showing the account. Filter chips: Discover, All, Connected, Available. A "Custom connector" button at the top right. | Horizontal carousels inside each category. |
| [Higgsfield connectors](https://mobbin.com/screens/9c8ede71-1eeb-45bd-bf83-b111a6599d66) (Mobbin, dark) | Two columns with an icon-only "+" leaves far more room for descriptions. | No sections, no visible connected state. |
| [Luma connectors](https://mobbin.com/screens/19493eb3-cf24-4925-b2c7-049562392f04) (Mobbin, dark) | Connected rows show a green dot and chevron instead of a button. "Add custom connector: Connect a remote MCP server" is the last row. | One column wastes width with 100+ apps. |

### (c) App detail and connect flow

| Reference | Take | Avoid |
|---|---|---|
| [Claude connectors](https://mobbin.com/screens/2eb6c9a1-64f2-46a8-9cf8-ba9b1897ba86) (Mobbin) | Tools grouped as Interactive and Read-only with counts. A group-level "Always allow" menu plus a three-way control per tool: allow, ask, block. | Icon-only controls with no labels. Add tooltips and a legend. |
| [Figma manage connector](https://mobbin.com/screens/7bd717fe-d815-4484-bec4-da5c1a081cd5) (Mobbin) | Read tools / Write tools tabs, visible MCP URL, default "Ask to run". | A full-width red Disconnect button. |
| [Vercel integration](https://mobbin.com/screens/f9ebd5a4-c177-4ad4-badd-c686bd3304cb) (Mobbin) | Back link, icon, name and action on one line; a facts column at the right (type, category, links). | A large marketing preview above the facts. |
| [Cursor "Add a Custom MCP"](https://mobbin.com/screens/36140f05-3f51-48f7-b85b-9bd81bf7686a) (Mobbin) | Label-left form, URL / Command switch, header key-value pairs, "Edit JSON" at the bottom left. | No authentication field and no test step. |

Also useful:

- [Slack consent page in the Notion flow](https://mobbin.com/flows/7ebf1f4f-6b89-4d52-805f-7d201d4a8e8e): splits "can view" from "can take action". After success the row reads "Connected to <workspace>".
- [AirOps](https://mobbin.com/screens/96797b59-0f9a-499f-a407-9752fb0888af): field help states exactly how the token is sent. Its connection error appears in a corner toast that is easy to miss. Put the error in the dialog.
- [Perplexity custom connector](https://mobbin.com/screens/6001647d-4924-4670-aa74-cb0ade251ab2): OAuth client fields and transport under "Advanced", with a trust checkbox.
- [Plane](https://mobbin.com/screens/f46f5a4b-00ea-4816-acc5-c1d4031c1853): None / OAuth / Headers as three radio rows.

### (d) Marketplace > Agents

| Reference | Take | Avoid |
|---|---|---|
| [Zed ACP Registry](https://zed.dev/blog/acp-registry) (image) | Version beside the name, agent ID and repository icon at the right, All / Installed / Not Installed switch, Install becomes a disabled "Installed". | It shows no sign-in or update state. The ID competes with the description. |
| [Emdash agents](https://emdash.com/docs/providers) (image) | One row per agent, green dot plus "Detected", settings icon. | A long list where every row looks the same. |
| [Stripe apps](https://mobbin.com/screens/747f4516-81a9-49c8-a695-d28175985b10) (Mobbin) | An "Update required" badge beside the name. The Update button appears only on that row. | Three lines of metadata per row. |
| [Wix manage apps](https://mobbin.com/screens/b82dd194-8fcb-4376-b59d-eedab4e5a1db) (Mobbin) | An "Action required" group with a count above "Installed". | Saturated buttons on every row. |

Emdash installs agents per machine (Settings > Machines > machine > Agents). Our agent state is therefore per server, not global. This affects the layout more than any visual choice.

### (e) Servers list and detail

| Reference | Take | Avoid |
|---|---|---|
| [Tailscale machines](https://mobbin.com/screens/7060540b-2ee8-4d9d-b37d-80ce117a9188) (Mobbin) | Name with owner below, address, version with OS below, "Connected" or last-seen time, overflow menu. | A permanent onboarding panel under the table. |
| [Vercel deployments](https://mobbin.com/screens/e9576405-bcef-419a-922a-8fb84b044a54) (Mobbin, dark) | Two-line rows split by hairlines. Status is a coloured dot plus a word; the rest stays grey. | Six filter controls. A personal tool has few servers. |
| [Emdash machines](https://emdash.com/docs/remote-development/machines) (docs) | Detail sections: System, Workspaces, Conversations, Agents, MCP, Skills. Runtime state is separate from SSH state: "A working SSH connection doesn't always mean the runtime is ready." | Hiding machines inside Settings. |
| [Supabase project home](https://mobbin.com/screens/782baf2b-1d87-4a1c-a461-a87acc585ba9) (Mobbin, dark) | Compact label-and-value status grid and one line for CPU, disk, RAM and connections. | Large charts of low-value data. |

[Render](https://mobbin.com/screens/eaa7bbd9-5605-4cbe-b6a6-59697d900c6b) adds an event timeline beside metrics, which explains drops in connection.

### (f) Add server

| Reference | Take | Avoid |
|---|---|---|
| [Claude Code desktop SSH](https://code.claude.com/docs/en/desktop-ssh.md) (docs) | One "SSH host" field that accepts a config alias, `user@host`, or an `ssh` command. Then Test connection, a first-time host key dialog ("Trust and connect"), a folder picker, and a trust question. | Many small dialogs in a row. Merge them into one dialog with steps. |
| [Emdash connect a machine](https://emdash.com/docs/remote-development/ssh-connections) (docs) | A list of aliases from `~/.ssh/config`; Password / SSH key / Agent; ProxyJump under Advanced; a runtime check after SSH works. | Leaving the runtime install to a different tab. |
| [Tailscale add device](https://mobbin.com/flows/a20bdd03-774a-49df-b900-e85b003af39c) (Mobbin flow) | Choice of route first, instructions second. | Email invitations; they don't apply here. |
| [Klaviyo SSH key](https://mobbin.com/flows/2b6a956d-c70a-4132-a872-ca79f20ae117) (Mobbin flow) | Error text directly below the field. | "Your SSH Key is invalid" does not say how to fix it. |

### (g) New session composer

| Reference | Take | Avoid |
|---|---|---|
| [Superset / Paradev home](https://docs.paradev.com/) (image) | Best match. Agent, model and mode inside the box. Device, project and branch in a row below it. | The large logo and the tall gap above the box. |
| [Claude Code web](https://mobbin.com/screens/4ba51de5-d1f7-4102-af6a-2da18e34cc0d) (Mobbin) | An attached tray under the box for repository and environment. | Promo cards below. |
| [Cursor MCP menu](https://mobbin.com/screens/0febde4f-4089-4c53-a831-04a7f745c2b2) (Mobbin) | A searchable menu with a toggle per server and an inline "Login" when it needs sign-in. | "MCPs" as the label. Use "Apps". |
| [Codex web](https://mobbin.com/screens/ce38ca22-4439-40a6-8777-0eb2d6318530) (Mobbin) | One question as the title, then the box, then recent tasks. | Three large example cards. |

Emdash offers New worktree / Existing workspace / Repository root as the task location.

## 3. Design direction from the user's screenshot

### Scale assumption

- The file is 2576x1089 px and marked 72 dpi. Hairlines spread over two pixels and row spacing is fractional (65.8 px), so the image was resized. The original pixel ratio cannot be recovered from the file.
- The lettering matches the macOS system font (SF Pro). I rendered the same strings with that font and compared widths. Seven strings agree on **about 1.10 image px per 1x px** (range 1.09 to 1.11): five at 14 px, one description at 13 px and the page title at 22 px.
- Values at 1x below are image px / 1.10, then rounded to a usable grid. The fit also works at 1.04 (15/14 px text) and 1.17 (13/12 px text), so treat sizes as accurate to about 6%.
- Colours need no correction. The embedded monitor profile changes these greys by nothing measurable when converted to sRGB.

### Colours

"Sampled" values are flat fills read from the PNG. Text values are estimates, because anti-aliasing and resizing alter thin strokes.

| Token | Hex | Basis |
|---|---|---|
| `bg/rail` (window frame, icon rail) | `#0D0D0D` | Sampled |
| `bg/surface` (sidebar and main) | `#141414` | Sampled; both panes are identical |
| `bg/input` | `#222222` | Sampled |
| `bg/control` (Connect, selected nav) | `#242424` | Sampled |
| `bg/rail-selected` | `#252525` | Sampled |
| `bg/primary` (Add custom) | `#F0F0F0` | Sampled |
| `border/hairline` (panel edge, dividers) | `#1B1B1B` | Sampled; 1.07:1 on the surface |
| `border/input` | `#292929` | Sampled |
| `text/primary` | `#FAFAFA` | Estimate; strokes peak at `#FFFFFF` |
| `text/nav` (inactive nav) | `#D6D6D6` | Estimate |
| `text/secondary` (descriptions, counts) | `#8E8E8E` | Estimate; about 5.6:1 on the surface |
| `text/on-primary` | `#141414` | Estimate |
| `icon/muted` (search icon) | `#6D6D6D` | Estimate; 3.0:1 on `#242424`, so never use it for text |

Additions the screenshot does not cover **[proposal]**. Contrast ratios are calculated.

| Token | Hex | Use |
|---|---|---|
| `bg/raised` | `#1A1A1A` | Permission card, composer, dialogs, tool output |
| `bg/hover` | `#1D1D1D` | Row hover |
| `bg/control-hover` | `#2C2C2C` | Button hover |
| `border/strong` | `#2A2A2A` | Card, dialog and composer edges |
| `status/green` | `#4CC38A` | Connected, done (8.3:1) |
| `status/amber` | `#E2A336` | Needs approval, needs sign-in (8.4:1) |
| `status/red` | `#F2777A` | Failed, offline error (6.8:1) |
| `status/blue` | `#6EA8FE` | Running, links, focus ring (7.6:1) |
| `diff/add` and `diff/add-word` | `#1D2A22`, `#284430` | Sampled from Superset's screenshot |
| `diff/del` and `diff/del-word` | `#2D1F20`, `#452626` | Sampled from Superset's screenshot |

Rules:

- Colour is only for status and diffs. App and agent logos are the only other colour.
- The white button appears once per view. Everything else is grey.
- Depth comes from fill steps, not shadows. Use a shadow only on menus and dialogs.
- Dividers at `#1B1B1B` are almost invisible. Keep them for sections, but use `#2A2A2A` where an edge marks a control.

### Type

SF Pro via the system font stack; SF Mono for code, commands, paths and versions.

| Role | Size / line | Weight |
|---|---|---|
| Page title | 22 / 28 | Semibold |
| Section header, sidebar title | 14 / 20 | Semibold |
| Body, row title, nav, button | 14 / 20 | Medium for titles and buttons, regular for body |
| Page subtitle | 14 / 20 | Regular, secondary |
| Description, counts, metadata | 13 / 18 | Regular, secondary |
| Code, diff, terminal | 12 / 18 | Mono |
| Badge, timestamp | 12 / 16 | Regular **[proposal]** |

### Metrics

| Element | Image px | Token at 1x |
|---|---|---|
| Rail width | 51 | 48 |
| Rail item | 34 x 37, pitch 40.3 | 32 x 32, pitch 36, icon 18 |
| Secondary sidebar | 391 | 356 measured; use **264** at 1440 |
| Nav row | 32 high, pitch 36.3 | 28 high, pitch 32, 12 inset |
| Panel radius (top left) | about 12 | 12 |
| Content column | 885 | 804 measured; use **800** |
| Search and primary button | 32 high, 8 gap | 32 high, 8 gap |
| Row button (Connect) | 108 x 32 | 96 x 28 |
| App icon tile | 38.4, radius about 10 | 36, radius 9 |
| App row pitch | 65.8 | 60 |
| Column gutter between app pairs | 41 | 36 |
| Section pitch (header plus three rows) | 278.9 | 252 |
| Control radius | 6 to 8.5 | 8 |

Spacing scale: 4, 8, 12, 16, 24, 32, 40.

## 4. Layout decisions at 1440x900

### Shell, all screens

- Title strip: y 0 to 36, `bg/rail`, draggable. It is needed because macOS window controls are wider than the 48 px rail. The reference does not show window controls.
- Rail: x 0 to 48. Top: Sessions, Servers, Projects. Bottom: Marketplace, Settings, avatar. Tooltips with shortcuts on hover.
- Panel: x 48 to 1440, y 36 to 900, top-left radius 12, 1 px `#1B1B1B` edge.
- Sidebar: x 48 to 312 (264 wide). Main: x 312 to 1440 (1128 wide).
- Centred column: 800 wide, x 476 to 1276.
- Page title starts 40 below the panel top.
- Focus ring: 2 px `#6EA8FE` with 2 px offset. The reference shows none.

### (a) Session workspace

- Columns: sessions 264, chat 608 (x 312 to 920), review 520 (x 920 to 1440). With review closed, the chat column is 720 wide and centred.
- Session list: "New session" row, then a "Needs you" group, then groups by project. Rows are 52 high with two lines:
  - Line 1: title, then time or a status word.
  - Line 2: agent icon, server name, and +71 -2.
- Status words: Approval (amber), Running (blue spinner), Done (green until opened), Failed (red), Offline (grey). Always use a word or shape with the colour.
- Chat header, 44 high: title, then agent, server and branch as quiet text. Review toggle at the right.
- Transcript: 560 wide, 24 side margins. User message is a right-aligned `#242424` block, max 440 wide. Agent text has no bubble.
- Tool calls: 28 high lines with kind icon, verb, target in mono, duration. Consecutive finished calls fold to "7 tool calls". Running and failed calls stay open. Output is a `#1A1A1A` block capped at 200 high.
- Permission card: docked directly above the composer, `#1A1A1A`, 1 px `#2A2A2A` border, amber icon. It shows the agent, server, working directory and full command in mono. The transcript line reads "Waiting for approval".
  - Buttons in order: Allow once (white), the agent's "always" option (grey), Reject (text).
  - Shortcuts are shown on the buttons. Never focus Allow by default.
- With several requests, show "1 of 3". Do not stack cards.
- Composer: 560 wide, 96 minimum height, radius 12. Placeholder while running: "Steer the agent or queue a message". Stop replaces Send.
- Review pane: header 44 with scope menu (Last turn, Uncommitted, Branch), then file list capped at 200 high, then a **unified** diff. Side-by-side needs more than 520 px, so offer it only when the pane is expanded.
- Diff: 18 line height, 40 gutter, file header 36 with path, counts and Viewed. Per-hunk Keep / Undo appears on hover and on keyboard focus.

### (b) Marketplace > Apps

- Sidebar: "Marketplace" title, then Apps, Agents, Skills. Add a count for items that need attention.
- Header: title, subtitle, then search (flexible) plus "Add custom" (white).
- Below search: All, Connected, Needs attention.
- First section is "Connected", shown only when it has items. Category sections follow with count and "See all".
- Grid: two columns of 374 wide with a 36 gutter and 8 inset. Rows are 36 high tiles at 60 pitch. Three rows per section, so 2.5 sections fit without scrolling.
- The whole row opens the detail. The button is a shortcut.
- Right-hand control by state:
  - Available: grey "Connect".
  - Connecting: spinner and "Waiting for browser".
  - Connected: green dot and account name, no button.
  - Needs sign-in: amber "Reconnect".
- To gain description width, the button is icon-only "+" below 1280 px window width.

### (c) App detail and connect flow

- Detail is a page in the same column, not a dialog. Back link "Apps" at the top.
- Header: 48 tile, name 22, one-line description, action at the right.
- Body: 536 main column, 24 gap, 240 facts column (publisher, sign-in method, endpoint, links).
- Before connecting, the main column shows "What agents can do", split into Read and Write tools.
- After connecting, it shows the account, "Available to" (which agents and servers), then tool permissions. Each tool row is 40 high with Allow / Ask / Block. Write tools start on Ask.
- Connect dialog: 480 wide, radius 12, one dialog with three variants:
  - **OAuth:** a line on what opens, "Continue in browser", then a waiting state with "Copy link" and "Cancel". The result returns to the same dialog.
  - **API key:** one masked field with reveal, a "Get a key" link, where the key is stored, and "Test and connect".
  - **Custom MCP server:** name, Remote URL / Local command switch, authentication (None, OAuth, Headers), Advanced, and "Edit JSON".
- Local command servers need a "Runs on" choice, because the command must exist on that server.
- Errors stay in the dialog: what failed, the server's reply, and one action. No toast for errors.

### (d) Marketplace > Agents

- Same page frame as Apps, but **one column** of 800-wide rows. The state needs the space.
- Header adds a "Server" menu beside search. All states on the page refer to that server. Default is "This Mac".
- Rows are 64 high: 36 tile, name and version, description, then status and action at the right. A small "Also on 2 servers" sits in the metadata.
- Order: "Needs attention", "Installed", "Available".
- States and actions:

| State | Right side |
|---|---|
| Available | "Install" (grey) |
| Installing | Progress text and Cancel |
| Installed, no sign-in | Amber "Sign in needed", "Sign in" |
| Ready | Green dot "Ready", overflow menu |
| Update available | "Ready", then "Update to 0.15.0" |
| Failed | Red "Install failed", "View log", "Retry" |
| Missing requirement | "Needs Node 20 on build-01", "How to fix" |

- An update never interrupts running sessions: "Updates when 2 sessions finish".
- Expanding a row shows ID, licence, source link, and the command that will run.

### (e) Servers

- List: sidebar shows servers with status dots, and main shows the selected server. With no selection, main shows the table in a 960-wide column (x 396 to 1356).
- Table rows are 56 high. Columns: name with address below, status, agents, sessions running, CPU and memory as text, last seen.
- Status has two parts and names the broken one: "Connected", "Runtime not running", "Unreachable, 12 min".
- Detail header: name, address, status, "New session" (white), overflow menu.
- Tabs: Overview, Agents, Projects, Apps, Settings.
- Overview: a facts row (OS, CPU, memory, disk, runtime version, latency), then running sessions, then recent events. One sparkline each for CPU and memory, 32 high. No full charts.
- "This Mac" is always the first server and cannot be removed.
- An offline server keeps its sessions listed with "Last seen" and a Reconnect button.

### (f) Add server

- One dialog, 560 wide, fixed at 520 high so that it does not jump between steps.
- Step 1, **Connect:** SSH host field with alias suggestions from the SSH config. Help text: "An alias, user@host, or an ssh command". Advanced holds port, key file and jump host. Optional display name.
- Step 2, **Check:** a live checklist with one line each: Reach host, Verify host key, Sign in, Check system, Install runtime.
  - The host key line expands in place with the fingerprint and "Trust and continue".
  - Before installing, it states the path and size on the server and waits for "Install".
  - A failed line shows the command output and "Try again". Earlier lines keep their result.
- Step 3, **Ready:** agents found on the server with Install buttons, and "New session on build-01" (white).
- Empty Servers page: the same three steps as text, plus "Add server". No illustration.

### (g) New session

- The session sidebar stays. The composer block is 680 wide, centred in main (x 536 to 1216), with its top at about y 300.
- Title: "What should the agent do?" at 22, semibold.
- Box: 680 x 136 minimum, radius 12, `#1A1A1A`. Bottom row holds agent, mode and model at the left; Apps, attach and Send at the right.
- Tray below the box, 40 high: server, project, branch, and location (New worktree or Project folder).
- Picker order follows dependency: server, then project, then agent. Each menu row shows readiness for the chosen server.
- Apps button shows up to three logos and a count. Its menu is 320 wide with search and a toggle per app. Apps that need sign-in show "Sign in" in place of the toggle.
- If the choice cannot run, a single line appears between box and tray and Send is disabled. Example: "Codex isn't installed on build-01. Install".
- Remember the last server, agent and apps per project.
- Below: up to four recent sessions as 36-high rows. No example cards.
- Cmd+N opens this page. Cmd+Enter sends.

## 5. Open points

- Whether the session list belongs in the 264 sidebar at all window widths. Below 1200 px, collapse review first, then the sidebar.
- Whether the app needs a light theme. Tokens above are named by role so that one can be added.
- The exact sign-in and update data that the ACP registry exposes. The states in (d) assume that the app can detect both.
