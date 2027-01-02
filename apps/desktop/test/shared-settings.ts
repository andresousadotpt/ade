// The settings that all servers share, the ones that a computer can sync, and the clean-up of settled sessions. Two
// servers on this computer, both real, with a pretend agent. No real agent is started.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/shared-settings.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { existsSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, proxy, shot, typeFolder, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const setting = (name: string) => `${id("setting")}[data-setting="${name}"]`;
type Item = { item: string; content: unknown; others: { content: unknown }[] };
type Session = { id: string; title: string; status: string; folder: string; permission?: string; settled: boolean };

const mini = new Other("mac-mini");
let app: ElectronApplication | undefined;
let network: Awaited<ReturnType<typeof proxy>> | undefined;
try {
  const shop = project("acme-api");
  const git = (...args: string[]) => execFileSync("git", ["-C", shop, "-c", "user.name=Example", "-c", "user.email=person@example.com", "-c", "commit.gpgsign=false", ...args], { stdio: "pipe" }).toString();
  git("init", "--initial-branch", "main");
  writeFileSync(join(shop, "orders.ts"), "export const orders = [];\n");
  git("add", ".");
  git("commit", "--message", "Start");

  await mini.start();
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Pretend agent") }));
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  // What goes to this computer passes a network that can be late.
  const { me, door } = await home<{ me: string; door: number }>(page, "GET", "/shared");
  network = await proxy(door);
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [network.url] } });
  const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
  await mini.ask("POST", "/shared/join", { invitation, name: mini.name, control: true });
  const itemAt = async (from: Promise<{ items?: Item[] }>, name: string) => (await from).items?.find(({ item }) => item === `setting/${name}`);
  const here = (name: string) => itemAt(home<{ items?: Item[] }>(page, "GET", "/shared"), name);
  const there = (name: string) => itemAt(mini.ask<{ items?: Item[] }>("GET", "/shared"), name);
  const write = (name: string, content: unknown) => mini.ask("POST", "/shared/items", { item: `setting/${name}`, content });
  const arrives = (name: string, content: unknown) => until(`${name} is ${JSON.stringify(content)} on the other server`, async () => isDeepStrictEqual((await there(name))?.content ?? null, content), 30_000);
  const sessions = async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions;
  const make = async (text: string, worktree = true) => {
    const { session } = await home<{ session: Session }>(page, "POST", "/sessions", { agent: "pretend", folder: shop, text, worktree });
    await until(`"${text}" is done`, async () => (await sessions()).find((one) => one.id === session.id)?.status === "done", 20_000);
    return (await sessions()).find((one) => one.id === session.id)!;
  };
  const openSettings = async (name: string) => {
    if ((await count(page, id("settings"))) === 0) await page.click(id("rail-settings"));
    await page.click(id(`settings-${name}`));
  };
  const old = await make("hello old chat");
  const dirty = await make("hello with work left");
  writeFileSync(join(dirty.folder, "draft.txt"), "not committed\n");

  // How sessions begin
  await openSettings("agents");
  await until("the agent of both servers has one row", async () => (await textOf(page, setting("begin-pretend"))).includes("What the agent itself takes") && (await textOf(page, setting("begin-pretend"))).includes("mac-mini"), 30_000);
  await page.click(id("begin-pretend"));
  await page.click(`${id("model-choice")}[data-value="large"]`);
  await arrives("agents/pretend", { options: { model: "large" } });
  await until("the row says so", async () => (await textOf(page, setting("begin-pretend"))).includes("Your choice"));
  await shot(page, "1-agents");
  await page.click(id("rail-sessions"));
  await page.click(id("new-session"));
  await until("the form begins with it", async () => (await textOf(page, `${id("new-session-agent")} .cut`)).startsWith("Large"));
  await typeFolder(page, shop);
  await page.fill(id("new-session-text"), "hello large");
  await page.locator(`${id("new-session-start")}:not([disabled])`).click();
  await page.locator(id("composer")).waitFor();
  await until("and so does the session", async () => (await textOf(page, `${id("model")} .cut`)).startsWith("Large"));
  await openSettings("agents");
  await page.click(id("begin-reset"));
  await arrives("agents/pretend", null);

  // No edit without asking
  const setup = { name: "Fix it", server: null, project: { name: "acme-api", path: shop, machine: me, roots: [], inside: "" }, agent: { id: "pretend", name: "Pretend agent" }, options: {}, model: null, worktree: true, permission: "edits", text: "hello setup", apps: null, variables: [] };
  const { id: saved } = await home<{ id: string }>(page, "POST", "/setups", { id: null, setup });
  await page.click(id("edits-toggle"));
  await arrives("edits", "never");
  await until("the page says it", async () => (await textOf(page, setting("edits"))).includes("Never"));
  await page.click(id("rail-sessions"));
  await page.click(id("new-session"));
  await page.click(id("setups"));
  await page.click(`${id("setup-choice")}[data-name="Fix it"]`);
  await until("a setup that edits says that it asks now", async () => (await textOf(page, id("always-asks"))).includes("asks before each edit") && (await count(page, id("permission"))) === 0);
  await page.locator(`${id("new-session-start")}:not([disabled])`).click();
  await until("and its session asks", async () => (await sessions()).find(({ title }) => title === "hello setup")?.permission === "ask");
  await openSettings("agents");
  await page.click(id("edits-toggle"));
  await arrives("edits", null);

  // After a restart
  await page.click(id("after-restart-toggle"));
  await arrives("after-restart", "wait");
  await until("the page says that agents wait", async () => (await textOf(page, setting("after-restart"))).includes("Off"));
  await shot(page, "2-after-restart");
  await page.click(id("after-restart-toggle"));
  await arrives("after-restart", null);

  // Projects
  await openSettings("projects");
  await page.click(`${id("project")}[data-name="acme-api"] ${id("colour-change")}`);
  const before = await page.locator(`${id("project")}[data-name="acme-api"] .badge`).getAttribute("class");
  const colour = before === "badge colour-3" ? 5 : 3;
  await page.click(`${id("colour-choice")}[data-value="${colour}"]`);
  await until("the dialog closes when it is saved", async () => (await count(page, id("colour"))) === 0);
  await arrives("project-colours", { "acme-api": colour });
  await until("the page has the new colour", async () => (await page.locator(`${id("project")}[data-name="acme-api"] .badge`).getAttribute("class")) === `badge colour-${colour}`);
  await shot(page, "2-projects");
  await write("project-colours", { "acme-api": 7 });
  await page.click(id("rail-sessions"));
  await page.locator(id("settings")).waitFor({ state: "detached" });
  await until("a change on the other server colours the list here", async () => (await page.locator(".session .badge.colour-7").count()) === 4, 30_000);

  // Limits
  await openSettings("limits");
  await until("each server says what it used", async () => (await count(page, id("used"))) === 2 && (await page.locator(id("used")).allTextContents()).every((text) => text.includes("of work in 24 hours")));
  await page.click(id("limit-hours-change"));
  await page.fill(id("limit-value"), "0");
  await page.click(id("limit-save"));
  check("a limit of nothing is explained", (await textOf(page, id("limit-problem"))).includes("1 to 1,000"), await textOf(page, id("limit-problem")));
  await page.fill(id("limit-value"), "8");
  await page.click(id("limit-save"));
  await arrives("limits", { hours: 8, cost: null });
  await page.click(id("limit-cost-change"));
  await page.fill(id("limit-value"), "20");
  check("it proposes a currency", (await page.inputValue(id("limit-currency"))) === "USD");
  await shot(page, "3-limit");
  await page.click(id("limit-save"));
  await arrives("limits", { hours: 8, cost: { amount: 20, currency: "USD" } });
  await until("the page has both", async () => (await textOf(page, setting("limit-hours"))).includes("8 hours") && (await textOf(page, setting("limit-cost"))).includes("$20"));
  await shot(page, "4-limits");

  // Syncing what belongs to one computer
  await write("app/text-size", "small");
  await until("the other value is here", async () => (await here("app/text-size"))?.content === "small", 30_000);
  await openSettings("computer");
  check("nothing is synced before the user says so", (await textOf(page, setting("sync"))).includes("0 of 6 synced") && (await page.evaluate(() => localStorage.getItem("ade:text-size"))) === null);
  await shot(page, "5-this-computer");
  await page.click(id("sync-choose"));
  const one = (name: string) => `${id("sync-one")}[data-name="${name}"]`;
  await until("both values are there before", async () => (await textOf(page, `${id("sync-rows")} li`)).includes("Normal here. Turning it on takes Small, which mac-mini set"));
  await page.check(one("notifications"));
  await shot(page, "6-sync");
  await page.click(id("sync-done"));
  await arrives("app/notifications", true);
  await openSettings("notifications");
  await page.click(id("notifications-toggle"));
  await arrives("app/notifications", false);
  await write("app/notifications", true);
  await until("a change on the other one comes here", async () => (await textOf(page, setting("notifications"))).includes("On"), 30_000);
  await page.click(id("rail-servers"));
  await page.click(id("servers-shared"));
  await until("the page Shared settings counts them too", async () => (await textOf(page, setting("kept-here"))).includes("1 of 6 synced"));

  // Two changes at the same time
  network.late(3_000);
  mini.network.late(3_000);
  await Promise.all([
    home(page, "POST", "/setups", { id: saved, setup: { ...setup, text: "hello from here" } }),
    mini.ask("POST", "/setups", { id: saved, setup: { ...setup, text: "hello from there", permission: "ask" } }),
  ]);
  network.late(0);
  mini.network.late(0);
  await page.locator(id("clash")).waitFor({ timeout: 30_000 });
  check("it names both", /^Setup Fix itChanged in two places\. Using .+'s version from .+, and .+'s from .+ is keptCheck this/.test(await textOf(page, id("clash"))), await textOf(page, id("clash")));
  await shot(page, "7-clash");
  await page.click(id("clash-compare"));
  const different = await page.locator('[data-testid="compare-table"] tr[data-same="false"] th').allTextContents();
  check("the dialog says what is different", different.sort().join() === "Edits without asking,Text", different);
  await shot(page, "8-compare");
  const wanted = (await textOf(page, '[data-testid="compare-table"] thead th:nth-child(3)')).startsWith("mac-mini") ? "hello from there" : "hello from here";
  await page.click(id("compare-kept"));
  await until("the other one counts now, and the line is gone", async () => (await count(page, id("clash"))) === 0 && (await mini.ask<{ setups: { text: string }[] }>("GET", "/setups")).setups[0]?.text === wanted, 30_000);

  // The search finds servers
  await page.click(id("rail-settings"));
  await page.fill(id("settings-search"), "mac-mini");
  await until("the search finds a server", async () => (await count(page, setting(`server-${mini.me}`))) === 1);
  await shot(page, "9-search");
  await page.fill(id("settings-search"), "api key");
  await until("and the variables", async () => (await count(page, setting("environment"))) === 1);
  await page.click(id("found-open"));
  await until("the button opens them", async () => (await textOf(page, `${id("settings-page")} h1`)) === "Environment");

  // Cleaning up
  for (const { id } of [old, dirty]) await home(page, "POST", `/sessions/${id}/settle`, { settled: true });
  await page.click(id("rail-sessions"));
  await page.click(id("group-settled"));
  await until("both are in the list of the settled ones", async () => (await count(page, id(`session-${old.id}`))) === 1);
  await openSettings("computer");
  await until("the page counts settled sessions", async () => (await textOf(page, setting("data"))).includes("2 settled sessions"));
  await page.click(id("cleanup"));
  await until("none of them is a month old", async () => (await textOf(page, id("cleanup-none"))).includes("No settled session is that old"));
  check("the safe button has the focus", (await page.evaluate(() => (document.activeElement as HTMLElement).dataset.testid)) === "cleanup-keep");
  await page.locator("label", { has: page.locator(id("cleanup-0")) }).click();
  await page.locator(id("cleanup-go")).waitFor();
  const goes = await textOf(page, id("cleanup-go"));
  check("it says what goes", goes.includes("1 session and 1 separate copy will be deleted") && goes.includes("hello old chat") && !goes.includes("work left"), goes);
  check("and what stays, with the reason", (await textOf(page, id("cleanup-stay"))).includes("hello with work left: 1 file in its copy is not committed"), await textOf(page, id("cleanup-stay")));
  await shot(page, "10-clean-up");
  await page.click(id("cleanup-sure"));
  await until("it is gone, with its copy", async () => (await count(page, id("cleanup-dialog"))) === 0 && !existsSync(old.folder));
  check("the page says it", (await textOf(page, id("cleaned"))) === "Deleted 1 session.", await textOf(page, id("cleaned")));
  const left = (await sessions()).map(({ id }) => id);
  check("nothing else is", !left.includes(old.id) && left.includes(dirty.id) && existsSync(join(dirty.folder, "draft.txt")));
  await page.click(id("rail-sessions"));
  await until("the list forgets it", async () => (await count(page, id(`session-${old.id}`))) === 0);
  await until("and this computer, too", () => page.evaluate(async (id) => {
    const db = await new Promise<IDBDatabase>((done, failed) => { const open = indexedDB.open("ade-cache"); open.onsuccess = () => done(open.result); open.onerror = () => failed(open.error!); });
    const text = await Promise.all([...db.objectStoreNames].map((name) => new Promise<string>((done) => { const all = db.transaction(name).objectStore(name).getAll(); all.onsuccess = () => done(JSON.stringify(all.result)); })));
    db.close();
    return !text.join().includes(id);
  }, old.id));
  check("the page had no error", errors.length === 0, errors);
} catch (error) {
  check("the run reached its end", false, String(error));
  const [page] = app?.windows() ?? [];
  if (page) await shot(page, "shared-settings-failed").catch(() => {});
} finally {
  await app?.close().catch(() => {});
  network?.close();
  mini.network?.close();
  await mini.stop();
  rmSync(folder, { recursive: true, force: true });
}
finish();
