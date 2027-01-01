// Saved setups: save one, start from it, change it, and what it says when something is missing. Two servers on this
// computer, both real, with a pretend agent and a pretend app.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/setups.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, typeFolder, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const git = (path: string, ...args: string[]) => execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "init.defaultBranch=main", ...args], { cwd: path, stdio: "pipe" });
type Session = { id: string; title: string; status: string; folder: string; setup?: string; permission?: string; apps?: string[] };
type Saved = { id: string; name: string; text: string; permission: string; variables: string[]; apps: unknown[] | null; server: { name: string } | null };

const children: ChildProcess[] = [];
/** A pretend tool server on this computer. */
async function pretend(): Promise<string> {
  const child = spawn(built("examples/fake_tools"), ["http"], { stdio: ["ignore", "pipe", "inherit"] });
  children.push(child);
  const line = await new Promise<string>((done) => createInterface({ input: child.stdout }).once("line", done));
  return `http://127.0.0.1:${(JSON.parse(line) as { port: number }).port}/mcp`;
}

const mini = new Other("mac-mini");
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
  // A server knows a project after the first session in it.
  await mini.ask("POST", "/sessions", { agent: "pretend", folder: copy, text: "Say hello" });
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") }));
  const connect = async (givenName: string) => {
    const { account } = await home<{ account: string }>(page, "POST", "/tools", { place: { url: await pretend() }, givenName, fields: [] });
    return account;
  };
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  const sessions = async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions;
  const saved = async () => (await home<{ setups: Saved[] }>(page, "GET", "/setups")).setups;
  const pick = async (menu: string, choice: string) => {
    await page.click(id(menu));
    await page.click(choice);
  };
  const named = (name: string) => `${id("setup-choice")}[data-name="${name}"]`;
  const openForm = async () => {
    if ((await count(page, id("new-session-text"))) === 0) await page.click(id("new-session"));
    await page.waitForSelector(id("new-session-text"));
  };
  const isReady = () => page.locator(`${id("new-session-start")}:not([disabled])`).waitFor();


  // Save
  await openForm();
  await page.fill(id("new-session-text"), "Look at what CI found, and fix it");
  await typeFolder(page, first);
  await page.locator(id("permission")).waitFor();
  check("each choice has a place", (await textOf(page, id("permission"))) === "Ask each step" && (await count(page, id("setup-apps"))) === 0);
  await pick("permission", `${id("permission-choice")}[data-value="edits"]`);
  await shot(page, "1-form");
  await pick("setups", id("setup-save"));
  await page.fill(id("setup-name"), "Fix what CI found");
  await shot(page, "2-save");
  await page.click(id("setup-save-now"));
  await until("the form says which one it is", async () => (await textOf(page, id("setups"))) === "Fix what CI found");
  const [one] = await saved();
  check("it is saved", one?.text === "Look at what CI found, and fix it" && one.permission === "edits" && one.server === null && one.apps === null, one);

  // Start from it
  await pick("setups", id("setup-none"));
  check("without it, the form is as before", (await page.inputValue(id("new-session-text"))) === "" && (await textOf(page, id("setups"))) === "Setups");
  await pick("setups", named("Fix what CI found"));
  await isReady();
  check("it fills the form", (await page.inputValue(id("new-session-text"))) === "Look at what CI found, and fix it" && (await textOf(page, id("permission"))) === "Edit without asking");
  await page.click(id("new-session-start"));
  await page.waitForSelector(id("composer"));
  await until("the first turn is over", async () => (await sessions())[0]?.status === "done");
  const begun = (await sessions())[0]!;
  check("the session knows how it began", begun.setup === "Fix what CI found" && begun.permission === "edits", begun);
  check("its header says so", (await textOf(page, id("session-setup"))).includes("Fix what CI found"));
  check("and the strip what it does without asking", (await textOf(page, id("permission-strip"))).includes("Edits files in its copy without asking"));
  const edit = (path: string) => `propose ${JSON.stringify({ kind: "edit", first: { locations: [{ path }] }, then: { content: [{ type: "diff", path, oldText: null, newText: "x\n" }] } })}`;
  const say = async (text: string) => {
    await page.fill(id("composer"), text);
    await page.press(id("composer"), "Enter");
  };
  await say(edit(join(begun.folder, "new.ts")));
  await until("an edit needs no yes", async () => (await textOf(page, ".chat")).includes("Answer: allow-once"));
  await shot(page, "3-session");
  await page.click(id("ask-again"));
  await until("the strip goes away", async () => (await count(page, id("permission-strip"))) === 0);
  await say(edit(join(begun.folder, "other.ts")));
  await page.locator('.row.ask button:has-text("Yes")').first().click();

  // From a session, with apps
  await home(page, "POST", "/variables", { variables: [{ name: "DATABASE_URL", value: ["made", "up", "address"].join("-"), kind: "secret", project: first, environment: "development" }] });
  const github = await connect("work");
  await connect("home");
  // It has no answer to read.
  await home(page, "POST", `/tools/accounts/${github}/projects`, { projects: ["*"] }).catch(() => undefined);
  await page.click(id("more"));
  await page.click(id("setup-of-session"));
  await page.locator(id("setup-name")).waitFor();
  check("a session gives its choices", (await page.inputValue(id("new-session-text"))) === "Look at what CI found, and fix it" && (await textOf(page, id("folder"))) === "acme-api");
  await page.click(`${id("setup")} .refuse`);
  await until("the app is there", async () => (await textOf(page, id("setup-apps"))) === "1 app");
  await pick("setup-apps", id("setup-app"));
  check("none of them", (await textOf(page, id("setup-apps"))) === "No apps");
  await page.keyboard.press("Escape");

  // On another server
  const { me, door } = await home<{ me: string; door: number }>(page, "GET", "/shared");
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [`http://127.0.0.1:${door}`] } });
  const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
  await mini.ask("POST", "/shared/join", { invitation, name: mini.name, control: true });
  await page.locator(id("new-session-server")).waitFor({ timeout: 20_000 });
  await pick("setups", id("setup-save"));
  await page.fill(id("setup-name"), "Nightly check");
  check("the dialog has the variables of the project", (await count(page, `${id("setup-variable")}[data-name="DATABASE_URL"]`)) === 1);
  await page.check(`${id("setup-variable")}[data-name="DATABASE_URL"]`);
  check("and says who gets it", (await textOf(page, id("setup"))).includes("All servers of your group get it"));
  await shot(page, "4-save-more");
  await page.click(id("setup-save-now"));
  await until("there are two", async () => (await saved()).length === 2);
  await until("the other server has both", async () => (await mini.ask<{ setups: Saved[] }>("GET", "/setups")).setups.length === 2, 30_000);
  await page.fill(id("new-session-text"), "");
  await page.click(id("setups"));
  await page.locator(named("Nightly check")).waitFor();
  await shot(page, "5-setups");
  await page.click(named("Nightly check"));
  await isReady();
  await pick("new-session-server", `${id("server-choice")}[data-value="mac-mini"]`);
  await page.locator(`${id("setup-missing")} li`).first().waitFor();
  const missing = await page.locator(`${id("setup-missing")} li`).allTextContents();
  check("it says what is missing there", missing.length === 1 && missing[0]!.includes("DATABASE_URL"), missing);
  check("and can't start", await page.locator(id("new-session-start")).isDisabled());
  check("its own folder of the project", (await page.locator(id("folder")).click().then(() => page.inputValue(id("new-session-folder")))) === copy);
  await page.keyboard.press("Escape");
  await shot(page, "6-missing");
  const before = (await mini.sessions()).length;
  await pick("setups", named("Fix what CI found"));
  await isReady();
  await page.click(id("new-session-start"));
  await until("another one starts there", async () => (await mini.sessions()).length === before + 1);
  // The app opens it a little later.
  await page.waitForSelector(id("composer"));
  check("nothing else did", before === 1);

  // Change and delete
  await openForm();
  await pick("setups", named("Nightly check"));
  await until("it was looked at", async () => (await count(page, `${id("setup-missing")} li`)) === 1);
  await pick("setups", id("setup-change"));
  await page.fill(id("setup-name"), "Every night");
  await page.uncheck(`${id("setup-variable")}[data-name="DATABASE_URL"]`);
  await page.check(id("setup-fixed"));
  await page.click(id("setup-save-now"));
  await until("it has another name", async () => (await saved()).some(({ name, server }) => name === "Every night" && server?.name === "mac-mini"));
  await isReady();
  await pick("setups", id("setup-change"));
  await page.click(id("setup-remove"));
  check("it asks first", (await textOf(page, id("setup-remove"))) === "Delete it on all servers" && (await saved()).length === 2);
  await page.click(id("setup-remove"));
  await until("it is gone", async () => (await saved()).length === 1);
  await until("the form has none", async () => (await textOf(page, id("setups"))) === "Setups");
  await page.setViewportSize({ width: 820, height: 620 });
  check("a small window fits the form", await page.locator(".new-session").evaluate((form) => form.scrollWidth <= form.clientWidth));
  await shot(page, "7-small");
  check("the page had no error", errors.length === 0, errors);
  check("the project itself is as it was", !existsSync(join(first, "new.ts")));
} catch (error) {
  check("no error", false, String(error));
} finally {
  await app?.close();
  await mini.stop();
  for (const child of children) child.kill();
  rmSync(folder, { recursive: true, force: true });
}
finish();
