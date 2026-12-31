// Runs the built app against the real server with a pretend agent. No real agent is started.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/agent.ts [--target <cargo target folder>] [--shots <folder>]
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { connect, createServer, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { _electron, type ElectronApplication, type Locator, type Page } from "playwright-core";
import { askHeight } from "../../../packages/ui/src/approval.ts";

const root = resolve(import.meta.dirname, "../../..");
const argument = (name: string) => {
  const at = process.argv.indexOf(name);
  return at > 0 ? resolve(process.argv[at + 1]!) : undefined;
};
const target = argument("--target") ?? join(root, "target");
const built = (name: string) => {
  const file = ["release", "debug"].map((kind) => join(target, kind, name)).find(existsSync);
  if (!file) throw new Error(`Build ${name} first`);
  return file;
};
const daemon = built("ade-daemon");
const pretend = built("examples/fake_agent");
const shots = argument("--shots");
if (shots) mkdirSync(shots, { recursive: true });

const folder = mkdtempSync(join(tmpdir(), "ade-agent-"));
const work = join(folder, "demo-project");
mkdirSync(work);
const agents = join(folder, "agents.json");
writeFileSync(agents, JSON.stringify({ pretend: { name: "Pretend agent", command: pretend, args: [], askMode: "ask" } }));

let failures = 0;
function check(name: string, ok: boolean, detail: unknown = ""): void {
  if (!ok) failures++;
  console.log(`${ok ? "ok  " : "FAIL"} ${name} ${ok ? "" : typeof detail === "string" ? detail : JSON.stringify(detail)}`);
}
const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));
async function until(what: string, test: () => Promise<boolean>, timeout = 10_000): Promise<boolean> {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    if (await test()) return true;
    await sleep(25);
  }
  check(what, false, "it did not happen in time");
  return false;
}

async function launch(env: Record<string, string>): Promise<{ app: ElectronApplication; page: Page }> {
  const electron = (await import("electron")).default as unknown as string;
  const { ADE_URL, ADE_TOKEN, ADE_AGENTS, ...rest } = process.env;
  const app = await _electron.launch({
    executablePath: electron, args: [join(root, "apps/desktop")],
    env: { ...(rest as Record<string, string>), ADE_BENCH: "1", ADE_USER_DATA: join(folder, "user"), ...env },
  });
  const page = await app.firstWindow();
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (e) => check("no page errors", false, String(e)));
  await page.waitForFunction(() => window.__adeBench?.stats().connected, null, { timeout: 15_000 });
  return { app, page };
}
const shot = async (page: Page, name: string) => { if (shots) await page.screenshot({ path: join(shots, `${name}.png`) }); };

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
const lastText = async (page: Page) => (await page.locator(".row.text").last().textContent()) ?? "";
const idle = (page: Page) => until("the turn ends", async () => (await status(page)) === "Done");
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
  return { sessions, rows } as { sessions: any[]; rows: any[] };
});

/** Compares the drawn approvals with the heights that the list guesses. A wrong guess makes the chat jump. */
async function heights(page: Page): Promise<void> {
  const { rows } = await serverRows(page);
  const drawn = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>(".row.ask")].map((e) => ({ index: Number(e.dataset.index), height: e.offsetHeight, width: e.clientWidth - 48 })));
  const wrong = drawn.map((d) => ({ ...d, guess: askHeight(rows.find((r) => r.index === d.index), d.width) })).filter((d) => Math.abs(d.guess - d.height) > 30);
  check(`the guessed heights of ${drawn.length} approvals are close`, drawn.length > 0 && wrong.length === 0, wrong);
}

/** Passes everything on to the server, and can cut every connection like a bad network. */
function proxy(port: number): Promise<{ url: string; cut: () => void; close: () => void }> {
  const open = new Set<Socket>();
  const server = createServer((client) => {
    const upstream = connect(port, "127.0.0.1");
    for (const [from, to] of [[client, upstream], [upstream, client]] as const) {
      open.add(from);
      from.on("error", () => {});
      from.on("close", () => { open.delete(from); to.destroy(); });
      from.pipe(to);
    }
  });
  const cut = () => { for (const socket of open) socket.resetAndDestroy(); };
  return new Promise((done) => server.listen(0, "127.0.0.1", () => {
    const { port } = server.address() as { port: number };
    done({ url: `http://127.0.0.1:${port}`, cut, close: () => { cut(); server.close(); } });
  }));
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
  await until("the only agent is chosen", async () => (await page.inputValue('[data-testid="new-session-agent"]')) === "pretend");
  check("the form shows the agent's name", (await page.locator('[data-testid="new-session-agent"]').textContent()) === "Pretend agent");
  check("an empty form can't start", await page.locator('[data-testid="new-session-start"]').isDisabled());
  await page.fill('[data-testid="new-session-text"]', "hello there");
  await page.fill('[data-testid="new-session-folder"]', join(folder, "missing"));
  await page.click('[data-testid="new-session-start"]');
  await until("a wrong folder is explained", async () => ((await page.locator('[data-testid="new-session-error"]').textContent()) ?? "") !== "");
  check("the form keeps the task after an error", (await page.inputValue('[data-testid="new-session-text"]')) === "hello there");
  // A stand-in for the system's dialog, which a test can't click.
  await app.evaluate(({ dialog }, path) => { dialog.showOpenDialog = (async () => ({ canceled: false, filePaths: [path] })) as any; }, work);
  await page.click('[data-testid="new-session-choose"]');
  await until("the folder dialog fills in the folder", async () => (await page.inputValue('[data-testid="new-session-folder"]')) === work);
  // The picture must not show a real folder of this computer.
  if (shots) {
    await page.fill('[data-testid="new-session-folder"]', "/work/demo-project");
    await page.fill('[data-testid="new-session-text"]', "Run the tests, and fix what fails.");
    await page.locator('[data-testid="new-session-error"]').evaluate((e) => (e.textContent = ""));
    await shot(page, "new-session");
    await page.fill('[data-testid="new-session-folder"]', work);
    await page.fill('[data-testid="new-session-text"]', "hello there");
  }
  await page.click('[data-testid="new-session-start"]');
  await page.waitForSelector(composer);
  await until("text arrives", async () => (await lastText(page)).includes("Olá, 日本 👋"));
  await idle(page);
  const made = (await serverRows(page)).sessions[0];
  check("the session has the right title, project and agent", made.title === "hello there" && made.project === "demo-project" && made.agent === "pretend" && made.live === true, made);
  check("the list shows the agent's name", (await page.locator(".session .agent").first().textContent()) === "Pretend agent");
  check("no Stop button when nothing runs", (await page.locator('[data-testid="stop"]').count()) === 0);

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
  check("the session needs you", (await status(page)) === "Needs you" && (await page.locator('[data-testid="needs-you"]').textContent()) === "1 needs you");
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
  check("the other approval is untouched", (await card(page).locator('[data-testid="ask-detail"]').textContent()) === "git status" && (await status(page)) === "Needs you");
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
  await page.fill(composer, "do this next");
  await page.press(composer, "Enter");
  await until("the refusal is shown", async () => ((await page.locator(".composer [role=status]").textContent()) ?? "") !== "");
  check("the composer keeps a refused message", (await page.inputValue(composer)) === "do this next");
  await page.evaluate(() => window.__adeBench.resetStats());
  await sleep(700);
  const live = await page.evaluate(() => window.__adeBench.stats());
  check("text redraws only its own row, once per frame", live.maxCommitsPerFrame === 1 && live.otherRowRenders === 0, live);
  await page.click('[data-testid="stop"]');
  await idle(page);
  check("the kept message can be sent afterwards", (await page.inputValue(composer)) === "do this next");
  await page.press(composer, "Enter");
  await until("the agent answers it", async () => (await lastText(page)) === "You said: do this next");
  await idle(page);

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
  ({ app, page } = await launch(own));
  await until("after a restart, the approval is cancelled", async () => (await card(page).count()) === 0 && (await card(page, "cancelled").count()) > 0);
  check("a restart leaves no buttons", (await page.locator('[data-testid="ask-option"]').count()) === 0);
  check("a restart is explained", ((await page.locator(".row.notice").last().textContent()) ?? "").includes("ADE stopped"), await page.locator(".row.notice").last().textContent());
  await app.close();

  // Bad network. This server is started here, so that a proxy can stand between it and the app.
  const { ADE_TOKEN: _, ...env } = process.env;
  server = spawn(daemon, ["--port", "0", "--data", join(folder, "data-2"), "--agents", agents], { env, stdio: ["ignore", "pipe", "inherit"] });
  const { port, token } = await new Promise<{ port: number; token: string }>((done, failed) => {
    createInterface({ input: server!.stdout! }).once("line", (line) => done(JSON.parse(line)));
    server!.once("exit", () => failed(new Error("the server stopped")));
  });
  network = await proxy(port);
  ({ app, page } = await launch({ ADE_URL: network.url, ADE_TOKEN: token, ADE_USER_DATA: join(folder, "user-2") }));
  await page.fill('[data-testid="new-session-folder"]', work);
  await page.fill('[data-testid="new-session-text"]', "burst");
  await until("the form is ready", () => page.locator('[data-testid="new-session-start"]').isEnabled());
  await page.click('[data-testid="new-session-start"]');
  await page.waitForSelector(composer);
  let drops = 0;
  while ((await status(page)) !== "Done" && drops < 60) {
    await sleep(60 + (drops * 37) % 200);
    network.cut();
    drops++;
    await page.waitForFunction(() => window.__adeBench.stats().connected, null, { timeout: 10_000 });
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
console.log(failures === 0 ? "All checks passed" : `${failures} checks failed`);
process.exit(failures === 0 ? 0 : 1);
