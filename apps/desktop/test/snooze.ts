// Puts a session away until later: the choices, the group in the list, and how it comes back. docs/sessions.md is the contract.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/snooze.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { rmSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, typeFolder, until } from "./harness.ts";
import { agentsFile, home, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
type Session = { id: string; status: string; snoozed: { until: number; since: number } | null };

let app: ElectronApplication | undefined;
try {
  const acme = project("work/acme-api");
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") }));
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  const textOf = async (selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
  const newest = async () => (await home<{ sessions: Session[] }>(page, "GET", "/sessions")).sessions[0];
  const open = async () => {
    await page.click(id("more"));
    await page.click(id("snooze"));
    await page.locator(id("snooze-dialog")).waitFor();
  };

  await page.fill(id("new-session-text"), "ask");
  await typeFolder(page, acme);
  await page.locator(`${id("new-session-start")}:not([disabled])`).click();
  await until("the agent asks", async () => (await newest())?.status === "needs_you" && (await textOf(id("needs-you"))) === "1 needs you");
  const session = (await newest())!;
  const row = id(`session-${session.id}`);

  // Away
  await open();
  check("the choices say when", (await page.locator(id("snooze-choice")).allTextContents()).every((text) => /\d\d:\d\d$/.test(text)));
  await shot(page, "1-snooze");
  await page.fill(id("snooze-time"), "2020-01-01T09:00");
  await page.click(id("snooze-own"));
  await until("a time that is over is none", async () => (await textOf(`${id("snooze-dialog")} [role="alert"]`)) === "This time is over");
  await page.click(`${id("snooze-choice")}[data-value="tomorrow"]`);
  await until("it is in the group", async () => (await textOf(`${id("group-snoozed")} .group-title`)) === "Snoozed1");
  check("the group is closed", (await page.locator(row).count()) === 0);
  check("it needs nobody now", (await textOf(id("needs-you"))) === "");
  check("the chat says until when", /^Snoozed until (\w{3} )?09:00$/.test(await textOf(`${id("snooze-strip")} [role="status"]`)));
  const { until: time } = (await newest())!.snoozed!;
  check("that is tomorrow morning", new Date(time).getHours() === 9 && time - Date.now() < 48 * 3_600_000);
  await page.click(`${id("group-snoozed")} .group-title`);
  check("its row, too", /^Until (\w{3} )?09:00$/.test(await textOf(`${row} .status`)));
  await shot(page, "2-snoozed");

  // Back
  await page.click(id("wake"));
  await until("it is back", async () => (await page.locator(id("group-snoozed")).count()) === 0 && (await textOf(id("needs-you"))) === "1 needs you");
  check("the line is gone", (await page.locator(id("snooze-strip")).count()) === 0);
  await open();
  await page.click(`${id("snooze-choice")}[data-value="hour"]`);
  await until("an hour is an hour", async () => Math.abs(((await newest())?.snoozed?.until ?? 0) - Date.now() - 3_600_000) < 60_000);
  // Closing it gives the keyboard back to its button.
  await page.locator(id("snooze-dialog")).waitFor({ state: "detached" });
  await page.fill(id("composer"), "hello");
  await page.press(id("composer"), "Enter");
  await until("a message brings it back", async () => (await newest())?.snoozed === null && (await page.locator(id("group-snoozed")).count()) === 0);
  await home(page, "POST", `/sessions/${session.id}/snooze`, { until: Date.now() + 1_500 });
  await page.locator(id("group-snoozed")).waitFor();
  await until("so does its time", async () => (await page.locator(id("group-snoozed")).count()) === 0);
  check("the page had no error", errors.length === 0, errors);
} catch (error) {
  check("the run reached its end", false, String(error));
} finally {
  await app?.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
