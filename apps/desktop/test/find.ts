// Finding text in a session and the filter of the session list, in the built app with the real server. One session
// is made up and has 50,000 events. In the other one works the pretend agent. No real agent is started.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/find.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import type { ElectronApplication, Page } from "playwright-core";
import type { RowsPage, Session } from "../../../packages/client/src/protocol.ts";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const composer = id("composer");
const textOf = async (page: Page, selector: string) => (await page.locator(selector).last().textContent({ timeout: 1_000 }).catch(() => "")) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();

/** What is marked as the current place, and whether all of it is on screen and not behind the bar. */
const current = (page: Page) => page.evaluate(() => {
  const range = [...(CSS.highlights.get("find-now") ?? [])][0] as Range | undefined;
  if (!range) return undefined;
  const { top, bottom } = range.getBoundingClientRect();
  const chat = document.querySelector(".transcript")!.getBoundingClientRect();
  const bar = document.querySelector(".find-bar")!.getBoundingClientRect();
  const row = range.startContainer.parentElement!.closest<HTMLElement>(".row");
  return { text: range.toString(), row: Number(row?.dataset.index), inOutput: range.startContainer.parentElement!.closest(".output") !== null, seen: top >= bar.bottom && bottom <= chat.bottom };
});
const marks = (page: Page) => page.evaluate(() => CSS.highlights.get("find")?.size ?? 0);

let app: ElectronApplication | undefined;
let daemon: ChildProcess | undefined;

async function run(): Promise<void> {
  const data = join(folder, "data-find");
  const program = built("ade-daemon");
  execFileSync(program, ["seed", "--sessions", "1", "--events", "50000", "--data", data], { stdio: "pipe" });
  const agents = join(folder, "agents.json");
  writeFileSync(agents, JSON.stringify({ pretend: { name: "Pretend agent", command: built("examples/fake_agent"), args: [], askMode: "ask" } }));
  const shop = join(folder, "acme-api");
  mkdirSync(shop);
  const { ADE_TOKEN: _, ...env } = process.env;
  daemon = spawn(program, ["--port", "0", "--data", data, "--agents", agents], { env, stdio: ["ignore", "pipe", "ignore"] });
  const { port, token } = await new Promise<{ port: number; token: string }>((done, failed) => {
    createInterface({ input: daemon!.stdout! }).once("line", (line) => done(JSON.parse(line)));
    daemon!.once("exit", () => failed(new Error("the server stopped")));
  });
  const ask = async (path: string, body?: object) => {
    const answer = await fetch(`http://127.0.0.1:${port}${path}`, { headers: { authorization: `Bearer ${token}`, "content-type": "application/json" }, ...(body ? { method: "POST", body: JSON.stringify(body) } : {}) });
    if (!answer.ok) throw new Error(`${path}: ${answer.status} ${await answer.text()}`);
    return answer.json();
  };
  const { sessions } = (await ask("/sessions")) as { sessions: Session[] };
  const old = sessions[0]!;
  const { session: live } = (await ask("/sessions", { agent: "pretend", folder: shop, text: "work 12" })) as { session: Session };
  const opened = await launch({ ADE_URL: `http://127.0.0.1:${port}`, ADE_TOKEN: token, ADE_USER_DATA: join(folder, "user-find") });
  app = opened.app;
  const { page } = opened;

  await page.click(id(`session-${live.id}`));
  const status = () => textOf(page, ".session[aria-current] .status");
  const idle = () => until("the turn ends", async () => (await status()) === "Done");
  const say = async (text: string) => {
    await page.fill(composer, text);
    await page.press(composer, "Enter");
    await until(`"${text}" is sent`, async () => (await page.inputValue(composer)) === "" && (await textOf(page, ".row.user")) === text);
    await idle();
  };
  await idle();
  await say("meta-output");
  await say("compact");
  await say("work 12");
  await say("Um café é bom, and a cafe is good");
  await say("hello");
  const folds = () => page.locator(id("fold")).evaluateAll((all) => all.map((e) => e.getAttribute("aria-expanded")));
  await until("finished turns are folded", async () => (await folds()).join() === "false,false");

  // Open, type, and go on
  const rowTop = () => page.locator(".row.user").last().evaluate((e) => e.getBoundingClientRect().top);
  const unmoved = await rowTop();
  await page.focus(composer);
  await page.keyboard.press("Control+f");
  await page.locator(id("find-bar")).waitFor();
  await until("the list has room for the bar", () => page.evaluate(() => new DOMMatrix(getComputedStyle(document.querySelector(".transcript .rows")!).transform).m42 === 64));
  check("the bar moves nothing on screen", Math.abs((await rowTop()) - unmoved) < 1, [unmoved, await rowTop()]);
  const words = () => textOf(page, id("find-count"));
  const counts = async (wanted: string) => until(`the bar says "${wanted}"`, async () => (await words()) === wanted);
  await page.keyboard.type("CAFE");
  await counts("3 of 4");
  check("capital letters and accents make no difference", (await marks(page)) === 4);
  await until("the current place is marked", async () => (await current(page))?.text === "café");
  check("it is on screen", (await current(page))!.seen);
  await shot(page, "1-find");
  await page.keyboard.press("Enter");
  await counts("4 of 4");
  check("the next place in the same message", (await current(page))?.text === "cafe");
  await page.keyboard.press("Enter");
  await counts("1 of 4");
  check("after the last place comes the first", (await current(page))?.text === "café");
  await page.keyboard.press("Shift+Enter");
  await counts("4 of 4");
  check("the message to the agent stays as it was", (await page.inputValue(composer)) === "");

  // In a folded turn
  const lineTop = (nth: number) => page.locator(id("fold")).nth(nth).evaluate((e) => e.getBoundingClientRect().top);
  const before = await lineTop(1);
  await page.evaluate(() => { window.__tops = []; const line = document.querySelectorAll('[data-testid="fold"]')[1]!; const look = () => { window.__tops!.push(line.getBoundingClientRect().top); requestAnimationFrame(look); }; look(); });
  await page.fill(id("find-text"), "File-7.rs");
  await counts("2 of 2");
  await until("a place in a folded turn opens it", async () => (await folds()).join() === "false,true");
  await until("and is marked", async () => (await current(page))?.text === "file-7.rs");
  const tops = await page.evaluate(() => window.__tops!);
  check("the line of the turn never moved", before > 0 && tops.every((top) => Math.abs(top - before) < 1), [before, Math.min(...tops), Math.max(...tops)]);
  check("the place is on screen", (await current(page))!.seen);
  await shot(page, "2-find-in-fold");
  await page.click(id("find-previous"));
  await until("the other turn opens, too", async () => (await folds()).join() === "true,true" && (await current(page))?.seen === true);

  // In an output
  await page.fill(id("find-text"), "an  ERROR");
  await counts("1 of 1");
  await until("a place in an output opens it", async () => { const now = await current(page); return now?.text === "an error" && now.inOutput && now.seen; });
  await shot(page, "3-find-in-output");
  await page.fill(id("find-text"), "index for session");
  await counts("1 of 1");
  await until("a place in the summary of a compaction opens that", async () => { const now = await current(page); return now?.text === "index for session" && now.inOutput && now.seen; });

  // New rows
  await page.fill(id("find-text"), "You said");
  await counts("1 of 1");
  await page.focus(composer);
  await say("something else");
  check("new rows don't change the count by themselves", (await words()) === "1 of 1");
  await page.focus(composer);
  await page.keyboard.press("Control+f");
  await until("the key selects the words in the bar", () => page.evaluate(() => { const field = document.activeElement as HTMLInputElement; return field.dataset.testid === "find-text" && field.selectionStart === 0 && field.selectionEnd === field.value.length; }));
  await page.keyboard.press("Enter");
  await counts("2 of 2");
  await page.fill(id("find-text"), "nowhere at all");
  await counts("Nothing found");
  check("then nothing is marked", (await marks(page)) === 0 && (await current(page)) === undefined && await page.isDisabled(id("find-next")));
  await page.keyboard.press("Escape");
  await until("Escape closes the bar", async () => (await count(page, id("find-bar"))) === 0);
  check("the focus goes back, and no mark stays", (await page.evaluate(() => document.activeElement?.getAttribute("data-testid") === "composer" && !CSS.highlights.has("find") && !CSS.highlights.has("find-now"))));

  // Far away in a session of 50,000 events
  await page.click(id(`session-${old.id}`));
  await until("the long session is open", async () => (await count(page, `${id("row")}:not([aria-busy])`)) > 3);
  const { rows } = (await ask(`/sessions/${old.id}/rows?start=0&limit=40`)) as RowsPage;
  const far = rows.find((row) => row.type === "user")!;
  await page.click(id("more"));
  await page.click(id("find-open"));
  await page.locator(id("find-bar")).waitFor();
  await page.fill(id("find-text"), "e");
  await until("a letter that is everywhere has a limit", async () => /^[\d,]+ of [\d,]+\+$/.test(await words()));
  if (far.type === "user") await page.fill(id("find-text"), far.text.slice(0, 150));
  await until("a row that was not loaded is found", async () => /^\d+ of \d+$/.test(await words()));
  for (let i = 0; i < 50 && !(await words()).startsWith("1 of"); i++) await page.keyboard.press("Enter");
  await until("and shown", async () => { const now = await current(page); return now?.row === far.index && now.seen; });
  await shot(page, "4-find-far");
  const stats = await page.evaluate(() => window.__adeBench!.stats());
  check("nothing was lost or repeated, and few rows are in the page", stats.gaps === 0 && stats.duplicates === 0 && stats.maxRowsInDom <= 150, stats);

  // The filter of the list
  const listed = () => page.locator(".session").evaluateAll((all) => all.map((e) => e.getAttribute("data-testid")));
  const choose = async (kind: string, value: string) => { await page.click(id("filter")); await page.click(`${id("filter-choice")}[data-kind="${kind}"][data-value="${value}"]`); };
  await page.click(id("filter"));
  await shot(page, "5-filter");
  check("the filter offers the agents and projects of the sessions", (await page.locator(`${id("filter-choice")}[data-kind="agent"]`).count()) === 2 && (await count(page, `${id("filter-choice")}[data-value="acme-api"]`)) === 1);
  await page.keyboard.press("Escape");
  await choose("agent", "pretend");
  await until("only the sessions of this agent are listed", async () => (await listed()).join() === `session-${live.id}`);
  await choose("state", "needs_you");
  await until("two choices count together", async () => (await listed()).length === 0 && (await textOf(page, ".session-list")).includes("Nothing found"));
  check("a line says what is chosen", (await textOf(page, ".filter-line")) === "Only Needs you, Pretend agent");
  await shot(page, "6-filtered");
  await page.click(id("filter-clear"));
  await until("all sessions are back", async () => (await listed()).length === 2 && (await count(page, ".filter-line")) === 0);
  await page.click(id("rail-settings"));
  await page.keyboard.press("Control+f");
  await page.locator(id("settings")).waitFor();
  check("the bar does not open in front of Settings", (await count(page, id("find-bar"))) === 0);
}

declare global {
  interface Window { __tops?: number[] }
}

try {
  await run();
} catch (error) {
  check("the run ends", false, String(error));
} finally {
  await app?.close().catch(() => undefined);
  daemon?.kill();
  rmSync(folder, { recursive: true, force: true });
}
finish();
