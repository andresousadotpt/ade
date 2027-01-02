// One task for several models: the form, the entry in the list, the page, and keeping one. docs/several-models.md is the contract.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/several.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { existsSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
type Session = { id: string; title: string; status: string; settled: boolean; folder: string; model: string | null; several: { id: string; at: number } | null };

let app: ElectronApplication | undefined;
try {
  const acme = project("work/acme-api");
  writeFileSync(join(acme, "orders.ts"), "export const orders = [];\n");
  const git = (...args: string[]) => execFileSync("git", ["-C", acme, "-c", "user.name=Test", "-c", "user.email=t@example.com", ...args]);
  git("init", "-q", "-b", "main");
  git("add", "-A");
  git("commit", "-q", "-m", "Begin");
  const empty = project("work/new-thing");
  execFileSync("git", ["-C", empty, "init", "-q"]);
  const other = { command: built("examples/fake_agent"), args: [], askMode: "ask" };
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent One", { second: { name: "Agent Two", ...other } }) }));
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  const sessions = async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions;
  const group = async () => (await sessions()).filter(({ several }) => several).sort((a, b) => a.several!.at - b.several!.at);
  const count = (name: string) => page.locator(id(name)).count();
  const allEnd = (status: string) => until(`all are ${status}`, async () => (await group()).every((one) => one.settled || one.status === status));
  // ADE knows the models of an agent when that ran once.
  for (const agent of ["pretend", "second"]) {
    const { session } = await home<{ session: Session }>(page, "POST", "/sessions", { agent, folder: acme, text: "hello", worktree: true });
    await until(`${agent} ran`, async () => (await sessions()).find((one) => one.id === session.id)?.status === "done");
  }
  const form = async (text: string) => {
    await page.keyboard.press("Escape");
    if ((await count("new-session-text")) === 0) await page.click(id("new-session"));
    await page.fill(id("new-session-text"), text);
    if (!((await page.locator(id("folder")).textContent()) ?? "").includes("acme-api")) {
      await page.click(id("folder"));
      await page.fill(id("new-session-folder"), acme);
      await page.keyboard.press("Enter");
    }
    await page.locator(id("worktree")).waitFor();
  };
  const add = async (agent: string, model: string) => {
    await page.click(id("add-model"));
    await page.click(`${id("agent-choice")}[data-value="${agent}"]`);
    await page.click(`${id("model-choice")}[data-value="${model}"]`);
  };
  const names = () => page.locator(id("remove-model")).evaluateAll((all) => all.map((one) => (one as HTMLElement).dataset.value));
  const label = async () => (await page.locator(id("new-session-start")).textContent())?.trim();

  // The form
  const choose = async (path: string) => {
    await page.click(id("folder"));
    await page.fill(id("new-session-folder"), path);
    await page.keyboard.press("Enter");
  };
  await form("write orders.ts export const orders = new Map();");
  await page.locator(id("worktree")).click();
  await page.locator(`${id("worktree-choice")}[data-value=false]`).click();
  check("in the folder itself, there is only one model", (await count("add-model")) === 0);
  await page.locator(id("worktree")).click();
  await page.locator(`${id("worktree-choice")}[data-value=true]`).click();
  await page.click(id("new-session-agent"));
  await page.click(`${id("agent-choice")}[data-value="pretend"]`);
  await page.keyboard.press("Escape");
  await choose(empty);
  await page.locator(id("worktree")).waitFor();
  check("without a commit, there is only one model", (await count("add-model")) === 0);
  await choose(acme);
  await page.locator(id("add-model")).waitFor();
  // It uses this one without a choice, so nothing is added. The names below show that.
  await add("pretend", "small");
  await page.click(id("new-session-agent"));
  await page.locator(`${id("model-choice")}[data-value="small"]`).click();
  check("one model is as before", (await label()) === "Start" && (await count("remove-model")) === 0 && (await count("several-note")) === 0);
  await add("pretend", "large");
  await add("second", "small");
  await until("three models", async () => (await label()) === "Start 3 agents");
  // The names of its models come from the server.
  const are = (wanted: string[]) => until(`the entries are ${wanted}`, async () => JSON.stringify(await names()) === JSON.stringify(wanted));
  await are(["Small", "Large", "Small"]);
  check("each model has an entry", true);
  await add("pretend", "large");
  check("the same model comes only once", (await count("remove-model")) === 3);
  check("it says that all work counts", ((await page.locator(id("several-note")).textContent()) ?? "").includes("usage limits"));
  await shot(page, "form");
  await add("second", "large");
  await are(["Small", "Large", "Small", "Large"]);
  check("four is the most", (await label()) === "Start 4 agents" && (await count("add-model")) === 0);
  await page.locator(id("remove-model")).first().click();
  await are(["Large", "Small", "Large"]);
  check("one can go away, also the first", (await label()) === "Start 3 agents");
  await page.setViewportSize({ width: 900, height: 640 });
  check("a small window fits the form", await page.locator(".new-session").evaluate((form) => form.scrollWidth <= form.clientWidth));
  await page.setViewportSize({ width: 1440, height: 900 });

  // The page
  await page.click(id("new-session-start"));
  await page.locator(id("compare")).waitFor();
  await until("three columns", async () => (await count("compare-one")) === 3);
  check("they are one entry with a line for each", (await count("several")) === 1 && (await count("several-one")) === 3);
  // Each asks before it writes.
  const made = await group();
  check("each has its own copy", new Set(made.map((one) => one.folder)).size === 3 && made.every((one) => one.folder !== acme));
  if (made.some((one) => one.status !== "done")) await allEnd("done");
  await until("each has its files", async () => (await page.locator(id("compare-files")).allTextContents()).every((text) => text.includes("1 file changed") && text.includes("orders.ts")));
  await until("and its answer", async () => (await page.locator(id("compare-answer")).allTextContents()).every((text) => text.length > 0 && !text.includes("nothing")));
  check("the names are the models", JSON.stringify(await page.locator(`${id("compare-one")} h2`).allTextContents()) === '["Large (1)","Small","Large (2)"]', await page.locator(`${id("compare-one")} h2`).allTextContents());
  check("the task is above", (await page.locator(id("compare-task")).textContent()) === "write orders.ts export const orders = new Map();");
  await shot(page, "page");

  // To a chat, and back
  await page.locator(id("several-one")).nth(1).click();
  await until("the chat is open", async () => (await count("compare")) === 0 && (await page.locator(".row.user .bubble").count()) === 1);
  check("its line is marked", (await page.locator(`${id("several-one")}[aria-current]`).getAttribute("data-value")) === made[1]!.id);
  check("its header leads back", ((await page.locator(id("compare-models")).textContent()) ?? "").includes("Compare 3 models"));
  await shot(page, "chat");
  await page.click(id("compare-models"));
  await page.locator(id("compare")).waitFor();

  // Keep one
  await page.locator(`${id("compare-one")}[data-value="${made[0]!.id}"] ${id("compare-keep")}`).click();
  await until("the others are settled", async () => (await group()).filter((one) => one.settled).length === 2);
  await until("the kept one is open", async () => (await count("compare")) === 0);
  check("no dialog when nothing works any more", (await count("keep-dialog")) === 0 && !(await group()).find((one) => one.id === made[0]!.id)!.settled);
  check("the copies of the others stay", made.every((one) => existsSync(join(one.folder, "orders.ts"))));
  check("it is an entry like any other", (await count("several")) === 0);
  check("the page still has all of them", ((await page.locator(id("compare-models")).textContent()) ?? "").includes("3 models"));

  // Some still work
  await form("slow 60000");
  await page.click(id("new-session-agent"));
  await page.click(`${id("agent-choice")}[data-value="pretend"]`);
  await page.locator(`${id("model-choice")}[data-value="small"]`).click();
  await add("second", "large");
  await page.click(id("new-session-start"));
  await page.locator(id("compare")).waitFor();
  const busy = (await group()).filter((one) => !made.some(({ id }) => id === one.id));
  check("two began", busy.length === 2);
  await page.locator(id("compare-keep")).first().click();
  await page.locator(id("keep-dialog")).waitFor();
  check("a dialog says who stops", ((await page.locator(id("keep-dialog")).textContent()) ?? "").includes("Large stops now"), await page.locator(id("keep-dialog")).textContent());
  await shot(page, "keep");
  await page.click(id("keep-go"));
  await until("the other one is settled", async () => (await sessions()).find((one) => one.id === busy[1]!.id)?.settled === true);
  check("the kept one still works", (await sessions()).find((one) => one.id === busy[0]!.id)?.status === "running");

  // Without Git
  check("the page has no errors", errors.length === 0, errors);
} catch (error) {
  check("the run finished", false, String(error));
} finally {
  await app?.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
