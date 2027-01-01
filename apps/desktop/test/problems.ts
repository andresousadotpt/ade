// The warning about a disk that is almost full, for two servers with made-up sizes of their disks. Both are real, with a pretend agent.
// No real agent is started, and no real disk is filled.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/problems.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const signs = (page: Page) => count(page, id("rail-problems"));
/** What the sign says. It has no words on screen. */
const sign = async (page: Page) => (await page.locator(id("rail-problems")).getAttribute("aria-label", { timeout: 2_000 }).catch(() => "")) ?? "";

const GB = 1_000_000_000;
type Disk = [device: number, free: number];
/** The free space that a server finds, on the disk of its data and on the one of the copies. */
function disks(name: string) {
  const file = join(folder, `${name}-disks.json`);
  const set = (data: Disk, copies: Disk = data) => {
    writeFileSync(`${file}.new`, JSON.stringify([data, copies].map(([device, free]) => ({ device, free, total: 80 * GB }))));
    renameSync(`${file}.new`, file);
  };
  set([1, 50 * GB]);
  return { file, set };
}
/** A project in Git, so that a session can have a separate copy of it. */
function repository(name: string): string {
  const path = project(name);
  writeFileSync(join(path, "readme.md"), `# ${name}\n`);
  const git = (...args: string[]) => execFileSync("git", ["-C", path, "-c", "user.name=Example", "-c", "user.email=person@example.com", "-c", "commit.gpgsign=false", ...args], { stdio: "pipe" });
  git("init", "--initial-branch", "main");
  git("add", ".");
  git("commit", "--message", "Start");
  return path;
}
type Made = { id: string; folder: string; status: string };
type Ask = <T>(method: string, path: string, body?: object) => Promise<T>;
/** A session in a separate copy, whose first turn is over. */
async function copyOf(ask: Ask, folder: string, text: string): Promise<Made> {
  const { session } = await ask<{ session: Made }>("POST", "/sessions", { agent: "pretend", folder, text, worktree: true });
  const now = async () => (await ask<{ sessions: Made[] }>("GET", "/sessions")).sessions.find(({ id }) => id === session.id)!;
  await until(`"${text}" is done`, async () => (await now()).status === "done", 20_000);
  return now();
}

const [here, there] = [disks("home"), disks("hetzner-1")];
const hetzner = new Other("hetzner-1", undefined, ["--disk-test", there.file]);
let app: ElectronApplication | undefined;
try {
  await hetzner.start();
  const own = { ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home"), ADE_DISK_TEST: here.file };
  let page: Page;
  ({ app, page } = await launch(own));
  let asked: string[] = [];
  const listen = () => page.on("request", (request) => { if (request.method() !== "OPTIONS" && /\/(copies\/space|computer)$/.test(request.url())) asked.push(request.url().replace(/.*:\d+/, "")); });
  listen();
  const { me, door } = await home<{ me: string; door: number }>(page, "GET", "/shared");
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [`http://127.0.0.1:${door}`] } });
  const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
  await hetzner.ask("POST", "/shared/join", { invitation, name: hetzner.name, control: true });
  const ownCopy = await copyOf((...args) => home(page, ...args), repository("acme-api"), "Add a limit");
  const farCopy = await copyOf((...args) => hetzner.ask(...args), repository("storefront"), "Fix the cart");
  await until("the sessions of both servers are in the list", async () => (await count(page, ".session")) === 2, 30_000);
  check("with enough space there is no sign", (await signs(page)) === 0);

  // The first level, on the other server
  there.set([1, 3.2 * GB]);
  await until("a disk that is almost full gives a sign that names the server", async () => (await sign(page)) === "hetzner-1 is almost out of disk space");
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  check("nobody counted the copies for that", asked.length === 0, asked);
  await shot(page, "1-sign");
  await page.click(id("rail-problems"));
  check("the card has the same words", (await count(page, id("problem"))) === 1 && (await textOf(page, `${id("problem")} h3`)) === "hetzner-1 is almost out of disk space");
  check("and how much is left", (await textOf(page, id("problem"))).includes("3.2 GB left. Agents fail once it is full."), await textOf(page, id("problem")));
  await until("now it says how much space the copies use", async () => /^\d+(\.\d)? (bytes|KB|MB)$/.test(await textOf(page, id("problem-space"))));
  check("only that server was asked, once", asked.length === 1 && asked[0] === "/copies/space", asked);
  await shot(page, "2-card");
  await page.click(id("problem-dismiss"));
  check("it can be dismissed in three ways", (await page.locator(id("problem-way")).allTextContents()).join() === "Until it clears,For 1 hour,Until tomorrow");
  await shot(page, "3-dismiss");
  await page.click(id("problem-back"));
  check("and the user can go back", (await count(page, id("problem-copies"))) === 1);

  // Its copies
  await page.click(id("problem-copies"));
  await until("the button opens the copies of that server", async () => (await count(page, id("copy-remove"))) === 1);
  check("on its page", (await textOf(page, `${id("server-page")} h1`)) === "hetzner-1" && (await count(page, id("problems"))) === 0, await textOf(page, `${id("server-page")} h1`));
  check("its copy is there, and not the one of this computer", (await page.locator(id("copy-remove")).getAttribute("data-path")) === farCopy.folder);
  await until("the list is in view", () => page.locator(id("server-copies")).evaluate((e) => { const { top } = e.getBoundingClientRect(); return top >= 0 && top < innerHeight; }));
  await shot(page, "4-copies");
  await page.click(id("copy-remove"));
  await page.locator(id("copy-remove-sure")).waitFor();
  check("the question names the server", (await textOf(page, id("copy-question"))).includes("on hetzner-1"), await textOf(page, id("copy-question")));
  check("nothing is deleted before the answer", existsSync(farCopy.folder));
  await shot(page, "5-delete");
  await page.click(id("copy-remove-sure"));
  await until("then the copy is gone", async () => !existsSync(farCopy.folder) && (await count(page, id("copy-remove"))) === 0);
  check("the copy of this computer is still there", existsSync(ownCopy.folder));
  check("and its session keeps its chat", (await hetzner.sessions()).some(({ id }) => id === farCopy.id));

  asked = [];

  // Both servers, and the worst first
  here.set([1, 0.64 * GB]);
  await until("the sign counts the servers", async () => (await sign(page)) === "2 servers have a problem");
  await page.click(id("rail-problems"));
  check("the card has both, the worst first", (await page.locator(id("problem")).evaluateAll((all) => all.map((one) => (one as HTMLElement).dataset.level))).join() === "urgent,warning");
  check("and the stronger words", (await textOf(page, id("problem"))).includes("has almost no disk space left640 MB left. Agents can fail at any moment."), await textOf(page, id("problem")));
  await until("both are counted", async () => !(await page.locator(id("problem-space")).allTextContents()).includes("Counting"));
  await shot(page, "6-two-servers");
  await page.locator(`${id("problem")}[data-level="urgent"] ${id("problem-dismiss")}`).click();
  await page.click(`${id("problem-way")}[data-value="clears"]`);
  await until("dismissing one leaves the other", async () => (await sign(page)) === "hetzner-1 is almost out of disk space" && (await count(page, id("problem"))) === 1);
  await page.click(id("problem-dismiss"));
  await page.click(`${id("problem-way")}[data-value="hour"]`);
  await until("the sign goes with the last one", async () => (await signs(page)) === 0 && (await count(page, id("problems"))) === 0);

  // What was dismissed
  await page.reload();
  await page.waitForFunction(() => window.__adeBench?.stats().connected);
  await until("both servers are there again", async () => (await count(page, ".session")) === 2);
  check("it stays dismissed in a new page", (await signs(page)) === 0);
  there.set([1, 0.6 * GB]);
  await until("when it gets worse, the stronger warning shows", async () => (await sign(page)) === "hetzner-1 has almost no disk space left");
  await page.click(id("rail-problems"));
  await until("its card is there", async () => (await count(page, id("problem"))) === 1);
  await until("without copies it says so", async () => (await textOf(page, id("problem-space"))) === "There are none");
  await shot(page, "7-worse");
  await page.click(id("rail-problems"));
  await until("another click closes the card", async () => (await count(page, id("problems"))) === 0);
  there.set([1, 5.5 * GB]);
  // It was dismissed for an hour at the weaker level.
  await until("better, but not over: the weaker warning is still dismissed", async () => (await signs(page)) === 0);
  there.set([1, 7 * GB]);
  await until("the server says that it is over", async () => readFileSync(join(folder, "hetzner-1", "problems.json"), "utf8") === "[]");
  there.set([1, 4 * GB]);
  await until("a new problem shows again", async () => (await sign(page)) === "hetzner-1 is almost out of disk space");

  // Two disks. Deleting copies would not help when they are on the other one.
  there.set([1, 4 * GB], [2, 50 * GB]);
  await until("the card says which disk", async () => {
    if ((await count(page, id("problems"))) === 0) await page.click(id("rail-problems"));
    return (await textOf(page, id("problem"))).includes("on the disk with the sessions");
  });
  check("and has no button for the copies", (await count(page, id("problem-copies"))) === 0 && (await count(page, id("problem-space"))) === 0);
  await shot(page, "8-other-disk");
  await page.keyboard.press("Escape");
  await until("Escape closes the card, and the sign has the focus", async () => (await count(page, id("problems"))) === 0 && (await page.evaluate(() => document.activeElement?.getAttribute("data-testid"))) === "rail-problems");

  // A server that is away
  await hetzner.stop();
  await page.reload();
  await page.waitForFunction(() => window.__adeBench?.stats().connected);
  await page.click(id("rail-servers"));
  await until("the other server is known to be away", async () => (await page.locator(`${id("server")}[data-name="hetzner-1"]`).getAttribute("data-state")) === "offline", 30_000);
  check("nothing is said about its disk", (await signs(page)) === 0, await sign(page));
  check("and the list of copies was never asked for without the user", !asked.includes("/computer"), asked);
} finally {
  await app?.close();
  await hetzner.stop();
  hetzner.network?.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
