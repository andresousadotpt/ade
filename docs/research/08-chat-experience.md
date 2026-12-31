# Chat experience: what the app should do at each moment

> **Changed later:** a secret you type is now saved for the project by default. "Only for this session" is a choice. See [19](19-environment-and-secrets.md).

Date: 2026-12-31. Input for mockups at 1440x900. Colours, type sizes and the shell come from [05-ui-references.md](05-ui-references.md) and are not repeated here.

## Summary

**The idea.** A run of work is long, and the moments that need you are short. The chat should therefore do two jobs: keep one obvious place for what the agent needs now, and keep a record that you can read in a minute later.

Ten decisions carry the design:

1. **One request slot.** Questions, approvals, plans and "please do this yourself" all appear in the same card, docked on top of the composer. Only one shows at a time, with "1 of 3".
2. **The composer always says what sending will do.** Its label changes to "Answer", "Deny and send" or "Send at next step". Typed text never cancels a request by surprise.
3. **One set of keys for every card.** Numbers pick, Enter confirms, Esc puts the card away. Esc never answers or denies.
4. **Decisions stay in the transcript.** An answered question keeps the question and the answer in view, outside the folded work.
5. **An approval names the machine and shows the whole command.** The app never adds an "always" promise that the agent did not make.
6. **Finished work folds to one line**, "Worked for 21m". Images shown to you, decisions and unsolved errors stay out of the fold.
7. **Images open in a full-window viewer** with a filmstrip of the whole session, fit and actual size, compare, and region comments.
8. **Region comments go to the agent as the original image, a crop, coordinates and your words**, not as paint over the pixels.
9. **Waiting messages say when the agent will read them.** "Steer" and "queue" depend on the agent, so the words describe the timing.
10. **The end of a turn is a result, not a paragraph.** It lists changes, checks that really ran, and the pull request, with one main action.

**What limits this.** With ACP v1, an agent takes a new prompt only after the current turn ends, permission buttons belong to the agent, and forms cannot always accept your own words. Each moment below says what to show then.

**How to read this.** "What others do" is sourced. Everything under "Recommendation" is my opinion, informed by those sources. **[Inference]** marks a technical conclusion that no source states.

## Shared rules

### Layout

| Element | Review panel closed | Review panel open |
|---|---|---|
| Chat column | 720, centred in the 1128 main area | 608 (x 312 to 920) |
| Transcript, cards and composer | 672 | 560 |
| User message, maximum | 480 | 440 |

- From bottom to top: composer, request card, waiting messages, status line, transcript.
- The request card joins the composer: same width, no gap, square corners where they meet. It takes at most half of the column height and scrolls inside.
- When a card is open, its confirm button is the only white button. Send turns grey.
- The transcript keeps its scroll position when a card opens. It shrinks from the bottom.

### Keys

| Key | Action |
|---|---|
| `Option+1` to `Option+9` | Pick an option in the open card, even while typing |
| `1` to `9`, arrows, `Space` | Pick, once the card has focus |
| `Enter` | Press the focused button |
| `F6` | Move between session list, transcript, card, composer and panel |
| `Esc` | Close the top layer: menu, then viewer, then card |
| `Esc` twice, or `Cmd+.` | Stop the agent. The first Esc shows "Press Esc again to stop" for 2 seconds |
| `Cmd+Shift+A` | Go to the next session that needs you |
| `Cmd+F` | Find in this session |
| `Cmd+Up`, `Cmd+Down` | Previous or next message of yours, when the composer is empty |
| `Cmd+Shift+D` | Open or close changes |
| `Ctrl+O` | Switch between Normal and Everything |

Why these choices:

- **Enter presses the focused button and nothing else.** Conductor changed to exactly this: "Pressing Enter now presses the focused button instead of approving a tool request or sending a different message" ([0.105.0](https://www.conductor.build/changelog/0.105.0-gpt-6-3-astra)).
- **A card never takes focus from the composer.** It also ignores clicks and keys for its first 500 ms, so that a request that appears under your pointer is not answered by accident. The 500 ms value is a guess to test.
- **Picking in an approval only moves focus to that button.** Enter then presses it. `Option+1` never approves on its own.
- **A draft that you started before the card appeared stays a normal message.** Its button keeps its old label until you pick an option, press `F6`, or click the card. Otherwise half a sentence could become a denial.
- **Esc needs a second press to stop.** Claude desktop and T3 Code stop on one Esc ([desktop docs](https://code.claude.com/docs/en/desktop.md#keyboard-shortcuts), [T3 keys][t3keys]). Warp asks for a second press within about 2 seconds when leaving a running conversation ([docs](https://docs.warp.dev/agents/local-agents/interacting-with-agents/)). Here Esc also closes cards and images, so one press too many would end a long run.
- Holding `Option` shows the numbers on the card. On layouts where `Option+digit` types a needed character, typing wins. T3 Code handles the same case ([source][t3question]).

### Where a waiting request shows

| Place | What it shows |
|---|---|
| Session row | Amber word: "Question", "Approval", "Plan" or "Your turn" |
| "Needs you" group | All such sessions, oldest first, with waiting time |
| Rail icon | One count for all servers |
| Mac notification | Only if that session is not on screen. Example: "build-01 · Fix checkout tests. Wants to run a command" |

Never show another session's request inside this chat. The user would approve it with the wrong context.

---

## 1. The agent asks a question

### What others do

| Product | Behaviour | Judgement |
|---|---|---|
| [Claude chat](https://mobbin.com/screens/34aa9592-2138-4be6-95f6-4aa7410e9bb9) (seen) | Card above the composer. Numbered rows, "1 of 2", "Something else" as the last row, Skip, and a key hint line | Best basic shape |
| [Unify](https://mobbin.com/screens/ca1f0060-e1ab-4ba2-98f9-6a9789f2afc4) (seen) | "Both (Recommended)" with a description, number keys, Previous / Skip / Next, a collapse button, and "Waiting for your answer 8s" in the transcript | Copy the collapse button and the status |
| [Productboard](https://mobbin.com/screens/a4aa36d8-9151-4cc1-bec6-704a1bb846ce) (seen) | "Recommended" badge, but that option is already selected | Copy the badge, not the preselection |
| [Emergent](https://mobbin.com/screens/2c8a196a-de8f-403c-a06a-5cb746cf7e9a), [Cofounder](https://mobbin.com/screens/52d55c74-ed5e-4f4f-adbf-40715cb4bb66) (seen) | "Auto-answer"; "Decide all" and "Decide this one" | Says more than "Skip" does |
| T3 Code ([source][t3question]) | The composer is the "own answer" field. A single choice moves on after 200 ms. Typing replaces the choice. The card collapses to one line. Attachments work in custom answers ([docs][t3composer]) | One text field is right. Moving on by itself is too fast |
| [Warp](https://docs.warp.dev/agent-platform/local-agents/interacting-with-agents/agent-questions/) | "Skip all" tells the agent that you skipped. The finished card can be opened to review the answers. A profile sets "Never ask", "Ask unless auto-approve" or "Always ask" | Copy the review and the honest skip |
| [Cursor 2.4](https://cursor.com/changelog/2-4), [Conductor 0.86](https://www.conductor.build/changelog/0.86.0-share-your-loadouts) | The agent can keep working while a question is open (Codex in Conductor's case) | Show whether it is still working |
| [Claude Agent SDK](https://code.claude.com/docs/en/agent-sdk/user-input.md) | 1 to 4 questions, 2 to 4 options each, a header of at most 12 characters, multi-select, optional previews | Design for these sizes, but accept more |

**The failures teach more than the features.** Public bug reports for Claude Code describe answers being lost when:

- a message sent during an open question closes it and marks every question unanswered ([#112234](https://github.com/anthropics/claude-code/issues/112234), open);
- Enter on an empty "Other" field discards the whole form ([#106328](https://github.com/anthropics/claude-code/issues/106328), reported fixed);
- text typed in a multi-select question is recorded as empty ([#68235](https://github.com/anthropics/claude-code/issues/68235), closed).

Conductor also had to collapse the card "to read the chat behind it" ([0.105.0](https://www.conductor.build/changelog/0.105.0-gpt-6-3-astra)) and fix a question "hidden inside a collapsed group of tool calls" ([0.97.0](https://www.conductor.build/changelog/page/2)).

### Recommendation

- **The composer is the "Something else" row.** While the card is open, the composer shows "Or type your own answer" and its button says "Answer". There is one text field on screen, and images can be attached to an answer.
- **Picking does not send.** A number picks, Enter continues. A mistake costs nothing. ACP also requires that people can review and change a response before it is sent ([spec](https://agentclientprotocol.com/protocol/v1/elicitation)).
- **An option plus text means both.** The card shows "Postgres 16, with your note". With no option picked, the text is the answer.
- **Recommended is a badge.** Keep the agent's order and do not preselect.
- **Leaving is not answering.** Esc or the collapse button folds the card to one line. The composer then works as normal, and messages wait until the question is answered.
- **"Let the agent decide"** replaces "Skip", because it says what happens next.
- **Drafts survive** switching session, closing the app and losing the connection.
- No timer ever answers for you. Devin's 2025 planner went ahead after 30 seconds unless told to wait ([release notes](https://docs.devin.ai/release-notes/2025)); do not copy that default.

**Several questions**

- Show one at a time. The header holds a tab per question using its short label: "Database", "Migration", "Tests". A tab gets a tick when answered.
- After the last one, show a review step: three lines of question and answer, each clickable, then "Send answers". One question has no review step.
- `Left` and `Right` move between questions when the card has focus. `Cmd+Enter` jumps to review when every question has an answer.
- If every question has a recommended option, add a quiet "Use all recommended" link. It fills the answers and goes to review.

**Multi-select**

- Square boxes, "Choose any that apply" beside the question, and a count on the button: "Continue with 2".
- "None of these" is the last box when zero is a valid answer. It clears the others. This differs from "Let the agent decide".

### Example copy

```text
 Database ✓   Migration   Tests                                  2 of 3   ⌄
 How should existing orders move to the new table?
 ( ) 1  Copy in the background        Recommended
        No downtime. Takes about two deploys.
 ( ) 2  Copy during a pause
        Simpler. Checkout is closed for about 5 minutes.
 ( ) 3  Start empty
        Old orders stay in the old table.
 Let the agent decide                              Back   [ Continue ⏎ ]
 ------------------------------------------------------------------------
 Or type your own answer
```

| State | Text |
|---|---|
| Transcript while open | "Waiting for your answer · 2m". If it is still working: "Asked you a question. Still working." |
| Card put away | "Question waiting: How should existing orders move? · Answer" |
| Composer with the card put away | "Send a message. The agent reads it after you answer." |
| After sending | "You answered 3 questions" |
| Agent moved on or stopped | "This question has expired. Send your answer as a message?" with the draft kept |

### What the transcript keeps

- One block, at the place where the agent asked. It sits outside "Worked for 21m", because a decision is content and not work.
- For each question: its short label, then the answer. "Database: Postgres 16". "Migration: Copy in the background". "Tests: You decide".
- Up to three pairs are always visible. Opening the block shows the full question, the unpicked options in grey, notes, images and the time.
- "Change" on hover fills the composer with "I changed my mind about Migration: ". It never rewrites history.

### Layout

- Card header 36. Question at 14/20 semibold. Option rows 52 with a description and 36 without. Selector 16, row inset 16. Footer 48.
- Four options with descriptions are about 300 high, which fits above the composer at 900.
- An option with a preview (code or a small mock) opens beside the list only when the column is 672 wide. At 560, show the preview below the highlighted row.

### Protocol limits

- ACP forms support single choice, multi-select, defaults, and an option title with a description ([schema](https://agentclientprotocol.com/protocol/v1/schema.md)). I found no field for "recommended". Read the text "(Recommended)" at the end of a label and turn it into the badge **[Inference]**.
- A form that allows only listed values cannot carry your own text. In that case the button must say "Decline and reply", and the text goes out as the next message **[Inference]**.

### States to draw

Single choice, option highlighted, multi-select with 2 picked, own text, option plus note, 2 of 3 with tabs, review step, sending, put away, answered (closed and open), expired, server offline.

---

## 2. The agent needs an action or approval

### What others do

- **Claude Code** offers a comment on both Yes and No. After No with a comment the agent continues; No without one stops the turn. "Don't ask again" lasts differently per tool: saved per repository for commands, until the session ends for file edits ([permissions](https://code.claude.com/docs/en/permissions.md)).
- **Zed** offers once, always for the tool, or always for a pattern. Its docs say that the file edit prompt shows the path and not the change ([docs](https://zed.dev/docs/ai/tool-permissions.md)). That is not enough to decide on.
- **T3 Code** shows invisible characters by name and says how many characters are hidden in a long command ([source][t3text]). Extra options go in a menu. A child agent's approval appears in the parent chat with a link to the child ([source][t3child]). Sending a message during a Claude approval declines it with your text ([docs][t3perm]).
- **OpenCode** rejects every other waiting request in the session when you reject one ([docs](https://opencode.ai/docs/permissions/)). Surprising; avoid it.
- **Plans:** [Gemini](https://mobbin.com/screens/c7dbab4c-ec0a-43f3-a888-f8c21e5be86b) (seen) puts "Edit plan" and "Start research" under a short outline. [Copilot](https://mobbin.com/screens/5e05dc5f-b40b-4df7-8c69-c81e71d20fcf) (seen) makes the plan editable. [Descript](https://mobbin.com/screens/d7b719a7-32f8-4ca8-b589-89aaf5facec2) (seen) puts "Approve plan" in the composer, so it is in reach after a long plan.
- **Doing it yourself:** Devin lets you use its browser to pass a CAPTCHA or MFA, then carry on ([docs](https://docs.devin.ai/work-with-devin/browser-auth)). Its secret card applies to this session unless you save it ([docs](https://docs.devin.ai/product-guides/secrets)).
- **Remote:** Claude desktop says that a task keeps running on the SSH machine after you disconnect, but can stop to ask in every mode ([docs](https://code.claude.com/docs/en/desktop-ssh.md)).

### Recommendation

**The card answers five things in order:** what, where, why, how far it reaches, and your choices.

```text
 Run this command on build-01?                              1 of 3  ‹ ›  ⌄
 Agent's reason: "Apply the new orders table before running the tests."
 ┌──────────────────────────────────────────────────────────────────────┐
 │ pnpm db:migrate --env staging                                        │
 └──────────────────────────────────────────────────────────────────────┘
 Folder ~/acme-api · branch orders-v2 · network allowed
 [ Allow once ]   Always allow pnpm db:migrate   Deny
 ------------------------------------------------------------------------
 Type a reason to deny, or what to do instead
```

- Show the server name in its server colour. Name "This Mac" too, so that the line never changes shape.
- Put the agent's reason in quotes. It is the agent's claim, not a fact that the app checked.
- Never cut a command silently. Past 160 px it scrolls, with "Scroll to read all of it".
- "Always" uses the agent's own words, on one line, with the full text in a tooltip.
- `Deny` alone denies. Text plus Enter gives "Deny and send". ACP v1's permission reply only picks an option, so send the text as the next message **[Inference]**.
- No countdown and no automatic approval.

**Variants**

| Request | Question | Body | Extra |
|---|---|---|---|
| Command | "Run this command on build-01?" | Full command | Folder, branch, network |
| File edit | "Change 2 files on build-01?" | First diff, unified, 8 lines, then "+1 file" | "Open diff" shows everything in the panel. The card stays docked |
| Network | "Let this command reach registry.npmjs.org?" | Host in 14 semibold, the command below | Say if the host is new in this session |
| App tool | "Send a message in Slack #releases?" | The exact message | Name the account |
| Plan | "Start work on this plan?" | Title and "5 steps · 4 files" | See below |
| Delete or force push | "Delete 214 files on build-01?" | Paths | Red text on the button, no "always" unless the agent offers it |

**Plan approval.** The plan is content, so it stays in the transcript, cut at 10 lines with "Read full plan". The full version opens in the right panel, where you can select a line and comment. The docked card has "Start work", a mode menu ("Ask before commands"), and "Ask for changes". With comments, the main button becomes "Send 2 comments".

**"Your turn".** Use this when the agent cannot do the step. It is amber, but not an approval.

```text
 Your turn: sign in to Vercel                                on build-01  ⌄
 1  Open the sign-in page                         [ Open in browser ]
 2  Check that the code matches                      KQPD-7F2M   Copy
 Waiting for the sign-in. The agent continues by itself.
 I can't do this                                                I've done it
```

- One line per step, with the button on the step.
- Say **where** the step happens. "Plug the phone into This Mac" matters when the agent runs on build-01.
- If the app can detect the result, "I've done it" stays grey and optional. If it cannot, that button is white.
- "I can't do this" opens the composer with "I can't do this because ".
- A secret gets a masked field, and names who can read it. The transcript keeps "You gave STRIPE_KEY for this session", never the value.

**Several requests**

- Order by arrival. "1 of 3" opens a small list with one line each.
- After an answer, the next card arrives with focus on the card and not on a button. Holding or repeating Enter therefore approves nothing.
- Requests that can no longer be answered leave the queue and stay in the transcript as "No longer needed".
- No "Allow all" in the first version. Answering one never answers another.

**Child agents.** Same slot, with one extra line above the question: "From test-writer, started by this session · Open". The answer goes to the child. The child's row in the parent transcript turns amber.

**Remote servers.** While a server is reconnecting, show the card with its buttons off: "build-01 is reconnecting. You can answer when it is back." Do not store an approval for later delivery, since it could arrive after the situation changed. Keep typed text. If another device answered first: "Allowed on another device at 14:02".

### What the transcript keeps

- Allowed: the normal tool line plus a quiet "allowed once". It may fold with the work.
- Denied: stays outside the fold. "You denied `git push --force`. Reason: use a new branch."
- "Your turn": "You signed in to Vercel · 14:06".

### States to draw

Command, file edit with the panel open, network, plan with comments, "Your turn" with a code, secret, 1 of 3 with its list open, child agent, reconnecting, answered elsewhere, expired, denied.

---

## 3. Images

### What others do

| Product | Behaviour |
|---|---|
| T3 Code ([dialog][t3dialog], [zoom][t3zoom]) | Click to open. Name and "(3/8)". Click or Enter toggles fit and 2x. Pinch or Ctrl+scroll zooms to 8x, `0` fits. Arrows pan when zoomed, else change image. "Add to chat". No actual size or compare in these files |
| T3 Code drawing ([source][t3annotate]) | Draw, arrow, text, erase, undo. Marks are painted into a new image file. The pencil appears only for items that carry an `edit` target, which I read as images in your draft |
| [Codex browser](https://learn.chatgpt.com/docs/browser.md) | "Annotate": click an element or drag an area, write a comment, then send |
| [FLORA](https://mobbin.com/screens/74aedb56-f761-4e55-845d-856d7928a6ad) (seen, dark) | "3 images" as an open group between text and steps, equal tiles in one row |
| [Asana](https://mobbin.com/screens/b27c383f-0712-4c39-bbb7-cb281bd101ce) (seen, dark) | Zoom at top centre, Download and "Add Feedback" at the right, arrows at the sides, filmstrip |
| [Linear](https://mobbin.com/screens/5e4dada4-6fa7-4ddc-b8af-f372af22e8a7) (seen) | Only zoom percent, download, copy, link and close |
| [Google Drive](https://mobbin.com/screens/85bdbb6d-bc3f-4a9c-86ee-9e0ae626d454) (seen) | Drag a rectangle, the rest dims, and the comment box opens beside it |
| [ClickUp](https://mobbin.com/screens/8541ac97-b6cb-44e5-885e-a862b6fe21ca), [Frame.io](https://mobbin.com/screens/ee704edf-a186-4f30-98ed-e15525a6ac59) (seen) | Numbered pins tied to a list at the right |
| [Air](https://mobbin.com/screens/efe31c3e-a86b-4880-bb81-0bdcc3d210d3) (seen, dark) | Side by side, Slider and Difference, with a lock that ties both views |
| [GitHub](https://docs.github.com/en/repositories/working-with-files/using-files/working-with-non-code-files) | 2-up, Swipe, Onion Skin |

### Recommendation: thumbnails

**Which images show.** Images that the agent presents in its message are always visible. Images that it only looked at while working stay in the fold, and the fold line gets a count and up to four 40 px tiles: "Worked for 21m · 8 images".

| Count | At 672 wide | At 560 wide |
|---|---|---|
| 1 | Its own shape, at most 420 x 280, never enlarged | At most 360 x 240 |
| 2 | Two tiles, 332 x 208 | 276 x 172 |
| 3 | Three tiles, 218 x 136 | 181 x 113 |
| 4 | Two rows of two | Two rows of two |
| 5 or more | Three per row, two rows, "+4" on the last tile | Same |

- Gap 8, radius 8, 1 px `#2A2A2A` edge. Without the edge, a dark screenshot disappears into the dark page.
- Crop tiles from the top, because the top of a screenshot identifies it. Mark long ones "Full page". Phone screenshots use contain and never crop.
- Group consecutive images under one line: "6 screenshots · Settings page". Do not mix images from different turns.
- Two images that the agent calls before and after get a joined tile with "Before" and "After", and open in compare.
- Hover shows Copy, Save and "Comment". Drag a tile to the composer or to Finder.
- States: loading (reserved space, no jump), failed ("Couldn't load from build-01. Retry"), file deleted (keep the thumbnail, "Original deleted").

**Images you attach.** Paste, drop or pick. They sit above the text in the composer as 56 px tiles with a remove button and upload progress to the session's server. After sending, they are 96 px tiles, right-aligned above your message. If the agent cannot take images, say so on the tile before sending: "Codex on build-01 can't see images. It will get the file path." Support varies per agent in ACP ([01-acp.md](01-acp.md)).

### Recommendation: viewer

```text
 settings-dark.png                    3 of 23              Compare  Comment  Copy  Save   ✕
 build-01 · turn 4 · 14:02

                              [ image, fitted ]

                                                                     − Fit 62% +  1:1
 [▫][▫][■][▫][▫] | [▫][▫][▫][▫] | …            2560 × 1600
```

- It fills the window below the title strip on `#0D0D0D`. The session list is hidden, so a 16:10 screenshot gets about 1150 x 720.
- Top bar 48, filmstrip 64 with tiles of 56 x 40. Lines in the strip separate turns.
- **It holds the whole session's images**, and opens at the one that you clicked. The usual question is "what did this look like before?", and the answer is often in another turn. T3 Code limits the set to one message or work group ([source][t3gallery]).
- **Fit** never enlarges. **1:1** shows one image pixel per screen pixel, which is the only honest way to judge a blurry edge.
- **Zoom and position stay when you move to an image of the same size.** Pressing Left and Right then works as a quick before/after check.
- Closing returns focus and scroll to the thumbnail.

| Input | Action |
|---|---|
| `Left`, `Right` | Previous, next. Always, even when zoomed |
| `0`, `1` | Fit, actual size |
| `+`, `-`, pinch, Cmd+scroll | Zoom at the pointer |
| Double-click | Switch fit and actual size at that point |
| Drag, two-finger scroll, `Shift+arrows` | Pan |
| `C` | Comment |
| `D` | Compare |
| `Cmd+C`, `Cmd+S` | Copy image, save |
| `Esc` | Leave the current mode, then close |

The overflow menu holds "Copy path on build-01", "Open on This Mac" and "Attach to message".

### Recommendation: before and after

- "Compare" chooses the other image: the marked pair, else the latest earlier image with the same name, else you pick in the filmstrip.
- Three modes: **Side by side**, **Slider**, **Difference**. Zoom and pan are tied.
- Start with Side by side for tall images and Slider for wide ones. The last choice is remembered.
- Labels sit on the images: "Before · turn 3" and "After · turn 5". Left is always older.
- Hold `Space` to see the other image in the same place.
- If sizes differ, align the top left and say "Sizes differ: 1440 × 900 and 1280 × 800". Difference is then off.

### Recommendation: commenting on a region

1. Press `C`. The cursor becomes a cross: "Drag over an area, or click a point".
2. The rest of the image dims to 60%. A 320-wide box opens beside the area, on the side with more room.
3. Enter saves the comment as pin 1. Add more, on this image or on others.
4. Comments collect in a 320 panel at the right. The button reads "Add 3 comments to message".
5. The composer shows one chip per image: "settings-dark.png · 2 comments". You write a message, or just send.

**What the agent receives:** the original image, a crop per region, the coordinates in image pixels, the image path and your words. In plain terms: "Comment 1 on settings-dark.png, area 820, 140, 310 × 48: The label is cut off." Painted marks hide the thing they point at and are hard to change later. **[Inference]** Coordinates and a crop also give a model two ways to find the spot. I have not tested this with any agent.

Leave out free drawing at first. A rectangle, a point and words cover interface feedback.

**After sending**, your message shows a crop of each region with its number, so it still makes sense later. When the agent replies with a new image, offer "Compare with the one you commented on".

### States to draw

One, two and seven thumbnails; before/after tile; loading and failed; viewer at fit; zoomed; comment being written with two pins; comments panel; three compare modes; sizes differ; composer with chips; sent message with crops.

---

## 4. Reading a long run

### What others do

- **T3 Code** folds a turn to "Worked for 21m", or "You stopped after 4m", and adds the time up across wake-ups ([source][t3feed]). Its Zen setting hides middle messages, but approvals, questions and errors stay ([docs][t3composer]). A side map jumps between turns ([source][t3map]). "Scroll to end" also names what waits there ([source][t3overlay]).
- **Claude desktop** has Normal, Thinking and Verbose, cycled with Ctrl+O. An older Summary mode was removed ([docs](https://code.claude.com/docs/en/desktop.md)).
- **Claude Code** in the terminal shows a one-line recap when you return after at least three minutes ([docs](https://code.claude.com/docs/en/interactive-mode.md)).
- **Conductor** folds neighbouring tool calls and thinking into one row (0.96.0) and removed its floating "Next unread" button (0.97.0) ([changelog](https://www.conductor.build/changelog/page/2)).
- **[Devin](https://mobbin.com/screens/8a2e6a33-0453-4091-8c92-3bf960adec85)** (seen) puts "Worked for 11s" after the answer with an indented step list, and shows a test video marked "8 passed".
- **[Linear](https://mobbin.com/screens/692145d1-6e38-4386-9a5a-e597c4c120b4)** (seen) uses the same "Worked for 13 seconds" line above the answer.

### Recommendation

**A finished turn has four parts, always in this order:**

1. Your message.
2. The fold line: "Worked for 21m · 64 steps · 8 images".
3. What stays out of the fold: answers you gave, denials, unsolved errors.
4. The agent's last message, then the result card (moment 6).

**Inside the fold, the agent's own short messages are the headings.** Under each sits one line of grouped work: "Read 14 files · Ran 6 commands · 1 failed". Two clicks reach any command. Do not pay a model to write summaries: the agent's messages exist already, and counts are exact.

**While running**, the same structure is open:

- Finished groups are one line each. Only the current step is open, with its last 4 lines of output.
- "Thinking" is one quiet line with a timer. Afterwards it reads "Thought for 40s". It opens only if the agent sent text.
- A **status line**, 28 high, sits below the transcript and does not scroll away: "Running `pnpm test` · 1m 12s", and at the right "step 3 of 5 · 21m". The plan step appears only if the agent sent a plan.
- If nothing has arrived for 3 minutes: "No output for 4m". Do not write "stuck", because a build can be quiet.

**Coming back**

- A line across the transcript: "New since 14:02". Below it, one line of facts: "While you were away: 41 steps, 6 files changed, 1 question answered on another device".
- Open the session at that line, not at the end. If nothing is new, restore the last position.
- The line stays until you leave the session, so that it does not vanish while you read.
- Follow new output only when you are at the bottom. Otherwise show a pill: "Latest · Tests failed".
- "Done" in the session list turns grey after you reach the end, not when you open the session.

**Jumping**

- A 12 px strip at the right edge of the chat holds a mark per message of yours, amber for decisions and red for unsolved errors. Hover shows the text.
- File names and "+142 −38" open the diff at that file. In the panel, "From this turn" limits the diff to the turn that you are reading.
- **Find** opens a bar at the top right: "2 of 14 · 9 in folded steps". Moving to a match opens its fold, and closes it again when you move on. Find covers messages, commands and output, and says if output was cut.

**Detail:** two levels only, Normal and Everything. This is per session and remembered.

### States to draw

Running with one open step, thinking, quiet for 4 minutes, finished and folded, fold open with headings, returned after 21 minutes, pill, find with a hidden match, strip with a preview.

---

## 5. Steering and interruptions

### What others do

| Product | Message sent during work |
|---|---|
| [Codex](https://learn.chatgpt.com/docs/prompting.md) | "Steer adds the message to the current run"; "Queue saves the message for the next run". A setting picks the default |
| T3 Code ([docs][t3composer]) | Same setting. Cmd+Enter does the opposite once. Per message: "Steer · waiting to be read" ([source][t3user]) |
| [Claude Code](https://code.claude.com/docs/en/interactive-mode.md) | Passed on when the running tool calls finish. Grey until the agent starts on it. Up takes it back |
| [Zed](https://zed.dev/docs/ai/agent-panel.md) | Queued. "Send Now" interrupts |
| Conductor | Redesigned its queue in [0.54](https://www.conductor.build/changelog/0.54.0-new-queue-diff-diffs), then removed it for steering in [0.86](https://www.conductor.build/changelog/0.86.0-share-your-loadouts) |

- **Rewind:** Claude Code offers conversation, code or both, and warns that files changed only by shell commands are not restored ([docs](https://code.claude.com/docs/en/checkpointing.md)). T3 Code offers "Revert and keep changes" and "Revert files too" ([docs][t3composer]).
- **Limits:** T3 Code offers "Resume at reset" and "Snooze until reset" ([source][t3limit]). Claude Code can work briefly past the limit to reach a stopping point, and shows the reset time ([docs](https://code.claude.com/docs/en/interactive-mode.md)).

### Recommendation

**Sending while the agent works**

The question in your head is "when will it read this?", so answer that.

| Key | Agent can take messages mid-turn | Agent cannot |
|---|---|---|
| `Enter` | "Reads this at the next step" | "Reads this when the turn ends" |
| `Cmd+Enter` | "Reads this when the turn ends" | "Stops now, then reads this" |

- The button label is "Send at next step", "Send after this turn" or "Stop and send". A setting can swap the two keys.
- **The table is not even, on purpose.** ACP v1 describes a new prompt only after a turn completes ([spec](https://agentclientprotocol.com/protocol/v1/prompt-turn)). Pretending that every agent can steer would be a lie. T3 Code also keeps capability flags per provider ([source][t3contract]).
- A waiting message is a 36-high row between the status line and the composer, with Edit, Remove and "Send now". Show two rows, then "+3 more". Drag to reorder.
- Once read, it moves into the transcript at the point where the agent read it.
- `Option+Up` in an empty composer edits the newest waiting message.

**Stop**

- The button replaces Send only when the composer is empty. With text, both show.
- It changes to "Stopping…" at once. After 5 seconds it offers "Force stop".
- The turn ends with "You stopped after 4m 10s · 3 files changed". Waiting messages pause: "Paused because you stopped · Send · Remove". They must not start work that you just stopped.
- Say if background commands continue: "Dev server still running · Stop".

**Edit, rerun and fork.** Hover on your message shows Copy, Edit and Fork.

- **Edit** puts the text back in the composer and dims everything after it. Sending asks once: "Keep the current files" (default) or "Restore files to 14:02 · 6 files". Below: "Commands that already ran are not undone."
- **Fork** opens a new session titled "Fork of …" and asks only for the folder: "New worktree" (default) or "Same folder".
- Hide either when the agent does not support it. ACP lists fork as unstable ([01-acp.md](01-acp.md)).

**Errors.** Put the error in the transcript at the point where it happened, with one action. No toasts.

| Situation | Text | Action |
|---|---|---|
| Provider busy | "Anthropic isn't responding. Trying again in 12s (2 of 5)" | Retry now |
| Retries used up | "The agent stopped because Anthropic didn't respond. Your files are unchanged since 14:31." | Continue |
| Agent crashed | "Claude Code on build-01 closed unexpectedly." | Restart and continue, View log |
| Signed out | "Codex on build-01 needs you to sign in." | Sign in (a "Your turn" card) |
| Context full | "The conversation was shortened to make room. Earlier messages are still here." | None |

**Usage limit.** A band above the composer, amber: "Claude limit reached. Resets at 15:45. Also stops 2 other sessions." Actions: "Continue at 15:45" and "Continue with another agent". After choosing the first: "Continues at 15:45 · Cancel". The session leaves "Needs you" while it waits. Because this can start work with nobody there, it is off until you choose it.

**Lost connection.** The transcript stays readable. States follow [04-remote-servers.md](04-remote-servers.md):

- Reconnecting: "Reconnecting to build-01. Showing messages up to 14:02. The agent may still be working." Timers stop, because the app does not know.
- Offline: "build-01 is offline. Last seen 6 min ago · Retry". The composer keeps your draft and Send is off.
- Back: "Loading 84 new events", then the "New since 14:02" line.
- Server restarted: "Interrupted when build-01 restarted at 03:12 · Resume". Never resume by itself.

### States to draw

Two waiting messages with different timing, editing one, stopping, stopped with paused messages, edit with the file choice, retrying, crashed, limit before and after choosing, reconnecting, offline, interrupted.

---

## 6. Finishing

### What others do

- **T3 Code** ends a turn with changed files and "Open diff" ([05-ui-references.md](05-ui-references.md)). **Settle** is separate from done: it can be undone, can happen after a merge, and never happens by itself while input is pending ([docs][t3sidebar]).
- **Claude desktop** shows the pull request with CI status, "Auto-fix" and "Merge when ready" ([docs](https://code.claude.com/docs/en/desktop.md)).
- **Codex** has a "Last turn" scope in review, plus stage and revert per file or hunk ([docs](https://learn.chatgpt.com/docs/code-review.md)).
- **Devin** can send screenshots and videos as proof of testing ([docs](https://docs.devin.ai/work-with-devin/devin-session-tools)).
- **Next prompts:** Claude Code and T3 Code put one suggestion in the empty composer, accepted with Tab. Both say that it uses your plan ([Claude](https://code.claude.com/docs/en/interactive-mode.md), [T3 docs][t3composer]).

### Recommendation

**The agent's last message says what it did in words. The result card below shows what the app can prove.**

```text
 6 files changed                                   +142 −38      [ Review ]
 Tests passed      pnpm test · 48 passed, 1 skipped · 14:31          Output
 Type check failed pnpm typecheck · 2 errors · 14:32                 Output
 No pull request                                                  Create PR
```

- Changes come from Git and not from the message. Opening the row lists up to 6 files, then "+4 more".
- Checks list only commands that the app saw run, with their exit code. If none ran: "No tests were run". If files changed after a check: "Tests passed, but 2 files changed since". That line catches a common false "done".
- A test count appears only if the output can be read reliably. Otherwise show "passed" and the command.
- One white button, by state: Review, then Create PR, then Merge. Hide rows that do not apply. A pure question and answer gets no card.
- Earlier result cards shrink to one line when a new turn ends.

**Create PR** opens in the right panel, not as a chat message: title, description, base branch, draft switch, and the exact steps "Commit 2 files, push orders-v2, open pull request". The agent can draft the text. After that the row reads "PR #214 · 5 of 7 checks done", then "2 checks failed · Ask the agent to fix". Failure keeps the text and shows Git's answer.

**Next step.** At most one, as grey text in the empty composer: "Fix the 2 type errors". Tab accepts it, typing removes it. Show it only when the agent supplies one, or when it follows from the card. Do not run an extra model by default.

**Done and settled**

- **Done** is the agent's state. **Settled** is your decision that you need nothing more.
- "Settle" sits in the header, `Cmd+Shift+S`. The row moves to a closed "Settled" group with an undo notice for 10 seconds.
- If the worktree has uncommitted work, ask: "Settle and keep the worktree" (default) or "Delete the worktree · 2 uncommitted files are lost".
- Settle by itself after a merge, if you turn that on. Never with a waiting request, a waiting message or a running command.
- Sending a message in a settled session brings it back.

### States to draw

All good, one failed check, no tests run, changed since the check, question with no changes, PR form, PR checks running and failed, suggestion, settle with uncommitted work, settled.

---

## Mockup screens, in order of priority

Use one story in all of them: project `acme-api`, "Move orders to a new table", Claude Code on `build-01`, while other sessions run on This Mac and `mac-mini`. The session list always shows the "Needs you" group.

| # | Screen | What must be visible | Key decision to judge |
|---|---|---|---|
| 1 | **A question** | Review closed. Question 2 of 3 with tabs, one Recommended badge, "Let the agent decide", composer as own answer. Insets: multi-select, review step, put away | Is the composer clear as the answer field? |
| 2 | **An approval** | Request 1 of 3 from child agent `test-writer` on `build-01`: a file edit with an 8-line diff. Full diff in the open panel. Insets: command, network, reconnecting | Are the machine and the full effect clear within 2 seconds? |
| 3 | **Coming back to a long run** | "New since 14:02", folded turn, answered questions outside the fold, six screenshots, status line, "Latest" pill, side strip | Can you catch up in one screen? |
| 4 | **Image viewer with a comment** | Dark screenshot at fit, two pins, one comment being written, comments panel, filmstrip by turn | Region comments sent as data, not paint |
| 5 | **Finished** | Last message, result card with one failed check, PR form in the panel, one grey suggestion | Proof beside the agent's claim |
| 6 | **Steering and interruptions** | Running turn, two waiting messages with different timing, "Send at next step". Insets: stopped, usage limit, reconnecting | Do the timing words replace "steer" and "queue"? |
| 7 | **Plan and "Your turn"** | Plan in the panel with two line comments and "Send 2 comments". Inset: phone sign-in with code and place | One slot for four kinds of request |
| 8 | **Before and after** | Slider at 1:1 with tied zoom, mode switch, turn labels. Inset: composer with comment chips | Compare across turns, not only in one message |

If only four are drawn, draw 1, 2, 3 and 4. They carry the least proven ideas.

## Not verified

- **No coding agent app was run.** Claude desktop, Codex, Conductor, Zed, Warp, Amp and OpenCode come from docs, changelogs or source. Most web pages were read through a summarising tool, so check exact wording before quoting. Mobbin screens were seen as small previews, in 7 searches.
- **Amp:** its public manual page did not cover these topics, so nothing here relies on it.
- **Cursor:** its agent docs now redirect to pages for "Grok Build" at docs.grok.com. Only the Cursor 2.4 changelog is used. Current Cursor behaviour for waiting messages is unknown.
- **T3 Code** was read at commit `6794921` and not run. Its viewer may gain features elsewhere in the code.
- **ACP agents:** I did not test which ones send form questions, plans or images, or which accept messages mid-turn. This decides how often the weaker variants appear.
- **Region comments:** whether agents act better on a crop with coordinates than on a painted image is untested.
- **Phone and browser steps:** how reliably the app can detect "done" is unknown.
- **Bug reports** are single reports from users. They show what can go wrong, not how often.
- **Numbers to tune by use:** 500 ms card guard, 3-minute quiet notice, 5-second force stop, thumbnail sizes, and the choice of keys. `Option+digit`, `Cmd+Shift+A` and `Cmd+.` were not checked against other shortcuts on this Mac.

[t3question]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/chat/ComposerPendingUserInputPanel.tsx
[t3keys]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/shared/src/keybindings.ts
[t3composer]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/composer.md
[t3perm]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/permission-modes.md
[t3sidebar]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/docs/user/thread-sidebar.md
[t3text]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/chat/ApprovalText.tsx
[t3child]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/chat/ChildThreadApprovals.tsx
[t3dialog]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/chat/ExpandedImageDialog.tsx
[t3zoom]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/chat/ZoomableImage.tsx
[t3annotate]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/chat/ImageAnnotationOverlay.tsx
[t3gallery]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/chat/markdownImageGallery.ts
[t3feed]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/client-runtime/src/work-log/threadFeed.ts
[t3map]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/chat/TimelineMinimap.tsx
[t3overlay]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/chat/TimelineOverlays.tsx
[t3user]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/chat/TimelineUserMessageRow.tsx
[t3limit]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/apps/web/src/components/chat/UsageLimitRecoveryBanner.tsx
[t3contract]: https://github.com/pingdotgg/t3code/blob/67949218eaacc114109c912010a1f775cc15f9b1/packages/contracts/src/orchestrationV2.ts
