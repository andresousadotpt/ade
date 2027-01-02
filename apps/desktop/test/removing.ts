// A computer that goes: one that is retired with its schedules, and a lost one that is off. Before that, the only one.
// Four servers on this computer, all real, with a pretend agent. No real agent is started. docs/removing.md.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/removing.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const named = (testId: string, name: string) => `${id(testId)}[data-name="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const git = (path: string, ...args: string[]) => execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "init.defaultBranch=main", ...args], { cwd: path, stdio: "pipe" });
type Scheduled = { id: string; name: string; paused: string | null; commands: { command: string }[]; setup: { text: string; permission: string } };
type Shared = { me: string; door: number; machines: { id: string; name: string; missing: number | null }[] };

const others = ["hetzner-1", "mac-mini", "homelab"].map((name) => new Other(name));
const [hetzner, mini, lab] = others as [Other, Other, Other];
const own = { ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") };
let app: ElectronApplication | undefined;
try {
  const make = (name: string) => {
    const path = project(name);
    git(path, "init", "-q");
    writeFileSync(join(path, "orders.ts"), `// ${name}\n`);
    git(path, "add", ".");
    git(path, "commit", "-qm", `Start ${name}`);
    return path;
  };
  const shop = make("work/acme-api");
  const alone = make("work/storefront");
  for (const other of others) {
    await other.start();
    const copy = join(project(`${other.name}-work`), "acme-api");
    git(shop, "clone", "-q", shop, copy);
    await other.ask("POST", "/sessions", { agent: "pretend", folder: copy, text: "Say hello" });
  }
  const errors: string[] = [];
  let page: Page;
  const open = async () => {
    ({ app, page } = await launch(own));
    page.on("pageerror", (error) => errors.push(String(error)));
    await page.click(id("rail-servers"));
    await page.click(id("servers-all"));
  };
  await open();
  page = page!;
  const shared = () => home<Shared>(page, "GET", "/shared");

  // The only one
  await page.locator(id("server")).waitFor();
  await home(page, "POST", "/sessions", { agent: "pretend", folder: shop, text: "Say hello" });
  check("without settings there is nothing to lose", (await count(page, id("one-server"))) === 0);
  const { me, door } = await shared();
  await home(page, "POST", "/shared/items", { item: "setting/edits", content: "setup" });
  await page.locator(id("one-server")).waitFor();
  check("one computer without a backup can lose its settings", (await textOf(page, id("one-server"))).includes("If you lose it, you lose your settings"));
  await shot(page, "1-one-server");
  await page.click(id("one-server-backup"));
  await until("a backup is on the page Shared settings", async () => (await page.locator(id("servers-shared")).getAttribute("aria-current")) !== null);
  await page.click(id("servers-all"));
  await page.click(id("one-server-add"));
  await page.locator(id("add-server")).waitFor();
  await page.keyboard.press("Escape");
  await page.click(id("one-server-not-now"));
  await until("a no is kept", async () => (await count(page, id("one-server"))) === 0);

  // A group of four, with schedules on two
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [`http://127.0.0.1:${door}`] } });
  for (const other of others) {
    const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
    await other.ask("POST", "/shared/join", { invitation, name: other.name, control: true });
    await page.locator(`${named("server", other.name)}[data-state="ready"]`).waitFor({ timeout: 30_000 });
  }
  const plan = async (other: Other, name: string, path: string, text: string, event = false) => {
    const { project: where } = await other.ask<{ project: object }>("POST", "/setups/about", { folder: path, apps: null });
    const setup = { name, server: null, project: where, agent: { id: "pretend", name: "Agent at home" }, options: {}, model: null, worktree: true, permission: "edits", text, apps: null, variables: [] };
    await other.ask("POST", "/schedules", { id: null, schedule: { name, setup, when: event ? { kind: "request" } : { kind: "hours", every: 2, minute: 0 }, zone: "Europe/Lisbon", missed: "skip", commands: event ? [] : [{ command: "pnpm test", names: [] }], minutes: 30, dayRuns: 12, dayMinutes: 120, ends: null } });
  };
  const keptKeys = (begins: string) => page.evaluate((start) => Object.keys(localStorage).filter((key) => key.startsWith(start)).length, begins);
  const planned = async (other: Other) => (await other.ask<{ schedules: Scheduled[] }>("GET", "/schedules")).schedules;
  await hetzner.ask("POST", "/sessions", { agent: "pretend", folder: alone, text: "Say hello" });
  await plan(hetzner, "New failures on main", join(folder, "hetzner-1-work", "acme-api"), "Look at the newest failures\nand say what is new");
  await plan(hetzner, "Look at storefront", alone, "Look at the shop", true);
  await plan(lab, "Click through checkout", join(folder, "homelab-work", "acme-api"), "Click through the checkout");
  await lab.ask("POST", "/variables", { variables: [{ name: "STAGING_KEY", value: ["made", "up", "key"].join("-"), kind: "secret", project: null, environment: "development" }] });
  await until("the app knows what runs on the one that gets lost", async () => page.evaluate(() => ["Click through checkout", "STAGING_KEY"].every((known) => Object.entries(localStorage).some(([key, text]) => key.startsWith("ade:last-known/") && text.includes(known)))));
  const keys = new Map((await shared()).machines.map(({ id, name }) => [name, id]));

  // Retire one
  const remove = async (name: string) => {
    await page.locator(named("server", name)).locator(id("server-menu")).click();
    await page.click(id("server-remove"));
  };
  await remove("hetzner-1");
  await page.locator(id("remove-next")).waitFor();
  check("nothing is chosen for the user", await page.locator(id("remove-next")).isDisabled());
  check("the settings are safe", (await textOf(page, id("remove-server"))).includes("Your settings are safe on 3 other computers"), await textOf(page, id("remove-server")));
  await page.check(id("remove-retire"));
  await shot(page, "2-what-happened");
  await page.click(id("remove-next"));
  const row = (name: string) => named("move-row", name);
  await until("it finds a server that has everything", async () => (await textOf(page, `${row("New failures on main")} ${id("move-to")}`)) === "mac-mini" || (await textOf(page, `${row("New failures on main")} ${id("move-to")}`)) === "homelab");
  await until("and says when none has", async () => (await textOf(page, `${row("Look at storefront")} ${id("move-gaps")}`)).startsWith("No other server has everything for it"));
  check("one that a request starts says what changes", (await textOf(page, row("Look at storefront"))).includes("There it has another address, and needs a new key") && !(await textOf(page, row("New failures on main"))).includes("another address"));
  const first = await textOf(page, row("New failures on main"));
  check("a row says all that a schedule may do", first.includes("Edits files in its copy without asking") && first.includes("Runs without asking: pnpm test") && first.includes("and say what is new") && first.includes("and 1 more line") && first.includes("Uses all apps of the project there") && first.includes("A run may take 30 minutes. At most 12 runs") && first.includes("There: Agent of "), first);
  await page.click(`${row("New failures on main")} ${id("move-to")}`);
  await page.click(named("move-choice", "mac-mini"));
  await shot(page, "3-move");
  await page.click(`${row("Look at storefront")} ${id("move-to")}`);
  await page.click(named("move-choice", "mac-mini"));
  await until("nothing moves to a server that lacks something", async () => (await page.locator(id("move-now")).isDisabled()) && (await textOf(page, `${row("Look at storefront")} ${id("move-gaps")}`)) !== "");
  await page.click(`${row("Look at storefront")} ${id("move-to")}`);
  await page.click(named("move-choice", "Don't move"));
  check("before the click, nothing has changed", (await planned(mini)).length === 0 && (await planned(hetzner)).every(({ paused }) => paused === null));
  await page.click(`${id("move-now")}:not([disabled])`);
  await page.locator(id("remove-server-sure")).waitFor();
  const moved = (await planned(mini))[0];
  check("it runs on the other server now, with all that it may do", moved?.name === "New failures on main" && moved.paused === null && moved.setup.permission === "edits" && moved.commands[0]?.command === "pnpm test", moved);
  check("and on the old one, none does", (await planned(hetzner)).every(({ paused }) => paused === "you"), await planned(hetzner));
  await shot(page, "4-retire");
  await page.click(id("remove-server-sure"));
  await until("it is gone", async () => (await count(page, named("server", "hetzner-1"))) === 0 && !(await shared()).machines.some(({ name }) => name === "hetzner-1"));
  check("and the app forgets what it knew of it", !(await page.evaluate(() => Object.entries(localStorage).filter(([key]) => key.startsWith("ade:last-known/")).join())).includes("storefront"));

  // Lose another one
  await lab.stop();
  await page.locator(`${named("server", "homelab")}[data-state="offline"], ${named("server", "homelab")}[data-state="reconnecting"]`).waitFor({ timeout: 30_000 });

  // What it hasn't heard of
  await home(page, "POST", "/shared/items", { item: "setting/edits", content: "never" });
  await home(page, "POST", "/shared/items", { item: `access/${keys.get("homelab")}/${keys.get("mac-mini")}`, content: { level: "none", projects: null } });
  await page.click(id("servers-shared"));
  const copy = named("copy", "homelab");
  await until("the page says that it uses old permissions", async () => (await textOf(page, copy)).includes("Still uses the old permissions for 1 link"));
  await shot(page, "5-behind");
  await page.click(`${copy} ${id("copy-changes")}`);
  await until("and shows each change", async () => {
    const all = await textOf(page, id("missing-rows"));
    return ["Editing files without asking", "What agents on mac-mini may do on homelab"].every((line) => all.includes(line));
  });
  await shot(page, "6-changes");
  await page.click(id("missing-changes-close"));
  await page.click(id("servers-all"));

  await remove("homelab");
  await page.check(id("remove-lost"));
  await page.click(id("remove-next"));
  await page.locator(id("cut-off-steps")).waitFor();
  const kinds = () => page.locator(id("cut-off-step")).evaluateAll((rows) => rows.map((row) => `${(row as HTMLElement).dataset["kind"]} ${(row as HTMLElement).dataset["done"]}`).join());
  check("the list has what was there", (await kinds()) === "trust false,agent false,variables false", await kinds());
  check("with the names", (await textOf(page, id("cut-off-steps"))).includes("It still knows STAGING_KEY"), await textOf(page, id("cut-off-steps")));
  check("its schedules wait until it is cut off", await page.locator(id("cut-off-schedules")).isDisabled());
  await page.click(`${id("cut-off-step")}[data-kind="agent"] ${id("cut-off-done")}`);
  await shot(page, "7-cut-off");
  await page.click(id("cut-off-later"));
  await until("the page says that it isn't done", async () => (await textOf(page, id("cut-off-open"))).includes("homelab is not cut off yet. 2 steps left, 1 schedule not moved"));
  check("closing the list cut nothing off", (await shared()).machines.some(({ name }) => name === "homelab"));

  // Go on after a restart
  await app!.close();
  await open();
  await page.locator(id("cut-off-continue")).waitFor();
  check("the list is there after a restart", (await textOf(page, id("cut-off-open"))).includes("2 steps left"), await textOf(page, id("cut-off-open")));
  await shot(page, "8-not-done");
  await page.click(id("cut-off-continue"));
  check("with what was ticked", (await kinds()) === "trust false,agent true,variables false", await kinds());
  await page.click(id("cut-off-trust"));
  await until("it is cut off", async () => (await kinds()).startsWith("trust true") && !(await shared()).machines.some(({ name }) => name === "homelab"));
  await until("and the last one hears of it", async () => !(await mini.ask<Shared>("GET", "/shared")).machines.some(({ id }) => id === keys.get("homelab")), 30_000);
  await shot(page, "9-cut-off");
  await page.click(`${id("cut-off-schedules")}:not([disabled])`);
  await until("its schedule can go to the last one", async () => (await textOf(page, `${row("Click through checkout")} ${id("move-to")}`)) === "mac-mini" && !(await page.locator(id("move-now")).isDisabled()));
  const lost = await textOf(page, id("move-schedules"));
  check("it says that no rights come along", lost.includes("No rights come along") && lost.includes("no apps") && !lost.includes("Uses all apps") && lost.includes("it may run these, too") && !lost.includes("pnpm test"), lost);
  await shot(page, "10-move-lost");
  await page.click(id("move-now"));
  await page.locator(id("cut-off-later")).waitFor();
  const safe = (await planned(mini)).find(({ name }) => name === "Click through checkout");
  check("it runs there now, and asks for everything", safe?.setup.permission === "ask" && safe.commands.length === 0 && safe.setup.text === "Click through the checkout", safe);
  await page.click(`${id("cut-off-step")}[data-kind="variables"] ${id("cut-off-done")}`);
  await page.click(id("cut-off-finish"));
  await until("nothing of it is left", async () => (await count(page, id("cut-off-open"))) === 0 && (await keptKeys("ade:cut-off/")) === 0);
  check("and nothing of it is known any more", (await keptKeys("ade:last-known/")) === 1);
  check("no errors on the page", errors.length === 0, errors);
} catch (error) {
  check("the run reached its end", false, error instanceof Error ? error.stack : error);
  const [page] = app?.windows() ?? [];
  if (page) await shot(page, "removing-failed").catch(() => {});
} finally {
  await app?.close().catch(() => {});
  for (const other of others) {
    other.network?.close();
    await other.stop();
  }
  rmSync(folder, { recursive: true, force: true });
}
finish();
