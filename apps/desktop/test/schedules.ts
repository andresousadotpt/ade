// Schedules: make one from a saved setup, let it run at its times, and look at what it found. Two servers on this
// computer, both real, with a pretend agent. The other one has a pretend clock.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/schedules.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { renameSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const git = (path: string, ...args: string[]) => execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "init.defaultBranch=main", ...args], { cwd: path, stdio: "pipe" });
type Run = { id: number; state: string; session: string | null };
type Scheduled = { id: string; name: string; paused: string | null; working: boolean; next: number | null; commands: { command: string; names: string[] }[]; when: object; minutes: number; ends: number | null; last: Run | null; setup: { text: string } };

/** The clock of the other server: today, at this hour. */
const clock = join(folder, "clock");
const today = new Date();
const hour = (hours: number) => {
  writeFileSync(`${clock}.new`, String(new Date(today).setHours(hours, 0, 1, 0)));
  renameSync(`${clock}.new`, clock);
};
hour(1);

const mini = new Other("mac-mini", undefined, ["--schedule-clock", clock]);
let app: ElectronApplication | undefined;
try {
  const first = project("work/acme-api");
  git(first, "init", "-q");
  writeFileSync(join(first, "orders.ts"), "export const orders = [];\n");
  git(first, "add", ".");
  git(first, "commit", "-qm", "List the orders");
  git(first, "clone", "-q", first, join(project("mini-work"), "acme-api"));
  const copy = join(folder, "mini-work", "acme-api");
  await mini.start();
  await mini.ask("POST", "/sessions", { agent: "pretend", folder: copy, text: "Say hello" });
  await mini.ask("POST", "/variables", { variables: [{ name: "DATABASE_URL", value: ["made", "up", "address"].join("-"), kind: "secret", project: copy, environment: "development" }] });
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") }));
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  const there = async () => (await mini.ask<{ schedules: Scheduled[] }>("GET", "/schedules")).schedules;
  const one = async () => (await there())[0]!;
  const runs = async (of: string) => (await mini.ask<{ runs: Run[] }>("GET", `/schedules/${of}/runs`)).runs;
  const pick = async (menu: string, name: string) => {
    await page.click(id(menu));
    await page.click(`${id(`${menu}-choice`)}[data-name="${name}"]`);
  };
  const detail = (name: string) => `${id("schedule-detail")} ${id(name)}`;

  // Without a setup
  await page.click(id("rail-schedules"));
  await page.locator(id("schedule-none")).waitFor();
  check("nothing is planned", (await textOf(page, id("schedule-none"))).startsWith("Nothing is planned here"));
  await page.click(id("schedule-new"));
  await until("it says that it needs a setup", async () => (await textOf(page, id("schedule-no-setup"))).includes("needs a saved setup"));
  await shot(page, "0-none");
  await page.keyboard.press("Escape");

  // A group of two, and a setup
  const { me, door } = await home<{ me: string; door: number }>(page, "GET", "/shared");
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [`http://127.0.0.1:${door}`] } });
  const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
  await mini.ask("POST", "/shared/join", { invitation, name: mini.name, control: true });
  await page.locator(`${id("schedule-server")}[data-name="mac-mini"]`).waitFor({ timeout: 20_000 });
  const about = await home<{ project: object; apps: null }>(page, "POST", "/setups/about", { folder: first, apps: null });
  const quiet = `tool finish_run ${JSON.stringify({ result: "nothing_new", line: "The same tests fail as before" })}`;
  const setup = { name: "New failures on main", server: null, project: about.project, agent: { id: "pretend", name: "Agent at home" }, options: {}, model: null, worktree: true, permission: "ask", text: quiet, apps: null, variables: [] };
  const { id: saved } = await home<{ id: string }>(page, "POST", "/setups", { id: null, setup });
  await until("the other server has the setup", async () => (await mini.ask<{ setups: object[] }>("GET", "/setups")).setups.length === 1, 30_000);

  // Make one
  await page.click(id("schedule-new"));
  await pick("schedule-setup", "New failures on main");
  await until("it takes the name of the setup", async () => (await page.inputValue(id("schedule-name"))) === "New failures on main");
  check("and shows its task", (await textOf(page, id("schedule-text"))) === quiet);
  check("with its project and its apps", (await textOf(page, id("schedule-where"))) === "Project: acme-api. All apps of the project, as the page of each app says.", await textOf(page, id("schedule-where")));
  check("without a server it can't be saved", await page.locator(id("schedule-save")).isDisabled());
  await pick("schedule-server-pick", "mac-mini");
  await until("it says the next times", async () => (await textOf(page, id("schedule-times"))).includes("Next: "));
  check("and that the computer has to be on", (await textOf(page, id("schedule-times"))).includes("A computer that sleeps misses the time"));
  await page.click(`label:has(${id("schedule-hours")})`);
  await until("the next times change", async () => (await textOf(page, id("schedule-times"))).includes("Next: Today 02:00, Today 04:00, Today 06:00"));
  await page.click(id("schedule-add-command"));
  await page.fill(id("schedule-command"), "pnpm test");
  await page.click(id("schedule-secrets"));
  await page.click(`${id("schedule-secret")}[data-name="DATABASE_URL"]`);
  await page.keyboard.press("Escape");
  await shot(page, "1-new");
  await page.locator(id("schedule-save")).scrollIntoViewIfNeeded();
  await shot(page, "2-new-below");
  await page.click(id("schedule-save"));
  await page.locator(id("schedule-detail")).waitFor();
  const made = await one();
  check("it is saved on the server", made.name === "New failures on main" && JSON.stringify(Object.entries(made.when).sort()) === JSON.stringify([["every", 2], ["kind", "hours"], ["minute", 0]]) && JSON.stringify(made.commands) === JSON.stringify([{ command: "pnpm test", names: ["DATABASE_URL"] }]) && made.ends !== null, made);
  check("it says to try it once", (await textOf(page, id("schedule-try"))).includes("It has not run yet"));
  check("and what may happen without asking", (await textOf(page, id("schedule-may"))).includes("pnpm test with DATABASE_URL"));
  check("and when it is next", (await textOf(page, id("schedule-next"))).startsWith("Every 2 hours, next "));
  check("the other server is on time", (await textOf(page, `${id("schedule-server")}[data-name="mac-mini"]`)).includes("On time"), await textOf(page, `${id("schedule-server")}[data-name="mac-mini"]`));
  check("this one has nothing to do", (await textOf(page, id("schedule-server"))).includes("None"));

  // It runs by itself
  for (const at of [2, 4, 6]) {
    hour(at);
    await until(`the run of ${at}:00 ends`, async () => (await runs(made.id)).filter(({ state }) => state === "nothing_new").length === at / 2);
  }
  await until("three that found nothing are one line", async () => (await textOf(page, id("schedule-run-line"))).includes("Today 02:00 to 06:00"));
  check("with how many", (await count(page, id("schedule-run-line"))) === 1 && (await textOf(page, id("schedule-run-line"))).includes("Nothing new, 3 runs"));
  await page.click(id("schedule-unfold"));
  check("it can show each", (await count(page, id("schedule-run-line"))) === 4);
  await page.click(id("schedule-unfold"));
  check("the list says so", (await textOf(page, id("schedule-mark"))) === "Nothing new");

  // Another task, which needs the user
  const change = async (text: string) => {
    await home(page, "POST", "/setups", { id: saved, setup: { ...setup, text } });
    await until("the setup is new on the other server", async () => (await mini.ask<{ setups: { text: string }[] }>("GET", "/setups")).setups[0]!.text === text, 30_000);
  };
  await change("ask");
  check("a schedule keeps its own copy of the setup", (await one()).setup.text === quiet);
  await page.click(id("schedule-edit"));
  check("the form has what was saved", (await page.inputValue(id("schedule-command"))) === "pnpm test" && (await textOf(page, id("schedule-text"))) === quiet);
  await page.click(id("schedule-setup"));
  await page.locator(`${id("schedule-setup-choice")}[data-name="New failures on main"]`).nth(1).click();
  await until("it shows the new task", async () => (await textOf(page, id("schedule-text"))) === "ask");
  await page.fill(id("schedule-minutes"), "10");
  await page.click(`${id("schedule-save")}:not([disabled])`);
  await until("it is changed", async () => (await one()).setup.text === "ask" && (await one()).minutes === 10);
  await page.locator(id("schedule-form")).waitFor({ state: "detached" });
  hour(8);
  await until("it needs the user", async () => (await textOf(page, id("schedule-mark"))) === "Needs you");
  // The history is asked for after the state has changed.
  await until("the history has the run", async () => (await textOf(page, id("schedule-run-line"))).includes("08:"));
  check("the history says why", (await textOf(page, id("schedule-run-line"))).includes("Allow from now on"));
  check("the list on the left counts it", (await textOf(page, `${id("schedule-list")}[data-list="needs_you"]`)) === "Needs you1");
  await shot(page, "3-needs-you");
  await page.click(id("schedule-allow"));
  const asked = (await textOf(page, id("allow-words"))).trim();
  await shot(page, "4-allow");
  await page.click(id("allow-now"));
  await page.locator(id("allow-command")).waitFor({ state: "detached" });
  check("the exact words are allowed", asked !== "" && (await one()).commands.some(({ command, names }) => command === asked && names.length === 0), [asked, (await one()).commands]);
  check("and nothing started", (await runs(made.id)).length === 4);
  await until("the button is gone", async () => (await count(page, id("schedule-allow"))) === 0);

  // The session that waits
  await page.click(id("schedule-session"));
  await page.locator(id("schedule-strip")).waitFor();
  check("its chat says that it stopped", (await textOf(page, id("schedule-strip"))).includes("stopped here because it needs you"));
  check("the list of sessions has it under Needs you", (await textOf(page, ".session.needs_you")).includes("Needs you") && (await count(page, `.session.needs_you ${id("of-schedule")}`)) === 1);
  await shot(page, "5-session");
  await page.fill(id("composer"), "Say hello");
  await page.press(id("composer"), "Enter");
  await until("it goes on with the user", async () => (await count(page, id("schedule-strip"))) === 0);
  await page.click(id("rail-schedules"));
  await until("the schedule knows that you looked", async () => (await textOf(page, id("schedule-mark"))) === "You looked after it");

  // By hand
  await page.click(id("schedule-run"));
  await until("it can do that now", async () => (await textOf(page, id("schedule-mark"))) === "Has news");
  await until("the history has the run", async () => (await textOf(page, id("schedule-run-line"))).includes("You started it"));
  await shot(page, "6-news");

  // Pause
  await page.click(id("schedule-pause"));
  await until("it is paused", async () => (await one()).paused === "you");
  await until("the list says so", async () => (await textOf(page, id("schedule-mark"))) === "Paused" && (await textOf(page, `${id("schedule")} .issue-age`)) === "Not scheduled");
  await page.click(`${id("schedule-list")}[data-list="paused"]`);
  check("it is under Paused", (await count(page, id("schedule"))) === 1);
  await page.click(id("schedule"));
  await page.click(id("schedule-pause"));
  await until("it goes on", async () => (await one()).paused === null && (await one()).next !== null);
  await page.click(`${id("schedule-list")}[data-list="all"]`);
  await page.fill(id("schedule-search"), "nothing like this");
  check("the search finds nothing", (await textOf(page, id("schedule-none"))) === "No schedule here has these words.");
  await page.fill(id("schedule-search"), "acme");
  await page.click(id("schedule"));

  // The server goes away
  await mini.stop();
  await until("the buttons wait for the server", async () => page.locator(id("schedule-run")).isDisabled());
  check("the page shows what it said last", (await textOf(page, id("schedule-detail"))).includes("can't be reached now") && (await count(page, id("schedule"))) === 1);
  await shot(page, "7-away");
  hour(13);
  await mini.start();
  await until("it says what it missed", async () => (await textOf(page, detail("schedule-run-line"))).includes("off or asleep for 2 planned times"), 30_000);
  await shot(page, "8-missed");

  // A small window
  await page.setViewportSize({ width: 820, height: 620 });
  check("a small window shows one thing at a time", !(await page.locator(id("schedule-rows")).isVisible()) && await page.locator(id("schedule-detail")).evaluate((box) => box.scrollWidth <= box.clientWidth));
  await shot(page, "9-small");
  await page.setViewportSize({ width: 1440, height: 900 });

  // Delete
  await page.click(id("schedule-edit"));
  await page.click(id("schedule-remove"));
  check("it asks first", (await textOf(page, id("schedule-remove"))) === "Delete it and its history" && (await there()).length === 1);
  await page.click(id("schedule-remove"));
  await until("it is gone", async () => (await there()).length === 0);
  await until("also here", async () => (await count(page, id("schedule"))) === 0);
  await page.keyboard.press("Escape");
  await until("Escape closes the page", async () => (await count(page, id("schedules"))) === 0);
  check("the page had no error", errors.length === 0, errors);
} catch (error) {
  for (const window of app?.windows() ?? []) await shot(window, "0-error");
  check("no error", false, String(error));
} finally {
  await app?.close();
  await mini.stop();
  rmSync(folder, { recursive: true, force: true });
}
finish();
