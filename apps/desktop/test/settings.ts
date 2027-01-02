// The Files panel and Settings, in the built app against the real server with a pretend agent. No real agent is started.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/settings.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { crc32, deflateSync } from "node:zlib";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, sleep, until } from "./harness.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const agents = join(folder, "agents.json");
writeFileSync(agents, JSON.stringify({ pretend: { name: "Pretend agent", command: built("examples/fake_agent"), args: [], askMode: "ask" } }));

// A project with everything that the panel must be careful with.
const shop = join(folder, "acme-api");
const LINES = 20_000;
const put = (path: string, content: string | Buffer) => {
  mkdirSync(join(shop, path, ".."), { recursive: true });
  writeFileSync(join(shop, path), content);
};
/** A black picture. */
function png(width: number, height: number): Buffer {
  const size = Buffer.alloc(13);
  size.writeUInt32BE(width, 0);
  size.writeUInt32BE(height, 4);
  size.set([8, 2], 8);
  const part = (name: string, data: Buffer) => {
    const [length, body, sum] = [Buffer.alloc(4), Buffer.concat([Buffer.from(name), data]), Buffer.alloc(4)];
    length.writeUInt32BE(data.length);
    sum.writeUInt32BE(crc32(body));
    return Buffer.concat([length, body, sum]);
  };
  return Buffer.concat([Buffer.from("89504e470d0a1a0a", "hex"), part("IHDR", size), part("IDAT", deflateSync(Buffer.alloc((width * 3 + 1) * height))), part("IEND", Buffer.alloc(0))]);
}
put("src/reports/orders.ts", `export const first = "\u202Eevil";\r\n${Array.from({ length: LINES - 1 }, (_, i) => `// line ${i + 2}`).join("\n")}\n`);
put("src/<b>bold\u202E.ts", "a strange name\n");
put("src/program.bin", Buffer.from([0, 1, 2, 3, 0, 255]));
put("logo.png", png(40, 20));
put("readme.md", "A shop\n");
put(".gitignore", ".env\n");
writeFileSync(join(folder, "secret.txt"), "out of reach\n");
symlinkSync(join(folder, "secret.txt"), join(shop, "way-out"));
const git = (...args: string[]) => execFileSync("git", ["-C", shop, "-c", "user.name=Example", "-c", "user.email=person@example.com", "-c", "commit.gpgsign=false", ...args], { stdio: "pipe" }).toString();
git("init", "--initial-branch", "main");
git("add", ".");
git("commit", "--message", "Start");

type Made = { id: string; folder: string; branch: string; status: string; changes: { files: number } | null };
/** Asks the server itself, with the page's own right to do so. */
const ask = <T>(page: Page, method: string, path: string, body?: object) => page.evaluate(async ([method, path, body]) => {
  const { url, token } = await window.ade!.connection();
  const response = await fetch(url + path, { method, headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" }, ...(body ? { body: JSON.stringify(body) } : {}) });
  return await response.json() as any;
}, [method, path, body] as const) as Promise<T>;
const sessionOf = async (page: Page, sessionId: string) => (await ask<{ sessions: Made[] }>(page, "GET", "/sessions")).sessions.find((s) => s.id === sessionId)!;
/** A session in a separate copy, whose first turn is over. */
async function make(page: Page, text: string): Promise<Made> {
  const { session } = await ask<{ session: Made }>(page, "POST", "/sessions", { agent: "pretend", folder: shop, text, worktree: true });
  await until(`"${text}" is done`, async () => (await sessionOf(page, session.id)).status === "done", 20_000);
  return sessionOf(page, session.id);
}
const focused = (page: Page) => page.evaluate(() => document.activeElement?.getAttribute("data-testid") ?? document.activeElement?.getAttribute("role"));
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent()) ?? "";
const names = (page: Page) => page.locator(id("file")).evaluateAll((rows) => rows.map((row) => row.querySelector(".file-name")!.textContent));
const active = (page: Page) => page.locator(`${id("file")}[data-active]`).getAttribute("data-path");

let app: ElectronApplication | undefined;
try {
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "data"), ADE_AGENTS: agents }));
  const loaded = () => page.evaluate(() => performance.getEntriesByType("resource").map(({ name }) => name).filter((name) => /\/(files|settings)-/.test(name)).length);
  await sleep(500);
  check("neither part loads before it is opened", (await loaded()) === 0);

  const first = await make(page, "write src/reports/totals.ts new");
  const second = await make(page, "hello clean copy");
  check("the first icon of the rail stays where it was", (await page.locator(id("rail-sessions")).boundingBox())?.y === 44, await page.locator(id("rail-sessions")).boundingBox());

  // Files. The panel opens with Changed when a change is known by then.
  // The page hears about it a moment after the server knows it.
  await until("the page counts the change", async () => (await textOf(page, id(`session-${first.id}`))).includes("+1"));
  await page.click(id(`session-${first.id}`));
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  await page.keyboard.press("Alt+KeyF");
  await page.locator(id("files")).waitFor();
  await until("a new file is in Changed", async () => (await textOf(page, id("file"))) === "totals.tssrc/reports, new");
  check("the tab counts them", (await textOf(page, ".files-panel .tab")) === "Changed 1", await textOf(page, ".files-panel .tab"));
  await page.click("text=All files");
  await until("the folder is listed, without .git", async () => JSON.stringify(await names(page)) === JSON.stringify(["src", ".gitignore", "logo.png", "readme.md", "way-out"]));
  await page.focus('[role="tree"]');
  await page.keyboard.press("ArrowRight");
  await page.locator('[data-path="src/reports"]').waitFor();
  check("a name is plain text with hidden characters visible", (await names(page)).includes("<b>bold<U+202E>.ts"), await names(page));
  for (const key of ["ArrowRight", "ArrowRight"]) await page.keyboard.press(key);
  await page.locator('[data-path="src/reports/orders.ts"]').waitFor();
  await page.keyboard.press("ArrowDown");
  check("the keys go into an open folder", (await active(page)) === "src/reports/orders.ts", await active(page));
  await page.keyboard.press("Enter");
  await until("the file opens, with hidden characters visible", async () => (await textOf(page, `${id("file-view")} .line`)) === '1export const first = "<U+202E>evil";');
  check("the keyboard is in the file", (await focused(page)) === "file-view");
  await page.keyboard.press("End");
  await until("its last line has the right number", async () => (await page.locator(`${id("file-view")} .line`).last().textContent()) === `${LINES}// line ${LINES}`);
  const drawn = await page.locator(`${id("file-view")} .line`).count();
  check("only the lines in view are in the page", drawn < 150, drawn);
  await page.keyboard.press("Escape");
  await until("Escape goes back to the same place in the tree", async () => (await focused(page)) === "tree" && (await active(page)) === "src/reports/orders.ts");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await until("the left key closes the folder", async () => !(await names(page)).includes("orders.ts"));
  await page.click('[data-path="way-out"]', { force: true });
  check("a link is not opened", (await page.locator(id("file-view")).count()) === 0);
  await page.click('[data-path="src/program.bin"]');
  await until("a file that is not text says so", async () => (await textOf(page, id("file-view"))).includes("not text"));
  await page.click(id("file-back"));
  await page.click('[data-path="logo.png"]');
  await until("an image is shown", async () => page.locator(`${id("file-view")} img`).evaluate((e) => (e as HTMLImageElement).naturalWidth > 0).catch(() => false));
  await page.click(id("file-back"));
  await page.click(id("files-search-open"));
  await page.fill(id("files-search"), "orders");
  await until("the search finds a file", async () => (await active(page).catch(() => "")) === "src/reports/orders.ts");
  await page.keyboard.press("Enter");
  await page.locator(id("file-view")).waitFor();
  writeFileSync(join(first.folder, "readme.md"), "changed by hand\n");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await until("Escape closes the search", async () => (await page.locator(id("files-search")).count()) === 0);

  // Settings
  await page.click(id("rail-settings"));
  await page.locator(id("settings")).waitFor();
  check("the tools of the session are away", (await page.locator(id("open-files")).count()) === 0);
  for (const name of ["appearance", "shortcuts", "notifications", "phones", "agents", "projects", "limits", "about", "computer"]) {
    await page.click(id(`settings-${name}`));
    await until(`the page ${name} has something in it`, async () => (await page.locator(id(`settings-${name}`)).getAttribute("aria-current")) !== null && (await page.locator(`${id("settings-page")} :is(${id("setting")}, ${id("phones")}, ${id("project")})`).count()) > 0);
  }
  await page.click(id("settings-agents"));
  await until("the agent that worked is ready", async () => (await textOf(page, `${id("setting")}[data-setting="agent-pretend"]`)).includes("Ready"));
  await shot(page, "agents");
  await page.fill(id("settings-search"), "pretend");
  await until("the search finds it, and how its sessions begin", async () => (await page.locator(`${id("setting")}:is([data-setting="agent-pretend"], [data-setting="begin-pretend"])`).count()) === 2 && (await textOf(page, `${id("settings-page")} header`)).includes("2 settings found"));
  await page.keyboard.press("Escape");
  await page.click(id("find-agents"));
  await until("more of them are in the Marketplace", async () => (await page.locator(id("market-agents-page")).count()) === 1);
  await page.click(id("rail-settings"));
  await page.click(id("settings-computer"));
  const row = (made: Made) => page.locator(id("setting"), { has: page.locator(`[data-path="${made.folder}"]`) });
  await until("both copies are listed", async () => (await page.locator(id("copy-remove")).count()) === 2);
  check("it says which copy has changes that are not committed", ((await row(first).textContent()) ?? "").includes("2 files not committed") && ((await row(second).textContent()) ?? "").includes("Everything is committed"), await page.locator(id("setting")).allTextContents());
  await page.fill(id("settings-search"), "clean copy");
  await until("the search finds a copy by its session", async () => (await page.locator(id("copy-remove")).count()) === 1);
  check("and says how many, by page", (await textOf(page, `${id("settings-page")} header`)).includes("1 setting found, on 1 page") && (await textOf(page, id("settings-computer"))).endsWith("1 found"));
  await page.keyboard.press("Escape");
  check("Escape clears the search first", (await page.inputValue(id("settings-search"))) === "" && (await page.locator(id("settings")).count()) === 1);

  // Deleting a copy
  await row(first).locator(id("copy-remove")).click();
  await page.locator(id("copy-remove-sure")).waitFor();
  const question = await textOf(page, id("copy-question"));
  check("the question says what is lost, and what stays", question.includes("2 files have changes that are not committed") && question.includes("readme.md") && question.includes(`The branch ${first.branch} stays`), question);
  check("the button that keeps it has the focus", (await focused(page)) === "copy-keep");
  await page.keyboard.press("Enter");
  await until("Enter keeps it", async () => (await page.locator(id("copy-question")).count()) === 0);
  check("nothing was deleted", existsSync(first.folder));
  await row(first).locator(id("copy-remove")).click();
  await page.locator(id("copy-remove-sure")).waitFor();
  await page.keyboard.press("Escape");
  await until("Escape closes only the question", async () => (await page.locator(id("copy-question")).count()) === 0 && (await page.locator(id("settings")).count()) === 1);
  // It was clean when the question came, and is not clean at the click.
  await row(second).locator(id("copy-remove")).click();
  await until("a clean copy can go without a loss", async () => (await textOf(page, id("copy-remove-sure"))) === "Delete copy");
  writeFileSync(join(second.folder, "late.txt"), "just written\n");
  await page.click(id("copy-remove-sure"));
  await until("a change that came later is not lost: it asks again", async () => (await textOf(page, id("copy-remove-sure"))) === "Delete and lose 1 file");
  check("and the copy is still there", existsSync(join(second.folder, "late.txt")));
  await page.click(id("copy-keep"));
  await row(first).locator(id("copy-remove")).click();
  await page.locator(id("copy-remove-sure")).waitFor();
  await page.click(id("copy-remove-sure"));
  await until("the copy is gone", async () => !existsSync(first.folder) && (await page.locator(id("copy-remove")).count()) === 1);
  check("its branch is still there, and the page says so", git("branch", "--list", first.branch).includes(first.branch) && (await textOf(page, id("copy-removed"))).includes(`The branch ${first.branch} is still there`));

  // Notifications: the switch is remembered, and a test shows none.
  await app.evaluate(({ Notification }) => { Notification.prototype.show = () => { (globalThis as any).shown = true; }; });
  await page.evaluate(() => (window.ade as any).notify({ sessionId: "s", title: "t", state: "done" }));
  await sleep(200);
  check("no notification comes from a test", (await app.evaluate(() => (globalThis as any).shown)) === undefined);
  await page.click(id("settings-notifications"));
  await page.click(id("notifications-toggle"));
  check("notifications can be turned off", (await textOf(page, id("setting"))).includes("Off") && (await page.evaluate(() => localStorage.getItem("ade:notifications"))) === "off");

  // The text size, and the reading place
  const long = await make(page, `hello ${"many words in one message ".repeat(200)}`);
  await page.click(id("rail-sessions"));
  await page.click(id(`session-${long.id}`));
  const rowCount = async () => (await ask<{ rows: unknown[] }>(page, "GET", `/sessions/${long.id}/rows?limit=200`)).rows.length;
  for (let i = 0; i < 6; i++) {
    const before = await rowCount();
    await page.fill(id("composer"), "tools");
    await page.press(id("composer"), "Enter");
    await until("a turn adds rows", async () => (await rowCount()) > before + 3 && (await sessionOf(page, long.id)).status === "done");
  }
  const place = () => page.evaluate(() => {
    const top = document.querySelector('[data-testid="transcript"]')!.getBoundingClientRect().top;
    const row = [...document.querySelectorAll<HTMLElement>('[data-testid="row"]')].find((e) => e.getBoundingClientRect().bottom > top + 1)!;
    return { index: row.dataset.index, at: row.getBoundingClientRect().top - top, tool: document.querySelector<HTMLElement>(".tool-line")?.offsetHeight, ratio: devicePixelRatio };
  });
  await page.locator(id("transcript")).evaluate((e) => { e.scrollTop = 300; });
  await sleep(300);
  const before = await place();
  // Playwright's own clicks land beside their target in a page with another zoom.
  const press = (name: string) => page.evaluate((name) => document.querySelector<HTMLElement>(`[data-testid="${name}"]`)!.click(), name);
  await press("rail-settings");
  await page.locator(id("settings")).waitFor();
  await press("settings-appearance");
  await page.locator(id("text-size-large")).waitFor({ state: "attached" });
  await press("text-size-large");
  await until("the text gets larger", async () => (await page.evaluate(() => devicePixelRatio)) > before.ratio * 1.1);
  await page.keyboard.press("Escape");
  await page.locator(id("transcript")).waitFor();
  await sleep(300);
  const after = await place();
  check("the chat is at the same row, and its sizes still hold", after.index === before.index && Math.abs(after.at - before.at) <= 2 && after.tool === before.tool, { before, after });
  check("Escape gives the focus back to the gear", (await focused(page)) === "rail-settings", await focused(page));
  await page.reload();
  await page.waitForFunction(() => window.__adeBench?.stats().connected);
  // The page asks for it when it starts, and the window follows a moment later.
  await until("the size is remembered", async () => (await page.evaluate(() => devicePixelRatio)) > before.ratio * 1.1);
  await shot(page, "text-large");
} catch (error) {
  check("the run reached its end", false, String(error));
  const [page] = app?.windows() ?? [];
  if (page) await shot(page, "settings-failed").catch(() => {});
} finally {
  await app?.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
