// Agents on one server that use another one: the map, a yes, a stop, and a link that is taken away. Three servers on this
// computer, all of them real, with a pretend agent.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/links.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { existsSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const named = (testId: string, name: string) => `${id(testId)}[data-name="${name}"]`;
const tabOf = (tab: string) => `${id("server-tab")}[data-tab="${tab}"]`;
const linkOf = (testId: string, from: string, to: string) => `${id(testId)}[data-link="${from} to ${to}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const git = (path: string, ...args: string[]) => execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "init.defaultBranch=main", ...args], { cwd: path, stdio: "pipe" });
type Links = { links: { from: string; level: string; projects: { name: string }[] | null; commands: { command: string }[] }[]; projects: { id: string; name: string }[] };
const run = (command: string) => `tool run_on_server ${JSON.stringify({ server: "mac-mini", shell_command: command })}`;

const hetzner = new Other("hetzner-1");
const mini = new Other("mac-mini");
let app: ElectronApplication | undefined;
try {
  // The same project on all three.
  const first = project("home-work/storefront");
  git(first, "init", "-q");
  writeFileSync(join(first, "total.txt"), "22.50\n");
  git(first, "add", ".");
  git(first, "commit", "-qm", "Show the total");
  const copies = [hetzner, mini].map((other) => join(project(`${other.name}-work`), "storefront"));
  for (const copy of copies) git(first, "clone", "-q", first, copy);
  writeFileSync(join(copies[0]!, "total.txt"), "23.00\n");
  writeFileSync(join(copies[0]!, ".env"), "KEY=made-up\n");

  await Promise.all([hetzner.start(), mini.start()]);
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") }));
  const here = await page.evaluate(() => (navigator.userAgent.includes("Mac") ? "This Mac" : "This computer"));
  await hetzner.ask("POST", "/sessions", { agent: "pretend", folder: copies[0], text: "Fix the total" });
  for (const [server, path] of [[mini, copies[1]], [undefined, first]] as const) {
    const body = { agent: "pretend", folder: path, text: "Say hello" };
    if (server) await server.ask("POST", "/sessions", body);
    else await home(page, "POST", "/sessions", body);
  }
  const { me, door } = await home<{ me: string; door: number }>(page, "GET", "/shared");
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [`http://127.0.0.1:${door}`] } });
  for (const other of [hetzner, mini]) {
    const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
    await other.ask("POST", "/shared/join", { invitation, name: other.name, control: true });
  }
  const openMap = async () => {
    if ((await count(page, id("servers"))) === 0) await page.click(id("rail-servers"));
    await page.click(id("servers-map"));
    await page.locator(id("map-page")).waitFor();
  };

  // The map
  await openMap();
  await until("all three are ready on the map", async () => (await count(page, `${id("map-card")}[data-state="ready"]`)) === 3, 30_000);
  check("no agent may use another server yet", (await count(page, id("map-link"))) === 0);
  await page.click(`label:has(${id("links-list")})`);
  await until("the list says so, too", async () => (await textOf(page, ".map-list")).includes("There are no links"));
  await page.click(`label:has(${id("links-map")})`);

  // A new link, with the pointer
  const middleOf = async (selector: string) => {
    const box = (await page.locator(selector).boundingBox())!;
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  };
  const drag = async (from: string, to: string, drop = true) => {
    const [a, b] = [await middleOf(named("map-plus", from)), await middleOf(named("map-card", to))];
    await page.mouse.move(a.x, a.y);
    await page.mouse.down();
    await page.mouse.move((a.x + b.x) / 2, (a.y + b.y) / 2);
    await page.mouse.move(b.x, b.y);
    if (drop) await page.mouse.up();
  };
  await drag("hetzner-1", here, false);
  await page.locator(`${named("map-card", here)}[data-over]`).waitFor();
  await shot(page, "1-drag");
  await page.keyboard.press("Escape");
  await page.mouse.up();
  check("Escape ends a drag", (await count(page, id("link-panel"))) === 0);
  await drag("hetzner-1", here);
  await page.locator(id("link-panel")).waitFor();
  check("without a rule there is nothing to add", await page.locator(id("link-save")).isDisabled());
  await page.click(id("link-read"));
  await page.keyboard.press("ArrowDown");
  check("the arrow keys only go through the rules", (await page.locator(id("link-ask")).isChecked()) && (await home<Links>(page, "GET", "/links")).links.length === 0);
  await page.click(id("link-projects-change"));
  await page.click(id("link-only"));
  check("it needs a project then", await page.locator(id("link-save")).isDisabled());
  await page.click(named("link-project", "storefront"));
  await page.click(id("link-save"));
  await until("the link is on the map", async () => (await textOf(page, linkOf("map-link", "hetzner-1", here))) === "Asks you first");
  const [own] = (await home<Links>(page, "GET", "/links")).links;
  check("and counts on this computer", own?.from === hetzner.me && own.level === "ask" && own.projects?.[0]?.name === "storefront", own);
  await until("its panel is open", async () => (await textOf(page, `${id("link-panel")} h2`)) === `hetzner-1 to ${here}`);
  check("it says who enforces it", (await textOf(page, id("link-panel"))).includes(`${here} enforces this rule. hetzner-1 can't allow itself more.`));

  // Another one, with the keyboard
  await page.click(id("link-close"));
  await page.focus(named("map-plus", "hetzner-1"));
  await page.keyboard.press("Enter");
  await page.click(id("link-to"));
  await page.click(named("link-to-choice", "mac-mini"));
  await page.click(id("link-full"));
  check("full access is called what it is", (await textOf(page, id("link-warning"))).includes("As good as a login on mac-mini"));
  await page.click(id("link-auto"));
  await page.click(id("link-save"));
  await until("the second link is on the map", async () => (await textOf(page, linkOf("map-link", "hetzner-1", "mac-mini"))) === "Automatic");
  await until("the list of pages counts them", async () => (await textOf(page, id("servers-map"))).includes("2 links"));
  check("the card counts the ways out", (await textOf(page, named("map-card", "hetzner-1"))).includes("2 links out"), await textOf(page, named("map-card", "hetzner-1")));
  await shot(page, "2-map");
  await page.fill(id("map-find"), "mini");
  check("the search dims the others", (await count(page, `${id("map-card")}[data-dim]`)) === 2);
  await page.fill(id("map-find"), "");
  await page.click(`label:has(${id("links-list")})`);
  check("the list has both", (await count(page, id("link-row"))) === 2);
  await shot(page, "3-list");
  await page.click(`label:has(${id("links-map")})`);

  // A command that waits for a yes
  const say = async (text: string) => {
    await page.fill(id("composer"), text);
    await page.press(id("composer"), "Enter");
  };
  const open = async (title: string) => {
    if ((await count(page, ".sessions")) === 0) await page.click(id("rail-sessions"));
    await page.locator(".session", { has: page.locator(`.title:text-is("${title}")`) }).first().click();
    await page.locator(`.chat h1:text-is("${title}")`).waitFor();
  };
  const card = (state: string) => page.locator(`${id("away-card")}[data-state="${state}"]`).last();
  await open("Fix the total");
  await until("the first turn is over", async () => (await hetzner.sessions())[0]?.status === "done");
  await say(run("cat total.txt && echo made > build.txt"));
  await page.locator(`${id("away-card")}[data-stage="waits"]`).waitFor();
  check("the card says where it waits", (await card("running").textContent())!.includes("Waits for your yes on mac-mini"), await card("running").textContent());
  check("and which files stayed", (await card("running").textContent())!.includes("Stayed here: .env"), await card("running").textContent());
  await shot(page, "4-waits-there");
  await page.click(id("away-open"));
  await page.locator(id("command-card")).waitFor();
  check("nobody can write in this session", (await count(page, id("composer"))) === 0 && (await textOf(page, id("linked"))).includes("Agents on hetzner-1 work here, for the session Fix the total"), await textOf(page, id("linked")));
  const asks = await textOf(page, id("command-card"));
  check("the card says who asks, and what a yes means", asks.includes("Let hetzner-1 run this here?") && asks.includes("everything that you can do on this server") && asks.includes("runs again without asking"), asks);
  check("it has one yes", (await count(page, id("command-session"))) === 0 && (await textOf(page, id("command-once"))) === "Allow from now on");
  await shot(page, "5-yes");
  await until("the buttons count", async () => (await page.locator(`${id("command-once")}:not([aria-disabled="true"]):not([disabled])`).count()) === 1);
  await page.click(id("command-once"));
  await until("it ran there", async () => (await textOf(page, `.variable-line[data-state="done"]`)).includes("exit 0"));
  await shot(page, "6-ran-there");
  await open("Fix the total");
  await card("done").waitFor();
  check("the chat has the result", (await card("done").textContent())!.includes("Ran on mac-mini"), await card("done").textContent());
  check("with the files that were not committed", (await card("done").textContent())!.includes("1 file not committed yet"));
  await card("done").locator(id("away-output")).click();
  await until("and its output", async () => (await textOf(page, id("command-output"))).endsWith("\n23.00"));
  await shot(page, "7-ran");
  check("nothing ran on the first server", !existsSync(join(copies[0]!, "build.txt")) && !existsSync(join(copies[1]!, "build.txt")));

  // The same one again, one that fails, and a stop
  const ended = async (count: number) => until(`command ${count} has ended`, async () => (await page.locator(`${id("away-card")}:not([data-state="running"])`).count()) === count && (await hetzner.sessions())[0]?.status === "done");
  await say(run("cat total.txt && echo made > build.txt"));
  await ended(2);
  check("the same command needed no other yes", (await card("done").count()) === 1 && (await mini.sessions()).every(({ status }) => status !== "needs_you"));
  await openMap();
  await page.click(linkOf("map-link", "hetzner-1", "mac-mini"));
  await until("the panel has the command", async () => (await textOf(page, id("link-commands"))).includes("cat total.txt"));
  check("and when it was used", (await textOf(page, id("link-panel"))).includes("Last usedunder 1 min ago"), await textOf(page, id("link-panel")));
  await shot(page, "8-commands");
  await page.click(`${id("link-commands")} button`);
  await until("it can be taken back", async () => (await mini.ask<Links>("GET", "/links")).links[0]?.commands.length === 0 && (await count(page, id("link-commands"))) === 0);

  // Full access, and the link goes away in the middle of a task.
  await page.click(id("link-full"));
  await page.click(id("link-save"));
  await until("full access counts", async () => (await mini.ask<Links>("GET", "/links")).links[0]?.level === "full" && (await textOf(page, id("link-said"))) === "Saved. It counts now");
  await open("Fix the total");
  await say(run("echo wrong; exit 3"));
  await ended(3);
  check("a command that fails looks like one", (await card("done").textContent())!.includes("with an error") && (await card("done").textContent())!.includes("exit 3"), await card("done").textContent());
  await say(run("sleep 300"));
  await page.locator(`${id("away-card")}[data-state="running"][data-stage="runs"]`).waitFor();
  await shot(page, "9-runs");
  await card("running").locator(id("away-stop")).click();
  await ended(4);
  check("Stop ends it", (await card("cancelled").count()) === 1);
  await until("also there", async () => (await mini.sessions()).every(({ status }) => status === "done"));
  await say(run("sleep 300"));
  await page.locator(`${id("away-card")}[data-state="running"][data-stage="runs"]`).waitFor();
  await openMap();
  await page.click(linkOf("map-link", "hetzner-1", "mac-mini"));
  await page.click(id("link-remove"));
  await page.click(id("link-remove-sure"));
  await until("the link is gone", async () => (await count(page, linkOf("map-link", "hetzner-1", "mac-mini"))) === 0 && (await count(page, id("link-panel"))) === 0);
  await open("Fix the total");
  await ended(5);
  await card("problem").waitFor();
  check("the task ended with it, and says so", (await card("problem").textContent())!.includes("mac-mini"), await card("problem").textContent());
  await shot(page, "10-link-gone");

  // More access that the other server wants for itself, first with a name of its own for a project
  const wants = (level: string, projects: unknown) => hetzner.ask("POST", "/shared/items", { item: `access/${me}/${hetzner.me}`, content: { level, projects } });
  const [real] = (await home<Links>(page, "GET", "/links")).projects;
  await wants("edit", [{ id: real!.id, name: "harmless" }]);
  await openMap();
  await page.click(linkOf("map-link", "hetzner-1", here));
  await page.locator(id("link-yes")).waitFor();
  const small = await textOf(page, id("link-yes"));
  check("the question has the name that the project has here", small.includes(`${real!.name} only`) && !small.includes("harmless"), small);
  // The question changes, and a click comes at the same place a moment after that.
  const box = (await page.locator(id("link-yes-sure")).boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  const changed = page.waitForFunction(() => document.querySelector('[data-testid="link-yes"]')?.textContent?.includes("Full access, all projects"));
  await wants("full", null);
  await changed;
  await page.mouse.down();
  await page.mouse.up();
  await page.locator(`${id("link-yes-sure")}:not([aria-disabled])`).waitFor();
  check("a click in the moment of a change does nothing: it waits, and the old rule counts", (await home<Links>(page, "GET", "/links")).links[0]?.level === "ask" && (await textOf(page, id("link-yes"))).includes("This change was made on hetzner-1"), await textOf(page, id("link-yes")));
  await shot(page, "11-waits");
  await page.click(named("servers-one", here));
  await page.locator(`${id("server-page")} ${id("link-yes")}`).waitFor();
  // A click counts only when the question has stood still, so not right after the page scrolled to it.
  await page.locator(id("link-yes-no")).scrollIntoViewIfNeeded();
  await page.click(`${id("link-yes-no")}:not([aria-disabled])`);
  await page.click(tabOf("settings"));
  await until("a no is kept", async () => (await count(page, id("link-yes"))) === 0 && (await count(page, named("server-visitor", "hetzner-1"))) === 1);
  check("and nothing changed", (await home<Links>(page, "GET", "/links")).links[0]?.level === "ask");

  // Two questions. The upper one goes away in the moment of a click, and the other one takes its place.
  const [upper, lower] = [hetzner.me, mini.me].sort((a, b) => a.localeCompare(b)) as [string, string];
  const now = (from: string) => home<Links>(page, "GET", "/links").then(({ links }) => links.find((link) => link.from === from)?.level ?? "none");
  const before = await now(lower);
  const question = (from: string, level: string) => hetzner.ask("POST", "/shared/items", { item: `access/${me}/${from}`, content: { level, projects: null } });
  await question(upper, "edit");
  await question(lower, "full");
  await until("two questions", async () => (await count(page, id("link-yes"))) === 2);
  await page.waitForFunction(() => !document.querySelector('[data-testid="link-yes-sure"][aria-disabled]'));
  const place = (await page.locator(id("link-yes-sure")).first().boundingBox())!;
  await page.mouse.move(place.x + place.width / 2, place.y + place.height / 2);
  const moved = page.waitForFunction(() => document.querySelectorAll('[data-testid="link-yes"]').length === 1);
  await question(upper, "none");
  await moved;
  await page.mouse.down();
  await page.mouse.up();
  await page.locator(`${id("link-yes-sure")}:not([aria-disabled])`).waitFor();
  check("a click on a question that just moved here does nothing", (await now(lower)) === before && (await count(page, id("link-yes"))) === 1, await now(lower));
  await question(lower, "none");
  await until("no question", async () => (await count(page, id("link-yes"))) === 0);

  // A server that is away
  await mini.stop();
  await openMap();
  await until("mac-mini is away on the map", async () => (await count(page, `${named("map-card", "mac-mini")}:not([data-state="ready"])`)) === 1, 30_000);
  await page.click(id("link-add"));
  await page.click(id("link-from"));
  await page.click(named("link-from-choice", "hetzner-1"));
  await page.click(id("link-to"));
  await page.click(named("link-to-choice", "mac-mini"));
  await page.click(id("link-ask"));
  await page.click(id("link-save"));
  await until("a link to it is written down", async () => (await count(page, linkOf("map-link", "hetzner-1", "mac-mini"))) === 1);
  check("the panel says that it can't be asked", (await textOf(page, id("link-panel"))).includes("mac-mini can't be asked now"), await textOf(page, id("link-panel")));
  await shot(page, "12-away");
  await page.setViewportSize({ width: 820, height: 620 });
  await page.click(id("link-close"));
  await page.click(id("map-fit"));
  check("a small window fits the map", await page.locator(".map-view").evaluate((view) => view.scrollWidth <= view.clientWidth));
  await shot(page, "13-small");
} catch (error) {
  check("no error", false, String(error));
} finally {
  await app?.close();
  await Promise.all([hetzner.stop(), mini.stop()]);
  rmSync(folder, { recursive: true, force: true });
}
finish();
