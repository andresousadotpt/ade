# Pages in the chat: contract

An agent can show a page in the chat: a chart, a diagram, a sketch of a screen. From the mockup [47](design/mockups/ade-47-pages.png).

## What the user sees

The page is in the chat, in a box with its title and **Open larger**. The box has the height that the agent asked for, and never changes it, so nothing below it moves. When the page is higher, you scroll inside it. **Open larger** shows the same page in nearly the whole window. Esc closes it, and so does opening another session.

- It is stored with the chat, and it is there after a restart and on the phone. When a turn folds, the page stays, as images do.
- It has the colours and the font that the app has at that moment. The app is dark only, so far.
- You can read it, select and copy its text, open parts that fold, and see what comes up under the pointer. It can't do anything else.
- A page with more than 1,500 parts waits for a click, because it can take long to draw.
- The search finds its title and not what is in it.

## The tool

`show_page`, one more tool of ADE for every agent. See [variables.md](variables.md) for how agents reach those.

| Argument | |
| --- | --- |
| `title` | 1 to 100 characters, on one line |
| `html` | What is in the page, at most 256 KB. HTML with CSS and SVG, in itself |
| `height?` | In pixels, from 80 to 800. 360 when it is missing |

The agent hears that the page is in the chat, or what is wrong with it. It needs no approval, because a page can't do anything. At most 60 in an hour for each session, also after a restart.

**No scripts.** A page with one of these is refused, and the agent hears which one it is: `script`, `link`, `meta`, `base`, `iframe`, `frame`, `frameset`, `object`, `embed`, `portal`, `fencedframe`, `form`, `a`, `area`, `audio`, `video`, `template`, `math`, and the parts of SVG that move by themselves. So no library for charts works. The agent writes the chart as SVG. At most 5,000 elements.

**What the app leaves out**, without a word to the agent, apart from the description of the tool: animations and transitions, filters, blend modes, masks, 3D, `position: fixed` and `sticky`, fonts and pictures in CSS, and everything that it doesn't know. Of pictures, it shows PNG, JPEG and WebP that stand still, as a `data:` address in an `img`.

These colours are there: `--background`, `--surface`, `--border`, `--text`, `--dim`, `--ok`, `--warning`, `--error`, `--info`, and `--series-1` to `--series-6` for what stands side by side in a chart.

## What a page can't do

The page is from the agent, and an agent can have read something bad. So nothing in it is trusted.

- It is in a frame with an empty `sandbox`: no scripts, no forms, no windows, no storage, no way to ADE or to another page.
- **No network.** A policy stands in the page before anything of the agent, and allows only styles and pictures that are in the page itself (`data:`). The policy of the app holds as well, but is not enough alone: it has to let the app reach `127.0.0.1`. The main process refuses every navigation.
- On the desktop, the frame runs in another process than ADE, as the test checks. All pages share that one. On a phone, its browser decides that.
- The server refuses the elements above, and the app looks a second time. This is for what a browser may do before it asks the policy, such as looking up a name.
- **The app builds the page again**, from a list of elements, attributes and styles that it knows (`page-clean.ts`). What is not in the list isn't there. The browser reads the page and its styles for this, in a document that runs and loads nothing, so there is no second opinion about what the text means.
- Nothing in it moves by itself.
- Fields are there for sketches, and turned off. Only radio buttons and check boxes work, so that a page can have tabs. So nothing takes text, and nothing opens a dialog or a list of the system.
- It can't keep the scrolling of the chat, and it can't get layers of its own on the graphics card. On the desktop, a page that is hard to draw doesn't slow ADE down. One copy of a part (`use`) can't make more copies.
- A click into a page gives it the keys, so that you can copy its text. They come back when the pointer leaves it, and with Esc.
- Hidden characters in its text are made visible.

What is left: a page can look like a part of ADE, or say something wrong. That is why it is always in a box that says it is from the agent, whatever its title is, and why nothing in it can be sent. A page can also be so hard to draw that other pages wait for it, or, on a phone whose browser draws pages and the app together, the app itself. That is why large ones wait for a click.

## The protocol

- Event `{kind: "page"; rowId; title; height}`, and a row `{type: "page"; title; height}`. An app from before doesn't know it and shows such a chat wrong, so update the app before the servers.
- The HTML is at `GET /sessions/:id/rows/:rowId/output`, as it is for the output of a tool. It is plain text there, and never a page that a browser opens.
- The phone door has `style-src 'self' 'unsafe-inline'` now, because the policy of the app holds inside the frame as well. The desktop had that already.

## Test ids

`agent-page` with the title in `data-value`, `agent-page-frame`, `agent-page-larger`, `agent-page-viewer`, `agent-page-close`, `agent-page-again`, `agent-page-want`.
