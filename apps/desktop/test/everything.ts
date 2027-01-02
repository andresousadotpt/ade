// One field for sessions, what was said in them, pages, settings and commands, over two servers with pretend agents.
// docs/find.md is the contract.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/everything.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { rmSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
type Session = { id: string; title: string; status: string; settled: boolean };
const field = id("everything-field");
const items = id("everything-item");

let app: ElectronApplication | undefined;
const others: Other[] = [];
try {
  const acme = project("work/acme-api");
  const git = (...args: string[]) => execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "init.defaultBranch=main", ...args], { cwd: acme, stdio: "pipe" });
  git("init", "-q");
  git("commit", "-q", "--allow-empty", "-m", "Begin");
  const storefront = project("work/storefront");
  const mini = await new Other("mac-mini").start();
  others.push(mini);
  await mini.ask("POST", "/sessions", { agent: "pretend", folder: project("mini/storefront"), text: "Tidy up the product page, its images are slow" });

  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") }));
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  const start = async (text: string, where: string) => {
    const { session } = await home<{ session: Session }>(page, "POST", "/sessions", { agent: "pretend", folder: where, text });
    await until(`"${text}" ends or asks`, async () => (await sessions()).find((one) => one.id === session.id)?.status !== "running");
    return session.id;
  };
  const sessions = async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions;
  const open = async () => {
    await page.keyboard.press("Control+k");
    await page.locator(field).waitFor();
  };
  const closed = () => until("the field is gone", async () => (await page.locator(id("everything")).count()) === 0);
  const lines = (group?: string) => page.locator(group ? `${items}[data-group="${group}"]` : items).evaluateAll((all) => all.map((line) => (line as HTMLElement).dataset.name));
  const groups = () => page.locator(`${id("everything")} h2`).allTextContents();
  const chosen = async () => page.locator(`${items}[aria-selected="true"]`).evaluateAll((all) => all.map((line) => (line as HTMLElement).dataset.name).join());
  const title = () => page.locator(".chat .panel-header h1").textContent();
  const note = () => page.locator(id("everything-note")).textContent();

  const invoices = await start("Move invoices to the new API", acme);
  await start("Cut CI time in half", storefront);
  const login = await start("Fix login redirect loop", acme);
  await page.click(id(`session-${login}`));
  await until("the chat is there", async () => (await title()) === "Fix login redirect loop" && (await page.locator(".session[aria-current] .status").textContent()) === "Done");

  // Nothing typed
  await page.focus(id("composer"));
  await page.keyboard.type("half a messa");
  await open();
  check("it begins with the last sessions, without the open one", JSON.stringify(await lines("sessions")) === JSON.stringify(["Cut CI time in half", "Move invoices to the new API"]), await lines("sessions"));
  check("then come the commands", JSON.stringify(await groups()) === '["Last sessions","Commands"]', await groups());
  const commands = await lines("commands");
  check("only those that work now", commands.includes("Settle this session") && commands.includes("Copy folder path") && !commands.includes("Stop this session") && !commands.includes("Next session that needs you"), commands);
  check("a line shows its key", (await page.locator(`${items}[data-name="New session"] .everything-side`).textContent()) === "Ctrl+N");
  await shot(page, "1-nothing-typed");
  await page.keyboard.press("Enter");
  await until("Enter opens the session of before", async () => (await title()) === "Cut CI time in half");
  await closed();
  check("the cursor is in its message box", await page.evaluate(() => (document.activeElement as HTMLElement).dataset.testid === "composer"));

  // Opening and closing
  await open();
  await page.keyboard.press("Control+k");
  await closed();
  await open();
  await page.keyboard.press("Escape");
  await closed();
  check("the cursor is back", await page.evaluate(() => (document.activeElement as HTMLElement).dataset.testid === "composer"));
  await open();
  await page.mouse.click(5, 700);
  await closed();

  // Sessions and the arrow keys
  await open();
  await page.keyboard.type("acme");
  await until("sessions are found by their project", async () => (await lines("sessions")).length === 2);
  check("a name that starts with it is first", (await groups())[0] === "Projects" && (await chosen()) === "acme-api", await groups());
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  const all = await lines();
  check("the arrow keys go through the groups", (await chosen()) === all[2] && (await page.locator(items).nth(2).getAttribute("aria-selected")) === "true", await chosen());
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowUp");
  check("from the first to the last", (await chosen()) === all.at(-1), [await chosen(), all]);
  await page.fill(field, "invoic new");
  await until("every word counts", async () => JSON.stringify(await lines("sessions")) === '["Move invoices to the new API"]');
  await page.keyboard.press("Enter");
  await until("it opens", async () => (await title()) === "Move invoices to the new API");

  // The mouse
  await open();
  await page.locator(`${items}[data-name="Terminal"]`).hover();
  check("the mouse chooses", (await chosen()) === "Terminal", await chosen());
  check("the field keeps the cursor", await page.evaluate(() => (document.activeElement as HTMLElement).dataset.testid === "everything-field"));
  await page.keyboard.press("Escape");
  await closed();

  // What was said
  await page.fill(id("composer"), "blocks The lookups are **slow** without an index");
  await page.keyboard.press("Enter");
  await until("the agent answered", async () => (await sessions()).find((one) => one.id === invoices)?.status === "done" && (await page.locator(".row.text").last().textContent())?.includes("slow") === true);
  await page.click(id(`session-${login}`));
  await until("another one is open", async () => (await title()) === "Fix login redirect loop");
  await open();
  await page.keyboard.type("are slow");
  await until("it is found where it was said", async () => JSON.stringify(await lines("said")) === '["Move invoices to the new API"]');
  check("with the words around it", (await page.locator(`${items} .everything-about`).first().textContent())!.includes("The lookups are slow without an index"));
  await shot(page, "2-said");
  await page.keyboard.press("Enter");
  await until("the session opens with the bar", async () => (await title()) === "Move invoices to the new API" && (await page.locator(id("find-text")).inputValue()) === "are slow");
  await until("at that place", async () => (await page.locator(id("find-count")).textContent()) === "2 of 2");
  await page.click(id("find-close"));

  // Settings, pages, commands
  await open();
  await page.keyboard.type("thinks");
  await until("a setting is found", async () => (await chosen()) === "What the agent thinks");
  await shot(page, "3-setting");
  await page.keyboard.press("Enter");
  const row = page.locator('.settings-page [data-setting="thoughts"]');
  await row.waitFor();
  check("its row has the cursor", await row.evaluate((element) => element.contains(document.activeElement)));
  await open();
  await page.keyboard.type("usage");
  await until("a page is found", async () => (await chosen()) === "Usage");
  await page.keyboard.press("Enter");
  await page.locator('[data-testid="rail-usage"][aria-pressed="true"]').waitFor();
  await open();
  check("on a page, nothing is offered for a session", !(await lines("commands")).includes("Settle this session"));
  await page.keyboard.type("storefront");
  await until("a project is found", async () => (await lines("projects")).length === 1);
  await page.keyboard.press("Enter");
  await page.locator(id("new-session-text")).waitFor();
  check("its form has the folder", (await page.locator(id("folder")).textContent())!.includes("storefront"));
  check("and the cursor", await page.evaluate(() => (document.activeElement as HTMLElement).dataset.testid === "new-session-text"));
  await page.click(id(`session-${login}`));
  await until("the chat is back", async () => (await title()) === "Fix login redirect loop");
  await open();
  await page.keyboard.type("snooze");
  await until("a command is found", async () => (await chosen()) === "Snooze this session");
  await page.keyboard.press("Enter");
  await page.locator(id("snooze-dialog")).waitFor();
  check("it still asks what it always asks", (await sessions()).every((one) => (one as { snoozed?: unknown }).snoozed == null));
  await page.keyboard.press("Control+k");
  check("the field is not put over a dialog", (await page.locator(id("everything")).count()) === 0);
  await page.keyboard.press("Escape");
  await until("the dialog is gone", async () => (await page.locator(id("snooze-dialog")).count()) === 0);
  await open();
  await page.keyboard.type("settle this");
  await until("settling is found", async () => (await chosen()) === "Settle this session");
  await page.keyboard.press("Enter");
  await until("it is settled", async () => (await sessions()).find((one) => one.id === login)?.settled === true);
  await open();
  await page.keyboard.type("redirect");
  await until("settled ones are found", async () => (await page.locator(`${items}[data-group="sessions"] .everything-side`).textContent()) === "Settled");
  await page.fill(field, "webhok");
  await until("nothing is said so", async () => (await note()) === "Nothing found");
  await shot(page, "4-nothing");
  await page.keyboard.press("Escape");
  await closed();

  // Fast
  const shown = await page.evaluate(async () => {
    const times: number[] = [];
    for (let i = 0; i < 9; i++) {
      const begin = performance.now();
      window.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyK", key: "k", ctrlKey: true, bubbles: true }));
      while (!document.querySelector(".everything[open]")) await new Promise(requestAnimationFrame);
      times.push(performance.now() - begin);
      document.querySelector(".everything")!.dispatchEvent(new Event("cancel", { cancelable: true }));
      while (document.querySelector(".everything")) await new Promise(requestAnimationFrame);
    }
    return times.sort((a, b) => a - b)[4]!;
  });
  check("it is there in less than 100 ms", shown < 100, shown);
  console.log(`ok   it opens in ${shown.toFixed(1)} ms, the middle of 9`);

  // Two servers
  const { me, door } = await home<{ me: string; door: number }>(page, "GET", "/shared");
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [`http://127.0.0.1:${door}`] } });
  const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
  await mini.ask("POST", "/shared/join", { invitation, name: mini.name, control: true });
  await page.locator(".session", { hasText: "Tidy up" }).waitFor();
  await open();
  await page.keyboard.type("are slow");
  await until("both servers look", async () => (await lines("said")).length === 2);
  await page.fill(field, "mac-mini");
  check("what was said for other words is gone", (await lines("said")).length === 0);
  await until("a server is found", async () => (await lines("servers")).join() === "mac-mini" && (await lines("projects")).join() === "storefront");
  await shot(page, "5-two-servers");
  await mini.stop();
  await page.fill(field, "webhok");
  await until("one that is away is named", async () => (await note()) === "Nothing found. mac-mini is away, so only the names of its sessions were looked at");
  await page.fill(field, "product page");
  await until("its sessions are still found by their names", async () => (await lines("sessions")).join() === "Tidy up the product page, its images are slow");
  await shot(page, "6-away");
  check("the page had no error", errors.length === 0, errors);
} catch (error) {
  check("the run reached its end", false, String(error));
} finally {
  await app?.close();
  for (const other of others) await other.stop();
  rmSync(folder, { recursive: true, force: true });
}
finish();
