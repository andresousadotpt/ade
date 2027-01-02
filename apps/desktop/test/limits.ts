// A limit ends the turn: what the chat and the list say, the buttons, and the setting. docs/chat.md is the contract.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/limits.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { rmSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, typeFolder, until } from "./harness.ts";
import { agentsFile, home, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
type Session = { id: string; status: string; limit: { until: number | null; waits: boolean } | null };

let app: ElectronApplication | undefined;
try {
  const acme = project("work/acme-api");
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") }));
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  const newest = async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions[0]!;
  const strip = () => textOf(page, `${id("limit-strip")} [role="status"]`);
  const say = async (text: string) => {
    await page.fill(id("composer"), text);
    await page.keyboard.press("Enter");
  };

  await page.fill(id("new-session-text"), "limit 7200");
  await typeFolder(page, acme);
  await page.locator(`${id("new-session-start")}:not([disabled])`).click();
  await until("the line says when the limit ends", async () => /^The limit ends at (\w{3} )?\d\d:\d\d$/.test(await strip()));
  const session = await newest();
  const row = `${id(`session-${session.id}`)} .status`;
  check("the list says it, too", (await textOf(page, row)) === "Limit reached");
  check("the chat says which limit", (await textOf(page, ".transcript")).includes("Agent at home reached a limit: 5-hour limit reached"));
  await shot(page, "1-limit");

  // It waits, and then it doesn't
  await page.click(id("limit-wait"));
  await until("it waits", async () => (await strip()).startsWith("Continues at "));
  await until("the list says until when", async () => /^Until (\w{3} )?\d\d:\d\d$/.test(await textOf(page, row)));
  await shot(page, "2-waits");
  await page.click(id("limit-rest"));
  await until("it does not wait any more", async () => (await strip()).startsWith("The limit ends at "));

  // At once
  await page.click(id("limit-now"));
  await until("the agent goes on", async () => (await newest()).status === "done" && (await textOf(page, ".transcript")).includes("You said: Go on where you stopped"));
  check("the line is gone", (await page.locator(id("limit-strip")).count()) === 0);
  await shot(page, "3-goes-on");

  // Nobody said when
  await say("limit");
  await until("nobody guesses", async () => (await strip()) === "The agent didn't say when the limit ends");
  check("so it can't wait", (await page.locator(id("limit-wait")).count()) === 0 && (await page.locator(id("limit-now")).count()) === 1);
  await shot(page, "4-no-time");

  // The setting
  await page.click(id("rail-settings"));
  await page.getByRole("button", { name: "Agents and approvals" }).click();
  await until("it is off at first", async () => (await textOf(page, '[data-setting="after-limit"]')).includes("Off"));
  await page.click(id("after-limit-toggle"));
  await until("it is on", async () => (await textOf(page, '[data-setting="after-limit"]')).includes("On"));
  await shot(page, "5-setting");
  await page.click(id("rail-sessions"));
  await say("limit 5");
  await until("it waits by itself", async () => (await newest()).limit?.waits === true);
  await until("and goes on by itself", async () => (await newest()).limit === null && (await newest()).status === "done");
  check("the page had no error", errors.length === 0, errors);
} catch (error) {
  check("the run reached its end", false, String(error));
} finally {
  await app?.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
