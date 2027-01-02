// The tools beside the chat: terminals, the dots on the rail, the list of agents, and the side chat. docs/beside-the-chat.md.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/beside.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const git = (path: string, ...args: string[]) => execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "init.defaultBranch=main", ...args], { cwd: path, stdio: "pipe" });
type Session = { id: string; title: string; status: string };

let app: ElectronApplication | undefined;
try {
  const path = project("work/acme-api");
  git(path, "init", "-q");
  writeFileSync(join(path, "orders.ts"), "export const orders = [];\n");
  git(path, "add", ".");
  git(path, "commit", "-qm", "List the orders");
  const { app: started, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") });
  app = started;
  await home(page, "POST", "/sessions", { agent: "pretend", folder: path, text: "Make the orders report faster" });
  const sessions = async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions;
  await page.locator(".session").first().click();
  await page.locator('.chat h1:text-is("Make the orders report faster")').waitFor();
  await until("the first turn is over", async () => (await sessions())[0]?.status === "done");
  const text = async (selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
  const label = (name: string) => page.locator(id(name)).getAttribute("aria-label");
  const say = async (words: string) => {
    await page.fill(id("composer"), words);
    await page.press(id("composer"), "Enter");
  };

  // Terminals
  await page.click(id("open-terminal"));
  await page.locator(".pty-screen :is(canvas, .xterm-rows)").first().waitFor();
  const tabs = () => page.locator(id("shell-tab")).allTextContents();
  check("a shell with nothing in it is called Shell", (await tabs()).join() === "Shell", await tabs());
  check("a line says where it is", /^This (Mac|computer).*acme-api$/.test(await text(id("shell-where"))), await text(id("shell-where")));
  await page.keyboard.type("sleep 1000\n");
  await until("the tab says what runs", async () => (await tabs()).join() === "sleep 1000");
  await page.click(id("new-terminal"));
  await until("another one has its own name", async () => (await tabs()).join() === "sleep 1000,Shell");
  await shot(page, "1-terminal");
  check("an open tool has no dot", (await page.locator(id("open-terminal-dot")).count()) === 0);
  await page.click(id("open-terminal"));
  await page.locator(id("open-terminal-dot")).waitFor();
  check("a closed one says that a program runs", (await label("open-terminal")) === "Terminal, a program runs", await label("open-terminal"));

  // Names while Option is held
  const names = page.locator(".rail.right[data-names]");
  await page.locator(".chat h1").click();
  await page.keyboard.down("Alt");
  await names.waitFor();
  await shot(page, "2-names");
  await page.keyboard.up("Alt");
  await until("the names go away", async () => (await names.count()) === 0);
  await page.keyboard.down("Alt");
  await page.keyboard.press("KeyA");
  await page.keyboard.up("Alt");
  await page.locator(id("agents")).waitFor();
  check("with another key they don't come", (await names.count()) === 0);

  // Agents
  const members = page.locator(id("member"));
  check("a session alone is the only one", (await members.count()) === 1 && (await text(id("agents"))).includes("hands a part of the work to another one"), await text(id("agents")));
  await page.keyboard.press("Alt+KeyA");
  await say(`tool start_helper ${JSON.stringify({ title: "Write a benchmark", task: "ask" })}`);
  await until("the dot says that one needs you", async () => (await label("open-agents")) === "Agents, an agent needs you", 30_000);
  check("in orange", (await page.locator(`${id("open-agents-dot")}.needs_you`).count()) === 1);
  await shot(page, "3-dots");
  await page.click(id("open-agents"));
  await until("the list has both", async () => (await members.count()) === 2);
  const all = await members.allTextContents();
  check("the one at the top leads", all[0]!.includes("Make the orders report faster") && all[0]!.includes("Lead, "), all);
  check("the other one waits", all[1]!.includes("Write a benchmark") && all[1]!.includes("Approve") && !all[1]!.includes("Lead"), all);
  check("the open one is marked", (await members.first().getAttribute("aria-current")) === "true");
  await shot(page, "4-agents");
  await members.nth(1).click();
  await page.locator('.chat h1:text-is("Write a benchmark")').waitFor();
  await page.keyboard.press("Alt+KeyA");
  await until("from there, the list is the same", async () => (await members.count()) === 2 && (await members.nth(1).getAttribute("aria-current")) === "true");
  await members.first().click();
  await page.locator('.chat h1:text-is("Make the orders report faster")').waitFor();

  // Another one
  await page.fill(id("composer"), "First this.");
  await page.click(id("add-agent"));
  const choices = page.locator(id("add-agent-choice"));
  await choices.first().waitFor();
  await shot(page, "5-add");
  await choices.first().click();
  const written = (await page.inputValue(id("composer"))).replaceAll("\u00a0", "");
  check("a choice begins a message and sends nothing", written === "First this.\n\nAsk @Agent at home to ", written);
  check("the cursor is at its end", await page.locator(id("composer")).evaluate((field: HTMLTextAreaElement) => document.activeElement === field && field.selectionStart === field.value.length));
  await page.fill(id("composer"), "");

  // Side chat
  await page.locator(".chat h1").click();
  await page.keyboard.press("Alt+KeyS");
  const side = page.locator(id("side-chat"));
  const question = page.locator(id("side-text"));
  const ask = async (words: string) => {
    await question.fill(words);
    await question.press("Enter");
  };
  await question.waitFor();
  check("it says what it is, and its field has the cursor", (await text(id("side-chat"))).includes("a second one answers here") && await question.evaluate((field) => document.activeElement === field));
  const before = (await sessions()).length;
  const listed = await page.locator(".session").count();
  await ask("messages");
  await until("it answers", async () => (await side.locator(".row.text").allTextContents()).join() === "first,second");
  check("the field is empty again", (await question.inputValue()) === "");
  check("it is a session of its own, in no list", (await sessions()).length === before + 1 && (await page.locator(".session").count()) === listed);
  check("the chat heard nothing", !(await page.locator(id("transcript")).textContent())!.includes("messages"));
  await shot(page, "6-side");
  await ask("ask");
  await until("what needs an approval is refused", async () => (await side.textContent())!.includes("can only read, so ADE refused"));
  await page.locator(id("side-send")).or(page.locator(id("side-stop"))).waitFor({ state: "detached" });
  check("nobody is asked", (await page.locator(`${id("side-chat")} .card`).count()) === 0 && (await label("open-agents")) === "Agents, an agent needs you");
  await page.click(id("side-add"));
  const quoted = await page.inputValue(id("composer"));
  check("the answer goes into the next message, and nothing is sent", /^From the side chat:\n\n> \*\*ask\*\*\n>\n> .+\n\n$/s.test(quoted), quoted);
  await page.fill(id("composer"), "");
  await ask("slow");
  await page.click(id("open-side"));
  await page.locator(id("open-side-dot")).waitFor();
  check("a closed one says that it answers", (await label("open-side")) === "Side chat, it answers", await label("open-side"));
  await page.click(id("open-side"));
  await page.click(id("side-stop"));
  await until("it stops", async () => (await side.textContent())!.endsWith("Stopped"));
  await page.click(id("side-over"));
  await until("starting over gives an empty one", async () => (await text(id("side-chat"))).includes("a second one answers here") && (await sessions()).length === before);
  await page.click(id("open-agents"));
  await page.locator(id("agents")).waitFor();
  await page.setViewportSize({ width: 820, height: 620 });
  check("a small window fits the list", await page.locator(id("agents")).evaluate((box) => box.scrollWidth <= box.clientWidth));
  await shot(page, "7-small");
} catch (error) {
  check("no error", false, String(error));
} finally {
  await app?.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
