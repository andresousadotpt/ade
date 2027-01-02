// Usage and the year in review: a year of made-up work on two servers, whose numbers are known, and the picture that
// it saves. Both servers are real and on this computer.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/usage.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { home, Other } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const DAY = 86_400_000;
const AGENTS = [["claude", "Claude"], ["codex", "Codex"], ["opencode", "OpenCode"]] as const;
const agents = join(folder, "agents.json");
writeFileSync(agents, JSON.stringify(Object.fromEntries(AGENTS.map(([id, name]) => [id, { name, command: built("examples/fake_agent"), args: [], askMode: "ask" }]))));

type Turn = { day: number; session: number; agent: string; ms: number; input: number; cached: number; output: number; cost: number | null };
/** Always the same work: fewer turns at weekends, none in two weeks of summer. Codex says no cost. */
function yearOf(seed: number, sessions: number): Turn[] {
  let state = seed;
  const dice = (sides: number) => (state = (state * 48_271) % 2_147_483_647) % sides;
  const turns: Turn[] = [];
  for (let day = 0; day < 365; day++) {
    const date = new Date(Date.now() - day * DAY);
    const free = date.getMonth() === 7 && date.getDate() < 17;
    const each = 1 + dice(3);
    const many = free ? 0 : [0, 6].includes(date.getDay()) ? dice(5) : 12 + dice(30);
    for (let turn = 0; turn < many; turn++) {
      const agent = AGENTS[[0, 0, 0, 0, 1, 1, 2][dice(7)]!]![0];
      const big = agent === "claude" ? 4 : agent === "codex" ? 3 : 1;
      turns.push({ day, session: 1 + ((day * 2 + dice(each)) % sessions), agent, ms: 20_000 + dice(600_000), input: dice(9_000) * big, cached: dice(90_000) * big, output: dice(3_000) * big, cost: agent === "codex" ? null : dice(150_000) * big });
    }
  }
  return turns;
}
function fill(data: string, turns: Turn[], sessions: number): void {
  const db = new DatabaseSync(join(data, "ade.sqlite3"), { timeout: 5_000 });
  const noon = new Date().setHours(0, 0, 0, 0) + 1_000;
  db.exec("BEGIN IMMEDIATE");
  const session = db.prepare("INSERT INTO sessions (num, id, title, project, agent, status, last_seq, row_count, updated_at) VALUES (?, ?, ?, ?, 'claude', 'done', 0, 0, 0)");
  for (let num = 1; num <= sessions; num++) session.run(1_000 + num, `s${num}`, `Made-up work ${num}`, num % 3 === 0 ? "storefront" : "acme-api");
  const turn = db.prepare("INSERT INTO usage_turns VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)");
  const tokens = db.prepare("INSERT INTO usage_tokens VALUES (?, ?, ?, ?, ?, ?)");
  turns.forEach((one, index) => {
    const num = index + 1;
    // Just after midnight today, so that nothing is in the time that is still to come.
    const ended = new Date(noon).setDate(new Date(noon).getDate() - one.day) + (one.day === 0 ? 0 : ((index * 977) % 50_000) * 1_000);
    const project = one.session % 3 === 0 ? "storefront" : "acme-api";
    turn.run(num, 1_000 + one.session, one.agent, project, project, one.session % 9 === 0 ? 1 : 0, ended - one.ms, ended, one.ms, "Chosen", one.cost, one.cost === null ? null : "USD");
    tokens.run(num, `${one.agent}-large`, one.input, one.cached, one.output, one.input + one.cached + one.output);
  });
  db.exec("COMMIT");
  db.close();
}
const add = (turns: Turn[], of: (turn: Turn) => number | null) => turns.reduce((sum, turn) => sum + (of(turn) ?? 0), 0);
const dollars = (micros: number) => (micros < 1e8 ? `$${(micros / 1e6).toFixed(2)}` : `$${Math.round(micros / 1e6).toLocaleString("en")}`);

const mini = new Other("mac-mini");
let app: ElectronApplication | undefined;
try {
  await mini.start();
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agents }));
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  await page.click(id("rail-usage"));
  await until("it says that nothing is counted yet", async () => (await textOf(page, id("usage-none"))).startsWith("No agent has worked since ADE counts"));
  check("and there is no year", (await count(page, id("usage-year"))) === 0);
  await page.keyboard.press("Escape");
  await until("Escape closes it", async () => (await count(page, id("usage"))) === 0);

  const { me, door } = await home<{ me: string; door: number }>(page, "GET", "/shared");
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [`http://127.0.0.1:${door}`] } });
  const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
  await mini.ask("POST", "/shared/join", { invitation, name: mini.name, control: true });
  const here = yearOf(7, 240);
  const there = yearOf(99, 120);
  fill(join(folder, "home"), here, 240);
  fill(join(folder, mini.name), there, 120);

  // The numbers
  await page.click(id("rail-usage"));
  await page.locator(`${id("usage-server")}[data-name="mac-mini"] small`).filter({ hasText: "$" }).waitFor({ timeout: 30_000 });
  const inTime = (turns: Turn[], days: number) => turns.filter(({ day }) => day < days);
  const both = [...here, ...there];
  for (const days of [7, 90, 30]) {
    const turns = inTime(both, days);
    await page.click(`${id("usage-days")}[data-days="${days}"]`);
    const headline = `${dollars(add(turns, ({ cost }) => cost))} at API prices`;
    await until(`the cost of ${days} days adds up`, async () => (await textOf(page, id("usage-headline"))) === headline);
    check("there is a bar for each day", (await count(page, id("usage-bar"))) === days);
  }
  const month = inTime(both, 30);
  const fact = (name: string) => textOf(page, `${id("usage-fact")}[data-name="${name}"]`);
  const millions = (of: (turn: Turn) => number) => `${(Math.round(add(month, of) / 1e5) / 10).toLocaleString("en")} million`;
  check("the new tokens add up", (await fact("New tokens")) === millions(({ input, output }) => input + output), [await fact("New tokens"), millions(({ input, output }) => input + output)]);
  check("the cached ones, too", (await fact("Cached tokens")) === millions(({ cached }) => cached), await fact("Cached tokens"));
  check("what is missing is said", (await textOf(page, id("usage-note"))) === "Codex reports no cost.", await textOf(page, id("usage-note")));
  check("the amount of a server is next to its name", (await textOf(page, `${id("usage-server")}[data-name="mac-mini"] small`)) === dollars(add(inTime(there, 30), ({ cost }) => cost)));
  await shot(page, "1-usage");
  const cells = (row: string) => page.locator(`${id("usage-line")}:has(th :text-is("${row}")) td`).allTextContents();
  const acme = await cells("acme-api");
  const ofAcme = month.filter(({ session }) => session % 3 !== 0);
  check("a project has its turns and its cost", acme[1] === ofAcme.length.toLocaleString("en") && acme[5] === dollars(add(ofAcme, ({ cost }) => cost)), acme);
  await page.click(`${id("usage-tab")}[data-tab="agents"]`);
  const codex = await cells("Codex");
  check("an agent without a cost has a gap", codex[1] === month.filter(({ agent }) => agent === "codex").length.toLocaleString("en") && codex[5] === "Not reported", codex);
  await page.click(`${id("usage-tab")}[data-tab="models"]`);
  check("each model has a line", (await count(page, id("usage-line"))) === 3);
  await page.click(`${id("usage-tab")}[data-tab="sessions"]`);
  await until("the sessions are there", async () => (await count(page, id("usage-session"))) > 20);
  await shot(page, "2-sessions");

  // The chart
  const bars = `${id("usage-bar")} i`;
  check("the chart shows who has a cost", new Set(await page.locator(bars).evaluateAll((all) => all.map((one) => (one as HTMLElement).dataset.name))).size === 2);
  await page.click(`${id("usage-metric")}[data-metric="tokens"]`);
  await until("and then everybody with tokens", async () => new Set(await page.locator(bars).evaluateAll((all) => all.map((one) => (one as HTMLElement).dataset.name))).size === 3);
  await page.locator(id("usage-bar")).nth(20).hover();
  await until("a bar says its numbers", async () => (await textOf(page, id("usage-tip"))).includes("Together"));
  await shot(page, "3-tokens");
  await page.mouse.move(5, 5);
  await page.focus(id("usage-chart"));
  await page.keyboard.press("End");
  const last = await textOf(page, id("usage-tip"));
  await page.keyboard.press("ArrowLeft");
  check("the keyboard goes from day to day", last !== "" && (await textOf(page, id("usage-tip"))) !== last, last);

  // One server
  await page.click(`${id("usage-server")}[data-name="mac-mini"]`);
  const own = `${dollars(add(inTime(there, 30), ({ cost }) => cost))} at API prices`;
  await until("one server has its own sum", async () => (await textOf(page, id("usage-headline"))) === own);
  await page.click(id("usage-all"));

  // How fast it opens, without anything in memory
  const times: number[] = [];
  for (let i = 0; i < 3; i++) {
    await page.reload();
    await page.waitForFunction(() => window.__adeBench?.stats().connected, null, { timeout: 15_000 });
    times.push(await page.evaluate(async () => {
      const began = performance.now();
      document.querySelector<HTMLElement>('[data-testid="rail-usage"]')!.click();
      while (!document.querySelector('[data-testid="usage-bar"] i')) await new Promise(requestAnimationFrame);
      await new Promise(requestAnimationFrame);
      return performance.now() - began;
    }));
  }
  console.log(`It opened in ${times.map(Math.round).join(", ")} ms`);
  check("it opens in under 200 ms with a year of data", Math.min(...times) < 200, times.map(Math.round));

  // A server that is away
  await page.locator(`${id("usage-server")}[data-name="mac-mini"] small`).filter({ hasText: "$" }).waitFor();
  await mini.stop();
  await until("a server that is away keeps its numbers, and the page says so", async () => (await textOf(page, id("usage-note"))).includes("mac-mini can't be reached. Its numbers are from"), 30_000);

  // The year
  const now = new Date();
  const year = now.getMonth() > 5 ? now.getFullYear() : now.getFullYear() - 1;
  const inYear = (turns: Turn[]) => turns.filter(({ day }) => new Date(now.getFullYear(), now.getMonth(), now.getDate() - day).getFullYear() === year);
  await mini.start();
  await page.click(`${id("usage-year")}[data-year="${year}"]`);
  const sessions = new Set(inYear(here).map(({ session }) => session)).size + new Set(inYear(there).map(({ session }) => session)).size;
  const days = new Set(inYear(both).map(({ day }) => day)).size;
  await until("the year adds up", async () => (await textOf(page, id("year-title"))) === `${sessions} sessions on ${days} days`, 30_000);
  check("each day with work has a square", (await count(page, id("year-day"))) === days);
  check("the free days are noticed", (await textOf(page, id("year-about"))).includes("In August you took "), await textOf(page, id("year-about")));
  await shot(page, "4-year");

  // The picture
  await page.evaluate(() => {
    const seen: string[] = [];
    Object.assign(window, { seen });
    const before = CanvasRenderingContext2D.prototype.fillText;
    CanvasRenderingContext2D.prototype.fillText = function (...args) {
      seen.push(args[0]);
      return before.apply(this, args);
    };
  });
  const drawn = () => page.evaluate(() => (window as unknown as { seen: string[] }).seen.splice(0));
  await page.click(id("year-save"));
  await page.waitForSelector(id("year-picture"));
  const first = await drawn();
  const names = ["acme-api", "storefront", "mac-mini", "This Mac"];
  check("the picture has no names of projects and servers", first.includes("2 projects") && first.includes("2 servers") && !names.some((name) => first.includes(name)), first.slice(-14));
  await shot(page, "5-picture");
  await page.click(id("year-projects"));
  const second = await drawn();
  check("the names of projects come when they are turned on", second.includes("acme-api") && second.includes("storefront") && !second.includes("mac-mini"));
  const file = join(folder, "year.png");
  await app.evaluate(({ session }, path) => void session.defaultSession.once("will-download", (_event, item) => {
    Object.assign(globalThis, { pictureName: item.getFilename() });
    item.setSavePath(path);
  }), file);
  await page.click(id("year-download"));
  await until("the picture is saved", async () => existsSync(file) && readFileSync(file).length > 20_000);
  const picture = readFileSync(file);
  check("it is a PNG with its size", picture.subarray(1, 4).toString() === "PNG" && picture.readUInt32BE(16) === 2_400 && picture.readUInt32BE(20) > 1_000, [picture.readUInt32BE(16), picture.readUInt32BE(20)]);
  check("and has a good name", (await app.evaluate(() => (globalThis as unknown as { pictureName: string }).pictureName)) === `ADE ${year} in review.png`);
  await until("the dialog closes", async () => (await count(page, id("year-picture"))) === 0);

  // A small window
  await page.setViewportSize({ width: 820, height: 700 });
  await page.click(id("usage-all"));
  await until("nothing is wider than a small window", async () => page.evaluate(() => { const one = document.querySelector('[data-testid="usage-page"]'); return one !== null && one.scrollWidth <= one.clientWidth; }));
  await shot(page, "6-small");
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.click(`${id("usage-days")}[data-days="1"]`);
  await until("the last 24 hours have a bar for each", async () => (await count(page, id("usage-bar"))) === 24);
  await page.click(`${id("usage-metric")}[data-metric="time"]`);
  await page.click(`${id("usage-tab")}[data-tab="bars"]`);
  const ofHours = (await page.locator(`${id("usage-line")} td:nth-of-type(1)`).allTextContents()).map(Number);
  const inDay = Number(await fact("Sessions"));
  check("a session with two agents counts once in an hour", ofHours.length > 0 && ofHours.every((count) => count > 0 && count <= inDay), [ofHours, inDay]);
  await shot(page, "7-hours");
  check("nothing went wrong on the page", errors.length === 0, errors);
} catch (error) {
  for (const window of app?.windows() ?? []) await shot(window, "0-error");
  check("no error", false, String(error));
} finally {
  await app?.close();
  await mini.stop();
  rmSync(folder, { recursive: true, force: true });
}
finish();
