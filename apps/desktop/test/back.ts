// Going back to an earlier message, with the files and without. docs/going-back.md is the contract.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/back.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
type Session = { id: string; title: string; status: string };
const box = id("composer");

let app: ElectronApplication | undefined;
try {
  const acme = project("work/acme-api");
  writeFileSync(join(acme, "orders.ts"), "export const orders = [];\n");
  const git = (...args: string[]) => execFileSync("git", ["-C", acme, "-c", "user.name=Test", "-c", "user.email=t@example.com", ...args]);
  git("init", "-q", "-b", "main");
  git("add", "-A");
  git("commit", "-q", "-m", "Begin");
  const plain = join(folder, "work/notes");
  mkdirSync(plain, { recursive: true });
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") }));
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  const sessions = async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions;
  const start = async (text: string, where: string) => {
    const { session } = await home<{ session: Session }>(page, "POST", "/sessions", { agent: "pretend", folder: where, text });
    await until(`"${text}" ends`, async () => (await sessions()).find((one) => one.id === session.id)?.status === "done");
    await page.click(id(`session-${session.id}`));
    await until(`"${text}" is open`, async () => (await page.locator(".row.user .bubble").allTextContents()).at(-1) === text);
    return session.id;
  };
  const isDone = () => until("the turn is over", async () => (await page.locator(".session[aria-current] .status").textContent()) === "Done");
  const mine = () => page.locator(".row.user .bubble").allTextContents();
  const say = async (text: string) => {
    const count = (await mine()).length;
    const answers = await page.locator(".transcript .row.text").count();
    await page.fill(box, text);
    await page.press(box, "Enter");
    await until(`"${text}" is answered`, async () => (await mine()).length === count + 1 && (await page.locator(".transcript .row.text").count()) > answers);
    await isDone();
  };
  const last = () => page.locator(".transcript .row.text").last().textContent();
  const message = (text: string) => page.locator(".row.user", { hasText: text });
  const edit = async (text: string) => {
    await message(text).hover();
    await message(text).locator(id("edit-from-here")).click();
    await page.locator(id("back-agent")).waitFor();
  };
  const gone = () => until("the dialog is gone", async () => (await page.locator(id("back")).count()) === 0);

  await start("Make the orders report faster", acme);
  await say("Look at the index first");
  await say("write orders.ts export const orders = new Map();");
  await say("write lookup.ts new");
  check("each own message has the button", (await page.locator(id("edit-from-here")).count()) === 4);
  const button = message("Look at the index").locator(id("edit-from-here"));
  const seen = () => button.evaluate((element) => getComputedStyle(element).opacity);
  await page.mouse.move(5, 5);
  const before = [await seen(), (await message("Look at the index").boundingBox())!.height];
  await message("Look at the index").hover();
  check("it is there when the mouse is over the message, and nothing moves", before[0] === "0" && (await seen()) === "1" && (await message("Look at the index").boundingBox())!.height === before[1], before);
  await shot(page, "button");

  // Keep the files
  await edit("write lookup.ts");
  check("the dialog says what the agent will know", (await page.locator(id("back-agent")).getAttribute("data-value")) === "same");
  check("the files stay at first", await page.locator(`${id("back-files")}[data-value=keep]`).isChecked() && (await page.locator(id("back-list")).count()) === 0);
  await shot(page, "keep");
  await page.keyboard.press("Escape");
  await gone();
  check("closing it changes nothing", (await mine()).length === 4 && (await page.inputValue(box)) === "");
  await page.fill(box, "half a thought");
  await edit("write lookup.ts");
  await page.click(id("back-go"));
  await gone();
  await until("the message has left the chat", async () => (await mine()).length === 3);
  check("its text is in the box again, above what was there", (await page.inputValue(box)) === "write lookup.ts new\n\nhalf a thought", await page.inputValue(box));
  check("the files stay as they are", readFileSync(join(acme, "lookup.ts"), "utf8") === "new\n");

  // Put them back
  await page.fill(box, "");
  writeFileSync(join(acme, "mine.ts"), "// by hand\n");
  await edit("write orders.ts");
  await page.click(`${id("back-files")}[data-value=put]`);
  const list = (await page.locator(`${id("back-list")} li`).allTextContents()).join(" | ");
  check("the dialog lists the files", list === "lookup.tsIs deleted | mine.tsIs deleted | orders.tsChanges back", list);
  check("it says what gets lost", (await page.locator(id("back-warning")).count()) === 1);
  await shot(page, "put");
  writeFileSync(join(acme, "late.ts"), "// just now\n");
  await page.click(id("back-go"));
  await until("the new list is there", async () => (await page.locator(`${id("back-list")} li`).count()) === 4);
  check("files that changed meanwhile stop it", ((await page.locator(id("back-error")).textContent()) ?? "").includes("changed since") && existsSync(join(acme, "late.ts")) && (await mine()).length === 3);
  await shot(page, "changed");
  await page.click(id("back-go"));
  await gone();
  await until("the chat is shorter", async () => (await mine()).length === 2);
  check("the files are as they were", readFileSync(join(acme, "orders.ts"), "utf8") === "export const orders = [];\n" && ["lookup.ts", "mine.ts", "late.ts"].every((file) => !existsSync(join(acme, file))));
  await page.locator(".row.notice", { hasText: "ADE put 4 files back" }).waitFor();
  await shot(page, "after");
  await page.fill(box, "remember");
  await page.press(box, "Enter");
  await until("the agent answers", async () => (await last()) === "Make the orders report faster / Look at the index first");
  await isDone();
  check("the agent knows only what came before", true);

  // The chat is the same after a start of the app.
  const rows = await page.locator(id("row")).allTextContents();
  await page.reload();
  await page.locator(".transcript .row.text").first().waitFor();
  await until("the chat is there again", async () => JSON.stringify(await page.locator(id("row")).allTextContents()) === JSON.stringify(rows));
  check("it stays like that", true);

  // Without Git, and the first message
  await start("Plan the week", plain);
  await edit("Plan the week");
  check("without Git, it says why the files stay", ((await page.locator(id("back-why")).textContent()) ?? "").includes("no Git") && (await page.locator(id("back-files")).count()) === 0);
  check("the first message begins anew", (await page.locator(id("back-agent")).getAttribute("data-value")) === "new");
  await page.click(id("back-go"));
  await gone();
  await until("the chat is empty", async () => (await page.locator(id("row")).count()) === 0);
  await shot(page, "empty");
  check("the box has the message", (await page.inputValue(box)) === "Plan the week");
  await page.press(box, "Enter");
  await until("it goes on from there", async () => (await last()) === "You said: Plan the week");

  // While the agent works
  await page.fill(box, "slow");
  await page.press(box, "Enter");
  await until("the agent works", async () => (await page.locator(".session[aria-current] .status").textContent()) !== "Done");
  check("no message can be edited while the agent works", (await page.locator(id("edit-from-here")).count()) === 0);
  check("the page has no errors", errors.length === 0, errors);
} catch (error) {
  check("the run finished", false, String(error));
} finally {
  await app?.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
