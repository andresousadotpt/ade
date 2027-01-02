// Commands of a project: a yes for those of the repository, what runs in a new copy, buttons in the terminal, and the
// one that cleans up. docs/project-commands.md is the contract.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/commands.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, typeFolder, until } from "./harness.ts";
import { agentsFile, home, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const named = (name: string, of: string) => `${id(name)}[data-name="${of}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const git = (path: string, ...args: string[]) => execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "init.defaultBranch=main", ...args], { cwd: path, stdio: "pipe" });
type Session = { id: string; status: string; settled: boolean; folder: string };

let app: ElectronApplication | undefined;
try {
  const acme = project("work/acme-api");
  git(acme, "init", "-q");
  writeFileSync(join(acme, "orders.ts"), "export const orders = [];\n");
  const file = (install: string) => writeFileSync(join(acme, ".ade", "commands.json"), JSON.stringify({
    commands: [{ name: "Install", command: install, when: "new_copy" }, { name: "Dev", command: "sleep 300" }],
  }, null, 2));
  mkdirSync(join(acme, ".ade"));
  file("echo 412 packages > installed.txt; cat installed.txt");
  git(acme, "add", ".");
  git(acme, "commit", "-qm", "List the orders");

  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") }));
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  const newest = async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions[0]!;
  const openForm = async (text: string) => {
    if ((await count(page, id("new-session-text"))) === 0) await page.click(id("new-session"));
    await page.fill(id("new-session-text"), text);
  };
  const start = async () => {
    await page.locator(`${id("new-session-start")}:not([disabled])`).click();
    await page.waitForSelector(id("composer"));
    await until("the agent is done", async () => (await newest()).status === "done");
  };
  const row = (verb: string) => page.locator(".tool-line", { has: page.locator(".verb", { hasText: verb }) });

  // A yes, from the form
  await openForm("hello");
  await typeFolder(page, acme);
  await until("the form says what needs a yes", async () => (await textOf(page, id("first-commands"))).startsWith("“Install” comes from the repository and needs your yes."));
  await shot(page, "1-form");
  await page.click(id("first-commands-open"));
  await page.waitForSelector(named("command", "Install"));
  check("the dialog shows the whole command", (await textOf(page, `${named("command", "Install")} pre`)) === "echo 412 packages > installed.txt; cat installed.txt");
  await shot(page, "2-not-allowed");
  await page.click(`${named("command", "Install")} ${id("command-allow")}`);
  await page.waitForSelector(`${named("command", "Install")}[data-allowed="true"]`);
  check("the other one still needs a yes", (await count(page, `${named("command", "Dev")}[data-allowed="false"]`)) === 1);

  // The user's own
  await page.click(id("command-add"));
  await page.fill(id("command-name"), "Clean");
  await page.fill(id("command-text"), "echo cleaned > cleaned.txt");
  await page.click(id("command-when"));
  await page.click(`${id("command-when-choice")}[data-value="settle"]`);
  await shot(page, "3-form");
  await page.click(id("command-save"));
  await page.waitForSelector(named("command", "Clean"));
  await page.click(id("command-add"));
  await page.fill(id("command-name"), "Broken");
  await page.fill(id("command-text"), "echo no such script; exit 3");
  await page.click(id("command-when"));
  await page.click(`${id("command-when-choice")}[data-value="new_copy"]`);
  await page.click(id("command-save"));
  await page.waitForSelector(named("command", "Broken"));
  await shot(page, "4-all");
  await page.click(id("commands-dialog-close"));
  await until("the form knows it", async () => (await textOf(page, id("first-commands"))).startsWith("Before the agent starts: “Install” and “Broken”."));

  // In the new copy
  await start();
  const session = await newest();
  check("it ran in the copy", existsSync(join(session.folder, "installed.txt")) && !existsSync(join(acme, "installed.txt")));
  if (await count(page, `${id("fold")}[aria-expanded="false"]`)) await page.click(id("fold"));
  await until("the chat shows both", async () => (await row("Prepare").count()) === 2);
  const lines = await row("Prepare").allTextContents();
  check("one worked, and the other one failed", lines[0]!.startsWith("Preparedecho 412") && lines[1]!.startsWith("Prepareecho no such script") && lines[1]!.includes("exit 3"), lines);
  await row("Prepare").first().click();
  await until("a click shows its output", async () => (await textOf(page, ".output")).includes("412 packages"));
  await shot(page, "5-chat");

  // Buttons
  await page.click(id("commands"));
  await page.waitForSelector(named("command-run", "Dev"));
  check("only the buttons are there", (await count(page, id("command-run"))) === 1 && (await textOf(page, named("command-run", "Dev"))).includes("Needs your yes"));
  await shot(page, "6-menu");
  await page.click(named("command-run", "Dev"));
  await page.click(`${named("command", "Dev")} ${id("command-allow")}`);
  await page.waitForSelector(`${named("command", "Dev")}[data-allowed="true"]`);
  await page.click(id("commands-dialog-close"));
  await page.click(id("commands"));
  await page.click(named("command-run", "Dev"));
  await until("it runs in a terminal", async () => (await page.locator(id("shell-tab")).allTextContents()).join() === "sleep 300");
  await page.waitForSelector(named("command-button", "Dev"));
  await shot(page, "7-terminal");
  await page.click(named("command-button", "Dev"));
  await until("and in another one", async () => (await page.locator(id("shell-tab")).allTextContents()).join() === "sleep 300 1,sleep 300 2");

  // The end
  await page.click(id("more"));
  await page.click(id("settle"));
  await until("settling cleans up", async () => existsSync(join(session.folder, "cleaned.txt")));
  await until("and the chat says it", async () => (await row("Cleaned up").count()) === 1);
  check("the session stays settled", (await newest()).settled);

  // Another command in the file
  file("echo other > other.txt");
  await openForm("hello again");
  await until("a change needs another yes", async () => (await textOf(page, id("first-commands"))).startsWith("Before the agent starts: “Broken”. “Install” comes from the repository"));
  await start();
  const second = await newest();
  check("without it, nothing of the file runs", second.id !== session.id && !existsSync(join(second.folder, "other.txt")) && !existsSync(join(second.folder, "installed.txt")));
  await until("and the chat says so", async () => (await page.locator(".notice, .transcript").allTextContents()).join().includes("1 command of this project did not run in this new copy"));
  await shot(page, "8-not-run");

  // The page of the server
  writeFileSync(join(acme, ".ade", "commands.json"), "{");
  await page.click(id("rail-servers"));
  await page.locator(id("server-open")).first().click();
  await page.click(`${id("server-tab")}[data-tab="projects"]`);
  await page.click(id("project-commands"));
  await until("a mistake in the file is explained", async () => (await textOf(page, id("commands-problem"))) === ".ade/commands.json has a mistake in line 1");
  await shot(page, "9-server");
  await page.click(`${named("command", "Broken")} ${id("command-remove")}`);
  await until("one goes away", async () => (await count(page, named("command", "Broken"))) === 0);
  await page.click(`${named("command", "Clean")} ${id("command-edit")}`);
  await page.fill(id("command-text"), "true");
  await page.click(id("command-save"));
  await until("one is changed", async () => (await textOf(page, `${named("command", "Clean")} pre`)) === "true");
  check("the page had no error", errors.length === 0, errors);
} catch (error) {
  check("the run reached its end", false, String(error));
} finally {
  await app?.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
