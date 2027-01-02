// Agents that hand work to other agents: on this computer, and on a linked one. Two servers on this computer, both real,
// with a pretend agent.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/helpers.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const git = (path: string, ...args: string[]) => execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "init.defaultBranch=main", ...args], { cwd: path, stdio: "pipe" });
type Session = { id: string; title: string; status: string; asker?: string };

const mini = new Other("mac-mini");
let app: ElectronApplication | undefined;
try {
  const first = project("work/acme-api");
  git(first, "init", "-q");
  writeFileSync(join(first, "orders.ts"), "export const orders = [];\n");
  git(first, "add", ".");
  git(first, "commit", "-qm", "List the orders");
  const copy = join(project("mini-work"), "acme-api");
  git(first, "clone", "-q", first, copy);
  writeFileSync(join(first, ".env"), "KEY=made-up\n");

  await mini.start();
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") }));
  const { me, door } = await home<{ me: string; door: number }>(page, "GET", "/shared");
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [`http://127.0.0.1:${door}`] } });
  const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
  await mini.ask("POST", "/shared/join", { invitation, name: mini.name, control: true });
  await mini.ask("POST", "/sessions", { agent: "pretend", folder: copy, text: "Say hello" });
  await mini.ask("POST", "/shared/items", { item: `access/${mini.me}/${me}`, content: { level: "ask", projects: null } });
  await home(page, "POST", "/sessions", { agent: "pretend", folder: first, text: "Make the orders report faster" });

  const sessions = async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions;
  const inList = (title: string) => page.locator(".session", { has: page.locator(`.title:text-is("${title}")`) }).first();
  const open = async (title: string) => {
    await inList(title).click();
    await page.locator(`.chat h1:text-is("${title}")`).waitFor();
  };
  const say = async (text: string) => {
    await page.fill(id("composer"), text);
    await page.press(id("composer"), "Enter");
  };
  const card = (title: string) => page.locator(`${id("helper-card")}[aria-label="Helper: ${title}"]`).last();
  const toEnd = () => page.locator(id("transcript")).evaluate((list) => { list.scrollTop = list.scrollHeight; });
  /** While the asker works, the message waits above the field and the chat stays where it is. So this goes to the end. */
  const helper = async (title: string, task: string, more: object = {}) => {
    await say(`tool start_helper ${JSON.stringify({ title, task, ...more })}`);
    await until(`the card of ${title}`, async () => {
      await toEnd();
      return (await card(title).count()) > 0;
    });
  };
  const state = (title: string, wanted: string) => until(`${title} is ${wanted}`, async () => (await card(title).getAttribute("data-state")) === wanted, 30_000);
  const words = async (title: string) => (await card(title).textContent()) ?? "";

  // One that needs the user, and one that works
  await open("Make the orders report faster");
  await until("the first turn is over", async () => (await sessions())[0]?.status === "done");
  await helper("Write a benchmark", "ask");
  await until("the helper needs a yes", async () => (await words("Write a benchmark")).includes("Approve"));
  await helper("Review the new query", "slow");
  await until("another one runs", async () => (await words("Review the new query")).includes("Running"));
  const said = await words("Write a benchmark");
  check("the card says who works, and where", said.includes("Agent at home") && said.includes("in its own copy"), said);
  check("and which file stayed", said.includes("Began without .env"), said);
  check("the list has the asker and no helper", (await count(page, ".session .title")) === 2 || (await count(page, '.session:has-text("Write a benchmark")')) === 0);
  const row = (await inList("Make the orders report faster").textContent()) ?? "";
  check("it says that a helper needs you, and how many work", row.includes("Approve") && (await inList("Make the orders report faster").locator(id("helper-count")).textContent()) === "2", row);
  check("the strip has both", (await count(page, id("helper-row"))) === 2 && (await textOf(page, id("helpers"))).includes("2 helpers work for this session"), await textOf(page, id("helpers")));
  const ask = card("Write a benchmark").locator('.card[data-state="open"]');
  await ask.waitFor();
  check("its question is there, too", ((await ask.textContent()) ?? "").includes("Run this command on this computer?") && ((await ask.locator(id("ask-detail")).textContent()) === "cargo test --workspace"), (await ask.textContent()) ?? "");
  await shot(page, "1-two-helpers");
  await page.fill(id("search-sessions"), "benchmark");
  await until("a search finds a helper", async () => (await count(page, ".session")) === 1 && (await textOf(page, ".session .title")) === "Write a benchmark");
  await page.fill(id("search-sessions"), "");

  // Its own chat
  await card("Write a benchmark").locator(id("helper-open")).click();
  await page.locator(`.chat h1:text-is("Write a benchmark")`).waitFor();
  check("the task says whose it is", (await textOf(page, id("from-asker"))).startsWith("Task from the agent of “Make the orders report faster”"), await textOf(page, id("from-asker")));
  check("the list still shows the asker as open", (await inList("Make the orders report faster").getAttribute("aria-current")) === "true");
  await shot(page, "2-a-helper");
  await page.locator('.row.ask button:has-text("Yes")').first().click();
  await until("it has its answer", async () => (await sessions()).find(({ title }) => title === "Write a benchmark")?.status === "done");
  await page.click(id("open-asker"));
  await page.locator('.chat h1:text-is("Make the orders report faster")').waitFor();
  await state("Write a benchmark", "done");
  check("without changes there is nothing to bring in", (await card("Write a benchmark").locator(id("helper-bring")).count()) === 0);
  await card("Write a benchmark").locator(id("helper-answer")).click();
  await until("the answer is there", async () => (await textOf(page, id("helper-text"))).includes("Answer: allow-once"));
  await shot(page, "3-answer");

  // An answer without leaving the chat of the asker
  await helper("Time the report", "ask");
  const yes = card("Time the report").locator('[data-option-id="allow-once"]:not([disabled])');
  await yes.waitFor({ timeout: 30_000 });
  await until("a click there counts", async () => { if ((await yes.count()) > 0) await yes.click({ timeout: 1_000 }).catch(() => {}); return (await sessions()).find(({ title }) => title === "Time the report")?.status === "done"; });
  await state("Time the report", "done");
  check("the chat is still the one of the asker", (await textOf(page, ".chat h1")) === "Make the orders report faster");
  check("and nothing waits in the card", (await card("Time the report").locator(".card").count()) === 0);
  await card("Time the report").locator(id("helper-answer")).click();
  await until("the helper got this answer", async () => (await words("Time the report")).includes("Answer: allow-once"));

  // The user says whom they mean
  const options = page.locator(id("suggestion"));
  await page.click(id("composer"));
  await page.keyboard.type("blocks Ask @sma");
  await until("the models of both servers are there", async () => (await options.allTextContents()).some((text) => text.includes("Small") && text.includes("on mac-mini")), 30_000);
  await options.filter({ hasText: "on mac-mini" }).first().click();
  await page.keyboard.type("or @mac");
  await until("the server is ready", async () => (await options.first().textContent()) === "mac-miniServer, ready");
  await shot(page, "3b-names");
  await page.keyboard.press("Enter");
  await page.press(id("composer"), "Enter");
  await until("the agent hears which values to use", async () => (await toEnd(), await page.locator(".row.text").last().textContent())?.includes(`@"Small on mac-mini": agent "pretend", model "small", server "${mini.me}"`) === true);

  // Stop all
  await page.click(id("stop-helpers"));
  await state("Review the new query", "cancelled");
  await until("and no helper works", async () => (await sessions()).every(({ status }) => status === "done") && (await count(page, id("helper-row"))) === 0);
  check("the card says that it was stopped", (await words("Review the new query")).includes("Stopped"));

  // Work that comes back
  await helper("Add a cache", "write cache.ts export const cache = new Map();");
  await state("Add a cache", "done");
  check("the size of the work", (await words("Add a cache")).includes("1 file changed") && (await words("Add a cache")).includes("+1"), await words("Add a cache"));
  check("nothing is in the project yet", !existsSync(join(first, "cache.ts")));
  await card("Add a cache").locator(id("helper-bring")).click();
  await card("Add a cache").locator(id("helper-brought")).waitFor();
  check("then it is", readFileSync(join(first, "cache.ts"), "utf8") === "export const cache = new Map();\n");
  await helper("Change the list", "write orders.ts export const orders = [1];");
  await state("Change the list", "done");
  writeFileSync(join(first, "orders.ts"), "export const orders = [2];\n");
  await card("Change the list").locator(id("helper-bring")).click();
  await card("Change the list").locator(id("helper-problem")).waitFor();
  check("work that does not fit changes nothing", (await words("Change the list")).includes("nothing changed") && readFileSync(join(first, "orders.ts"), "utf8").includes("[2]"), await words("Change the list"));
  await until("none of them is left above the field", async () => (await count(page, id("helper-row"))) === 0);
  await shot(page, "4-work");

  // On the other server
  await helper("Test it on a Mac", "write result.txt fine", { server: "mac-mini", agent: "pretend" });
  await until("it waits for a yes there", async () => (await words("Test it on a Mac")).includes("Approve"), 30_000);
  check("the card names the server", (await words("Test it on a Mac")).includes("on mac-mini, in its own copy"), await words("Test it on a Mac"));
  check("the asker needs you, too", ((await inList("Make the orders report faster").textContent()) ?? "").includes("Approve"));
  await shot(page, "5-far");
  await card("Test it on a Mac").locator(id("helper-open")).click();
  await page.locator(id("command-card")).waitFor();
  const asks = await textOf(page, id("command-card"));
  check("the card there says what a yes means", asks.includes("Let Agent of mac-mini work here for This Mac?") && asks.includes("It can read what you can read on this server") && asks.includes("write result.txt fine"), asks);
  await shot(page, "6-yes-there");
  await page.locator(`${id("command-once")}:not([aria-disabled="true"]):not([disabled])`).click();
  await until("it is done there", async () => (await mini.sessions()).some(({ title, status }) => title === "Test it on a Mac" && status === "done"));
  check("its chat says who asked", (await textOf(page, id("from-asker"))).startsWith("Task from an agent on This Mac"), await textOf(page, id("from-asker")));
  await shot(page, "7-there");
  await page.click(id("open-asker"));
  await state("Test it on a Mac", "done");
  await card("Test it on a Mac").locator(id("helper-bring")).click();
  await card("Test it on a Mac").locator(id("helper-brought")).waitFor();
  check("its work came over", readFileSync(join(first, "result.txt"), "utf8") === "fine\n");
  await shot(page, "8-done");
  await page.setViewportSize({ width: 820, height: 620 });
  check("a small window fits the cards", await card("Test it on a Mac").evaluate((box) => box.scrollWidth <= box.clientWidth));
  await shot(page, "9-small");
} catch (error) {
  check("no error", false, String(error));
} finally {
  await app?.close();
  await mini.stop();
  rmSync(folder, { recursive: true, force: true });
}
finish();
