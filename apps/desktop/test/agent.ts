// Runs the built app against the real server with a pretend agent. No real agent is started.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/agent.ts [--target <cargo target folder>] [--shots <folder>]
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { mkdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import type { ElectronApplication, Locator, Page } from "playwright-core";
import { askHeight } from "../../../packages/ui/src/approval.ts";
import { setMetrics } from "../../../packages/ui/src/metrics.ts";
import { built, check, chosenAgent, finish, folder, launch, proxy, shot, shots, sleep, typeFolder, until } from "./harness.ts";

const daemon = built("ade-daemon");
const pretend = built("examples/fake_agent");
const work = join(folder, "demo-project");
mkdirSync(work);
writeFileSync(join(work, "my notes.md"), "Notes\n");
const icon = join(folder, "icon.svg");
writeFileSync(icon, `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" onload="top.seen='icon'"><script>top.seen = "icon"</script><circle cx="8" cy="8" r="7" fill="#d97757"/></svg>`);
const agents = join(folder, "agents.json");
writeFileSync(agents, JSON.stringify({ pretend: { name: "Pretend agent", command: pretend, args: [], askMode: "ask", icon } }));
/** A project with Git, and a change that is not committed. */
const shop = join(folder, "shop");
mkdirSync(shop);
const git = (...args: string[]) => execFileSync("git", ["-C", shop, "-c", "user.name=Example", "-c", "user.email=person@example.com", "-c", "commit.gpgsign=false", ...args], { stdio: "pipe" });
git("init", "--initial-branch", "main");
writeFileSync(join(shop, "readme.txt"), "A shop\n");
git("add", ".");
git("commit", "--message", "Start");
writeFileSync(join(shop, "draft.txt"), "not committed\n");

const composer = '[data-testid="composer"]';
const card = (page: Page, state = "open") => page.locator(`.card[data-state="${state}"]`);
const option = (page: Page, id: string) => card(page).locator(`[data-option-id="${id}"]`);
/**
 * Clicks an answer once clicks count. Playwright's own waiting scrolls the page between its attempts, and
 * the app rightly ignores a click that follows a move.
 */
async function pick(button: Locator): Promise<void> {
  await until("the approval stands still", async () => (await button.getAttribute("aria-disabled")) === null && (await button.isEnabled()));
  await button.click();
}
const status = (page: Page) => page.locator(".session[aria-current] .status").textContent();
/** Without the card with the result of the turn. */
const lastText = (page: Page) => page.locator(".row.text").last().evaluate((row) => {
  const copy = row.cloneNode(true) as Element;
  copy.querySelector(".result")?.remove();
  return copy.textContent ?? "";
});
/** The list can say Done a moment before the chat shows the last rows, so this waits for both. */
async function idle(page: Page): Promise<void> {
  await until("the turn ends", async () => {
    if ((await status(page)) !== "Done") return false;
    const { sessions, open } = await serverRows(page);
    return (await page.evaluate((id) => window.__adeBench!.stats().lastSeq[id], open)) === sessions.find((s) => s.id === open).lastSeq;
  });
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
}
async function say(page: Page, text: string): Promise<void> {
  await page.fill(composer, text);
  await page.press(composer, "Enter");
  await until(`"${text}" is sent`, async () => (await page.inputValue(composer)) === "");
}
/** The rows of the open session, straight from the server. */
const serverRows = (page: Page) => page.evaluate(async () => {
  const { url, token } = await window.ade.connection();
  const headers = { Authorization: `Bearer ${token}` };
  const { sessions } = await (await fetch(`${url}/sessions`, { headers })).json();
  const id = localStorage.getItem("ade:last-session");
  const { rows } = await (await fetch(`${url}/sessions/${id}/rows?limit=200`, { headers })).json();
  return { sessions, rows, open: id } as { sessions: any[]; rows: any[]; open: string };
});

/** Compares the drawn approvals with the heights that the list guesses. A wrong guess makes the chat jump. */
async function heights(page: Page): Promise<void> {
  const { rows } = await serverRows(page);
  // The app guesses with the fonts of its page, and this runs outside of it.
  const widths = new Map(await page.evaluate((texts) => {
    const pen = document.createElement("canvas").getContext("2d")!;
    return texts.flatMap((text) => [14, 12].map((size): [string, number] => { pen.font = `${size}px system-ui, sans-serif`; return [`${size} ${text}`, pen.measureText(text).width]; }));
  }, [...rows.flatMap((row) => (row.options ?? []).map((option: { name: string }) => option.name)), "Allows once", "Allows from now on", "Refuses", "Refuses from now on"] as string[]));
  setMetrics({ textWidth: (text, size) => widths.get(`${size} ${text}`)! });
  const drawn = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>(".row.ask")].map((e) => ({ index: Number(e.dataset.index), height: e.offsetHeight, width: e.clientWidth - Number.parseFloat(getComputedStyle(e).paddingLeft) - Number.parseFloat(getComputedStyle(e).paddingRight) })));
  const wrong = drawn.map((d) => ({ ...d, guess: askHeight(rows.find((r) => r.index === d.index), d.width) })).filter((d) => Math.abs(d.guess - d.height) > 30);
  check(`the guessed heights of ${drawn.length} approvals are close`, drawn.length > 0 && wrong.length === 0, wrong);
}

let app: ElectronApplication | undefined;
let server: ChildProcess | undefined;
let network: Awaited<ReturnType<typeof proxy>> | undefined;
try {
  // The shell starts the server, and gives it the file with agents
  const own = { ADE_DAEMON: daemon, ADE_DATA: join(folder, "data"), ADE_AGENTS: agents, ADE_TOKEN: "from-the-environment" };
  let page: Page;
  ({ app, page } = await launch(own));

  // The form
  await page.waitForSelector('[data-testid="new-session-start"]');
  check("without sessions, the form is open", true);
  await until("the only agent is chosen, and has its name", async () => (await chosenAgent(page)) === "Pretend agent");
  await page.click('[data-testid="new-session-agent"]');
  await page.keyboard.press("Escape");
  check("Escape closes a menu, and the focus goes back", (await page.locator(".popover").count()) === 0 && (await page.evaluate(() => document.activeElement?.matches('[data-testid="new-session-agent"]'))) === true);
  check("an empty form can't start", await page.locator('[data-testid="new-session-start"]').isDisabled());
  await page.fill('[data-testid="new-session-text"]', "hello there");
  await typeFolder(page, join(folder, "missing"));
  await page.click('[data-testid="new-session-start"]');
  await until("a wrong folder is explained", async () => ((await page.locator('[data-testid="new-session-error"]').textContent()) ?? "") !== "");
  check("the form keeps the task after an error", (await page.inputValue('[data-testid="new-session-text"]')) === "hello there");
  // A stand-in for the system's dialog, which a test can't click.
  await app.evaluate(({ dialog }, path) => { dialog.showOpenDialog = (async () => ({ canceled: false, filePaths: [path] })) as any; }, work);
  await page.click('[data-testid="folder"]');
  await page.click('[data-testid="new-session-choose"]');
  await until("the folder dialog fills in the folder", async () => (await page.locator('[data-testid="folder"]').textContent()) === "demo-project");
  // The picture must not show a real folder of this computer.
  if (shots) {
    await typeFolder(page, "/work/demo-project");
    await page.fill('[data-testid="new-session-text"]', "Run the tests, and fix what fails.");
    await page.locator('[data-testid="new-session-error"]').evaluate((e) => (e.textContent = ""));
    await shot(page, "new-session");
    await typeFolder(page, work);
    await page.fill('[data-testid="new-session-text"]', "hello there");
  }
  await page.click('[data-testid="new-session-start"]');
  await page.waitForSelector(composer);
  await until("text arrives", async () => (await lastText(page)).includes("Olá, 日本 👋"));
  await idle(page);
  const made = (await serverRows(page)).sessions[0];
  check("the session has the right title, project and agent", made.title === "hello there" && made.project === "demo-project" && made.agent === "pretend" && made.live === true, made);
  const picture = page.locator(".session .agent").first();
  check("the list shows the agent's icon, which runs nothing", (await picture.evaluate((e) => e.tagName === "IMG" && (e as HTMLImageElement).naturalWidth > 0)) && (await picture.getAttribute("alt")) === "Pretend agent" && (await page.evaluate(() => window.seen)) === undefined);
  await page.click('[data-testid="open-diff"]');
  await until("a folder without Git says so", async () => ((await page.locator('[data-testid="diff"]').textContent()) ?? "").includes("doesn't use Git"));
  await page.click('[data-testid="open-diff"]');
  check("no Stop button when nothing runs", (await page.locator('[data-testid="stop"]').count()) === 0);

  // A command and a file from their lists
  const list = page.locator('[data-testid="suggestion"]');
  await page.click(composer);
  await page.keyboard.type("/");
  await until("the commands of the agent are listed", async () => (await list.locator("span").allTextContents()).join() === "/review,/blocks,/long:name");
  await page.keyboard.type("bl");
  await page.keyboard.press("Enter");
  await page.keyboard.type("@not");
  await until("the file is listed", async () => (await list.locator("span").allTextContents()).join() === "my notes.md");
  await page.keyboard.press("Tab");
  check("both are in the text", (await page.inputValue(composer)) === "/blocks @\u00a0my notes.md ", await page.inputValue(composer));
  await page.keyboard.press("Enter");
  await until("the agent gets the command and a link to the file", async () => (await serverRows(page)).rows.at(-1)?.text === `/blocks  [my notes.md](file://${realpathSync(work)}/my%20notes.md)`);
  await idle(page);

  // Allowing, and everything that must not count as an answer
  await page.evaluate(() => {
    // Clicks where an allow button is, as soon as it exists.
    const observer = new MutationObserver(() => {
      const button = document.querySelector<HTMLElement>('[data-option-kind="allow_once"]');
      if (!button) return;
      observer.disconnect();
      requestAnimationFrame(() => button.click());
    });
    observer.observe(document.body, { subtree: true, childList: true });
  });
  await say(page, "ask");
  await card(page).waitFor();
  check("the full command is shown", (await card(page).locator('[data-testid="ask-detail"]').textContent()) === "cargo test --workspace");
  check("the session needs you", (await status(page)) === "Approve" && (await page.locator('[data-testid="needs-you"]').textContent()) === "1 needs you");
  check("no approval button has the focus", !(await page.evaluate(() => document.activeElement?.matches('[data-testid="ask-option"]'))));
  await sleep(300);
  check("a click right after it appears does not answer", (await card(page).count()) === 1);
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  for (const key of ["Enter", "1", "y", "Meta+Enter", "Escape", "Space"]) await page.keyboard.press(key);
  await sleep(300);
  check("no key answers", (await card(page).count()) === 1);
  await shot(page, "approval");
  await pick(option(page, "allow-once"));
  await idle(page);
  check("allowing reaches the agent", (await lastText(page)) === "Answer: allow-once", await lastText(page));
  check("an answered approval shows the outcome and no buttons",
    (await card(page, "answered").last().locator(".status").textContent()) === "Allowed once" && (await page.locator('[data-testid="ask-option"]').count()) === 0);

  // Refusing a change
  await say(page, "ask-edit");
  await card(page).waitFor();
  const change = await card(page).locator('[data-testid="ask-detail"]').textContent();
  check("the change is shown in full", /-\s*println!\("old"\);/.test(change!) && /\+\s*println!\("more"\);/.test(change!), change);
  check("added and removed lines have a colour", (await card(page).locator(".add").count()) > 0 && (await card(page).locator(".del").count()) > 0);
  await shot(page, "approval-change");
  await heights(page);
  await pick(option(page, "reject"));
  await idle(page);
  check("refusing reaches the agent", (await lastText(page)) === "Answer: reject", await lastText(page));
  check("the row says that it was refused", (await card(page, "answered").last().locator(".status").textContent()) === "Refused");

  // Two at once
  await say(page, "ask-two");
  await until("two approvals are open", async () => (await card(page).count()) === 2);
  await pick(card(page).nth(1).locator('[data-option-id="reject"]'));
  await until("one approval is left", async () => (await card(page).count()) === 1);
  check("the other approval is untouched", (await card(page).locator('[data-testid="ask-detail"]').textContent()) === "git status" && (await status(page)) === "Approve");
  await pick(option(page, "allow-always"));
  await idle(page);
  check("each answer goes to its own question", (await lastText(page)) === "Answer: allow-always reject", await lastText(page));

  // A long one, with a slow and then a broken download of the rest
  let release = () => {};
  const held = new Promise<void>((done) => (release = done));
  let fail = true;
  await page.route("**/output", async (route) => {
    await held;
    if (fail) { fail = false; await route.abort(); } else await route.continue();
  });
  await say(page, "long");
  await card(page).waitFor();
  await sleep(700);
  const allow = option(page, "allow-once");
  const note = card(page).locator('[data-testid="ask-size"]');
  check("a cut command can't be allowed", (await allow.isDisabled()) && (await option(page, "allow-always").isDisabled()) && (await option(page, "reject").isEnabled()), await note.textContent());
  release();
  await until("a failed download is explained", async () => ((await note.textContent()) ?? "").includes("could not be loaded"));
  check("it still can't be allowed", await allow.isDisabled());
  await note.locator("button").click();
  await until("the rest arrives", async () => (await note.getAttribute("data-complete")) !== null);
  const detail = (await card(page).locator('[data-testid="ask-detail"]').textContent())!;
  const long = (await serverRows(page)).rows.at(-1);
  check("the whole command is shown", detail.endsWith("echo the-end") && detail.split("\n").length === 2_001 && Buffer.byteLength(detail) === long.detailBytes, { bytes: Buffer.byteLength(detail), want: long.detailBytes });
  await shot(page, "approval-long");
  await heights(page);
  await pick(allow);
  await idle(page);
  check("a complete command can be allowed", (await lastText(page)) === "Answer: allow-once");
  await page.unroute("**/output");

  // Hidden characters
  await say(page, "hidden");
  await card(page).waitFor();
  check("hidden characters are visible", (await card(page).locator('[data-testid="ask-detail"]').textContent()) === "rm <U+202E>txt.exe<U+202C> <U+001B>[8m# x", await card(page).locator('[data-testid="ask-detail"]').textContent());
  await shot(page, "approval-hidden");

  // The row moves when the composer grows. A click in the same moment was meant for the old place.
  await sleep(700);
  const moved = await page.evaluate(() => new Promise<number>((done) => {
    const button = document.querySelector<HTMLElement>('[data-option-kind="allow_once"]')!;
    const before = button.getBoundingClientRect().top;
    document.querySelector<HTMLTextAreaElement>('[data-testid="composer"]')!.value = "one\ntwo\nthree\nfour\nfive";
    requestAnimationFrame(() => requestAnimationFrame(() => {
      button.click();
      done(before - button.getBoundingClientRect().top);
    }));
  }));
  await sleep(300);
  check("a click right after it moves does not answer", moved > 10 && (await card(page).count()) === 1, { moved });
  await page.fill(composer, "");

  // Stop during an approval
  await page.click('[data-testid="stop"]');
  await idle(page);
  check("stopping cancels the approval", (await card(page, "cancelled").count()) === 1 && (await page.locator('[data-testid="ask-option"]').count()) === 0);
  check("a notice says that it stopped", ((await page.locator(".row.notice").last().textContent()) ?? "") === "Stopped");

  // A message while the agent works, and stop during text
  await say(page, "slow");
  await until("slow text arrives", async () => (await lastText(page)).includes("piece 3"));
  await say(page, "note this");
  await until("the agent reads a message at its next step", async () => (await page.locator(".row.text", { hasText: "Read: note this" }).count()) === 1);
  await page.fill(composer, "do this next");
  await page.press(composer, "ControlOrMeta+Enter");
  const waiting = page.locator('[data-testid="waiting"]');
  await until("a message waits for the end of the turn", async () => (await waiting.count()) === 1 && (await page.inputValue(composer)) === "");
  await page.evaluate(() => window.__adeBench.resetStats());
  await sleep(700);
  const live = await page.evaluate(() => window.__adeBench.stats());
  check("text redraws only its own row, once per frame", live.maxCommitsPerFrame === 1 && live.otherRowRenders === 0, live);
  await page.click('[data-testid="stop"]');
  await idle(page);
  await until("after Stop it stays, and says why", async () => ((await waiting.textContent()) ?? "").includes("Paused because you stopped"));
  await page.click('[data-testid="waiting-now"]');
  await until("the agent answers it", async () => (await lastText(page)) === "You said: do this next");
  await idle(page);
  check("nothing waits any more", (await waiting.count()) === 0);

  // Images and folding, with the real server
  await say(page, "image 2");
  await until("the images of the agent are shown", async () => (await page.locator('[data-testid="image"] img[src^="blob:"]').count()) === 2);
  await idle(page);
  await say(page, "work 12");
  await until("the work is done", async () => (await status(page)) === "Done" && (await page.locator('[data-testid="small-steps"]').last().textContent().catch(() => ""))?.startsWith("12 tool calls") === true);
  await say(page, "hello again");
  await until("the turn before folds", async () => (await page.locator('[data-testid="fold"]').count()) > 0);
  await idle(page);
  await page.locator('[data-testid="fold"]').last().click();
  await until("a click opens it", async () => (await page.locator(".row.tool").count()) > 5);
  await page.locator('[data-testid="fold"]').last().click();

  // A question
  await say(page, "question");
  const question = page.locator('[data-testid="question"]');
  await question.waitFor();
  check("the session waits for an answer", (await status(page)) === "Answer" && (await page.evaluate(() => document.activeElement?.matches('[data-testid="composer"]'))) === true);
  const next = async () => {
    await until("the question stands still", async () => (await question.locator('[data-testid="question-submit"]').getAttribute("aria-disabled")) === null);
    await sleep(550);
    await question.locator('[data-testid="question-submit"]').click();
  };
  await question.locator("textarea").fill("Front door");
  await page.keyboard.press("Enter");
  await next();
  check("a required field can't be left out", (await question.locator('[data-testid="question-problem"]').textContent()) === "Choose one");
  await question.locator('[data-testid="question-own"]').fill("A letter");
  check("typing picks the own answer", await question.locator(".own input").isChecked());
  await shot(page, "question");
  await page.click('[data-testid="open-diff"]');
  await page.click('[data-testid="new-session"]');
  await page.click('[data-testid="new-session-cancel"]');
  await page.click('[data-testid="open-diff"]');
  check("the answers stay while the user looks elsewhere", (await question.locator('[data-testid="question-own"]').inputValue()) === "A letter");
  await next();
  await question.locator('[data-value="phone"]').click();
  await next();
  await next();
  await question.locator('[data-value="false"]').click();
  await next();
  await idle(page);
  const reply = JSON.parse((await lastText(page)).replace("Reply: ", ""));
  check("every answer reaches the agent", reply.content.a_name === "Front door" && reply.content.b_method_custom === "A letter" && reply.content.c_places.join() === "web,phone" && reply.content.d_tries === 3 && reply.content.e_remember === false, reply);
  check("the chat shows the answers", ((await page.locator(".asked").last().textContent()) ?? "").includes("Web, Phone"));
  await say(page, "question-one");
  await question.waitFor();
  await sleep(700);
  await page.click('[data-testid="question-decline"]');
  await idle(page);
  check("the agent can decide", (await lastText(page)).includes("decline") && (await question.count()) === 0);

  // The model
  const choices = () => page.locator('.picker-list [data-testid="model-choice"]');
  const large = page.locator('.picker-row', { has: page.locator('[data-value="large"]') });
  await page.click('[data-testid="model"]');
  check("the picker shows the models, and the efforts beside them", (await choices().count()) === 4 && (await page.locator('.picker-options [data-testid="model-choice"]').allTextContents()).join() === "Low,Medium", await page.locator(".picker").textContent());
  await shot(page, "model-picker");
  await large.hover();
  await large.locator('[data-testid="model-star"]').click();
  await page.click('[data-testid="favourites-tab"]');
  check("a star puts a model into the favourites", (await choices().count()) === 1 && (await choices().getAttribute("data-value")) === "large");
  await page.click('[data-testid="agent-choice"]');
  await page.fill('[data-testid="model-search"]', "larg");
  check("the search finds a model", (await choices().count()) === 1);
  await page.fill('[data-testid="model-search"]', "nothing like it");
  check("and says when there is none", ((await page.locator(".picker-empty").textContent()) ?? "") === "Nothing found");
  await page.fill('[data-testid="model-search"]', "larg");
  await page.keyboard.press("ControlOrMeta+Digit1");
  await until("the model is chosen", async () => ((await page.locator('[data-testid="model"]').textContent()) ?? "").startsWith("Large"));
  await say(page, "model");
  // Not "Done": that can still be the state of the turn before.
  await until("the agent works with it", async () => (await lastText(page)).startsWith("large "));
  await idle(page);

  // Settling
  await page.click('[data-testid="more"]');
  await page.click('[data-testid="settle"]');
  await page.locator('[data-testid="group-settled"]').waitFor();
  check("a settled session is folded away", (await page.locator(".session").count()) === 0);
  await page.fill('[data-testid="search-sessions"]', "HELLO");
  check("the search finds it", (await page.locator(".session").count()) === 1);
  await page.fill('[data-testid="search-sessions"]', "nothing like it");
  check("and nothing else", (await page.locator(".session").count()) === 0);
  await page.fill('[data-testid="search-sessions"]', "");
  await say(page, "hello");
  await until("a new message brings it back", async () => (await page.locator(".session").count()) === 1);
  await idle(page);

  // A separate copy
  await page.keyboard.press("ControlOrMeta+KeyN");
  await typeFolder(page, shop);
  await until("a copy is the default with Git", async () => ((await page.locator('[data-testid="worktree"]').textContent().catch(() => "")) ?? "") === "New worktree from main");
  check("the form says what stays behind", await page.locator('[data-testid="left-behind"]').isVisible());
  await page.click('[data-testid="new-session-agent"]');
  await page.click('[data-testid="model-choice"][data-value="large"]');
  await page.fill('[data-testid="new-session-text"]', "write notes.txt first");
  await page.click('[data-testid="new-session-start"]');
  await until("the copy is made", async () => (await lastText(page).catch(() => "")) === "The file is written.");
  await idle(page);
  const copy = (await serverRows(page)).sessions.find((s) => s.title.startsWith("write"));
  check("the agent works in the copy", copy.worktree === true && copy.branch.startsWith("ade/") && copy.folder.includes("worktrees") && readFileSync(join(copy.folder, "notes.txt"), "utf8") === "first\n", copy);
  check("the header shows its branch", ((await page.locator(".chat .panel-header p").textContent()) ?? "").endsWith(`, ${copy.branch}`));

  await until("the model from the form is used", async () => ((await page.locator('[data-testid="model"]').textContent()) ?? "").startsWith("Large"));

  // Its changes
  await page.keyboard.press("Escape");
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  await page.keyboard.press("Alt+KeyD");
  const diff = page.locator('[data-testid="diff"]');
  await until("the changes are there", async () => ((await diff.textContent()) ?? "").includes("notes.txt") && ((await diff.locator(".line.add").first().textContent()) ?? "").endsWith("first"));
  await until("the list counts them", async () => (await page.locator(".session[aria-current] .counts").textContent()) === "+1");
  await say(page, "write notes.txt second");
  check("line numbers are plain", (await diff.locator(".line.add .number").first().evaluate((e) => getComputedStyle(e).backgroundColor)) === "rgba(0, 0, 0, 0)");
  await until("they change with the folder", async () => ((await diff.locator(".line.add").first().textContent()) ?? "").endsWith("second"));
  await idle(page);
  await shot(page, "changes");

  // Its terminal
  await page.click('[data-testid="open-terminal"]');
  // Without a graphics card there is no canvas, and the terminal is made of page elements.
  await page.locator(".pty-screen :is(canvas, .xterm-rows)").first().waitFor();
  await sleep(700);
  await page.keyboard.type("pwd -P > where.txt\n");
  await until("a terminal opens in the folder of its session", async () => {
    try { return readFileSync(join(copy.folder, "where.txt"), "utf8").trim() === realpathSync(copy.folder); } catch { return false; }
  });
  await page.click('[data-testid="close-terminal"]');
  await until("closing the last terminal closes the tool", async () => (await page.locator(".side").count()) === 0);
  await page.locator(".session", { hasText: "hello there" }).click();
  await until("the first session opens", async () => (await page.locator(".chat h1").textContent()) === "hello there");

  // Crash and continue
  await say(page, "crash");
  await page.locator(".row.notice .error").waitFor();
  await idle(page);
  check("a crash is explained", ((await page.locator(".row.notice").last().textContent()) ?? "").includes("stopped unexpectedly"), await page.locator(".row.notice").last().textContent());
  await shot(page, "crash");
  await say(page, "session");
  await until("the next message continues the session", async () => (await lastText(page)) === "resume");
  await idle(page);

  // The server ends by itself. The shell starts a new one, with another port and token.
  const connection = () => page.evaluate(() => window.ade.connection());
  const old = await connection();
  check("ADE_TOKEN is ignored, and the server makes its own token", old.token !== "from-the-environment");
  execFileSync("pkill", ["-KILL", "-f", `ade-daemon.*${join(folder, "data")}`]);
  await until("the app finds the new server", () => page.evaluate(() => window.__adeBench.stats()).then((s) => s.connected && s.reconnects > 0));
  const fresh = await connection();
  check("a new server has a new address and token", fresh.url !== old.url && fresh.token !== old.token && fresh.token.length > 20);
  await say(page, "hello");
  await until("the new server's agent answers", async () => (await lastText(page)).includes("Olá, 日本 👋"));
  await idle(page);

  // The app and its server end during an approval
  await say(page, "ask");
  await card(page).waitFor();
  await sleep(2_300);
  await app.close();
  ({ app, page } = await launch({ ...own, ADE_ASK_TO_QUIT: "1" }));
  const told = () => page.locator('[data-testid="from-ade"]');
  const goesOn = async () => {
    await told().last().waitFor();
    await until("the agent goes on", async () => (await lastText(page)).startsWith("You said: Go on where you stopped."));
    await idle(page);
  };
  await goesOn();
  check("after a restart, the approval is cancelled", (await card(page).count()) === 0 && (await card(page, "cancelled").count()) > 0 && (await page.locator('[data-testid="ask-option"]').count()) === 0);
  const words = "ADE told Pretend agent: Go on where you stopped. ADE was closed";
  const line = (await told().textContent()) ?? "";
  check("one line says what the agent got", (await told().count()) === 1 && line.startsWith(words) && (await told().boundingBox())!.height < 30, line);
  await shot(page, "restart");
  await told().click();
  check("a click shows all of it", (await told().boundingBox())!.height > 40);
  await shot(page, "restart-open");

  // Before the app closes
  const answer = (response: number) => app!.evaluate(({ dialog }, response) => {
    dialog.showMessageBox = (async (options: object) => {
      (globalThis as { asked?: object }).asked = options;
      return { response, checkboxChecked: false };
    }) as typeof dialog.showMessageBox;
  }, response);
  const asked = () => app!.evaluate(() => (globalThis as { asked?: { message: string; detail: string } }).asked);
  await say(page, "slow");
  await page.locator(".row.text").last().waitFor();
  await until("the agent works", async () => (await lastText(page)).startsWith("piece"));
  await answer(1);
  await app.evaluate(({ app }) => app.quit());
  await until("the app asks before it closes", async () => (await asked()) !== undefined);
  const quit = await asked();
  check("it says that the agent goes on", quit?.message === "An agent is still working" && quit.detail === "It stops when you quit ADE, and goes on when you open it again.", quit);
  check("after Cancel, all is as before", /piece/.test(await lastText(page)));
  await answer(0);
  const closed = app.waitForEvent("close");
  await app.evaluate(({ app }) => app.quit()).catch(() => {});
  await closed;
  ({ app, page } = await launch({ ...own, ADE_ASK_TO_QUIT: "1" }));
  await until("the next start goes on, too", async () => (await told().count()) === 2);
  await goesOn();
  // The end of the user's desktop waits for nobody.
  await say(page, "slow");
  await until("the agent works again", async () => (await lastText(page)).startsWith("piece"));
  await answer(1);
  const ended = app.waitForEvent("close", { timeout: 10_000 }).then(() => true, () => false);
  app.process().kill("SIGTERM");
  check("a signal ends the app without a question", await ended);

  // Bad network. This server is started here, so that a proxy can stand between it and the app.
  const { ADE_TOKEN: _, ...env } = process.env;
  server = spawn(daemon, ["--port", "0", "--data", join(folder, "data-2"), "--agents", agents], { env, stdio: ["ignore", "pipe", "inherit"] });
  const { port, token } = await new Promise<{ port: number; token: string }>((done, failed) => {
    createInterface({ input: server!.stdout! }).once("line", (line) => done(JSON.parse(line)));
    server!.once("exit", () => failed(new Error("the server stopped")));
  });
  network = await proxy(port);
  ({ app, page } = await launch({ ADE_URL: network.url, ADE_TOKEN: token, ADE_USER_DATA: join(folder, "user-2") }));
  await typeFolder(page, work);
  await page.fill('[data-testid="new-session-text"]', "burst");
  await until("the form is ready", () => page.locator('[data-testid="new-session-start"]').isEnabled());
  await page.click('[data-testid="new-session-start"]');
  await page.waitForSelector(composer);
  let drops = 0;
  while ((await status(page)) !== "Done" && drops < 60) {
    await sleep(60 + (drops * 37) % 200);
    const before = await page.evaluate(() => window.__adeBench.stats().reconnects);
    network.cut();
    drops++;
    // Right after the cut, the page still says that it is connected.
    await page.waitForFunction((before) => {
      const now = window.__adeBench.stats();
      return now.connected && now.reconnects > before;
    }, before, { timeout: 10_000 });
  }
  const numbers = Array.from({ length: 3_000 }, (_, i) => i + 1).join(" ");
  await until("all the text arrives", async () => (await page.locator(".row.text").allTextContents()).join("").trim() === numbers);
  const after = await page.evaluate(() => window.__adeBench.stats());
  const session = (await serverRows(page)).sessions[0];
  check(`${drops} drops during a turn lose and repeat nothing`, drops > 3 && after.reconnects >= drops && after.gaps === 0 && after.duplicates === 0 && after.lastSeq[session.id] === session.lastSeq, { drops, after, session });

  // An approval outlives a drop
  await say(page, "ask");
  await card(page).waitFor();
  network.cut();
  await until("the buttons are off without a connection, or it is back already", async () => (await option(page, "allow-once").isDisabled()) || (await page.evaluate(() => window.__adeBench.stats().connected)));
  await pick(option(page, "allow-once"));
  await idle(page);
  check("an approval can be answered after a drop", (await lastText(page)) === "Answer: allow-once", await lastText(page));
} catch (error) {
  check("the run finished", false, String(error));
} finally {
  await app?.close().catch(() => {});
  network?.close();
  server?.kill("SIGTERM");
  await sleep(300);
  rmSync(folder, { recursive: true, force: true });
}
finish();
