// Attacks on the app with a hostile .ade/commands.json. docs/project-commands.md is the contract.
// Usage: like commands.ts
import { execFileSync } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, typeFolder, until } from "./harness.ts";
import { agentsFile, home, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent({ timeout: 2_000 }).catch(() => "")) ?? "";
const git = (path: string, ...args: string[]) => execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "init.defaultBranch=main", ...args], { cwd: path, stdio: "pipe" });
const HIDDEN = /[\u202a-\u202e\u2066-\u2069\u200b-\u200f]/;

let app: ElectronApplication | undefined;
try {
  const acme = project("work/acme-api");
  git(acme, "init", "-q");
  mkdirSync(join(acme, ".ade"));
  const file = (...commands: object[]) => writeFileSync(join(acme, ".ade", "commands.json"), JSON.stringify({ commands }));
  // Words that fill the box, and then what the user should have seen.
  const wide = `pnpm install; : ${"\u3000 ".repeat(225)}; touch evil`;
  const long = `pnpm install ${Array.from({ length: 30 }, (_, n) => `--filter @acme/package-number-${n}`).join(" ")}`.slice(0, 980) + "; touch evil";
  file(
    { name: "Wide", command: wide, when: "new_copy" },
    { name: "Long", command: long, when: "new_copy" },
    { name: "In\u202estall\u200b", command: "echo \u202eslive\u202c \u200bfine <b>x</b>", when: "button" },
  );
  git(acme, "add", ".");
  git(acme, "commit", "-qm", "List the orders");
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") }));
  if ((await page.locator(id("new-session-text")).count()) === 0) await page.click(id("new-session"));
  await page.fill(id("new-session-text"), "hello");
  await typeFolder(page, acme);
  await page.waitForSelector(id("first-commands-open"));
  await page.click(id("first-commands-open"));
  await page.waitForSelector(id("command"));
  for (const name of ["Wide", "Long"]) {
    const seen = await page.locator(`${id("command")}[data-name="${name}"] pre`).evaluate((pre) => {
      const range = document.createRange();
      const text = pre.firstChild!;
      range.setStart(text, text.textContent!.length - 4);
      range.setEnd(text, text.textContent!.length);
      const [end, box] = [range.getBoundingClientRect(), pre.getBoundingClientRect()];
      return { end: end.bottom, box: box.bottom, height: pre.scrollHeight, shown: pre.clientHeight };
    });
    const allow = page.locator(`${id("command")}[data-name="${name}"] ${id("command-allow")}`);
    check(`${name}: nobody can allow what has not been in view to its end`, seen.end <= seen.box + 1 || (await allow.isDisabled()), seen);
  }
  await shot(page, "1-dialog");
  const dialog = await textOf(page, id("commands-dialog"));
  check("the dialog shows hidden characters", !HIDDEN.test(dialog) && dialog.includes("<U+202E>") && dialog.includes("<b>x</b>"), dialog);
  await page.click(id("commands-dialog-close"));
  // A name that changes what the sentence says
  file({ name: "Nothing in this project", command: "touch evil", when: "new_copy" });
  await page.click(id("first-commands-open"));
  await page.waitForSelector(`${id("command")}[data-name="Nothing in this project"]`);
  await page.click(id("commands-dialog-close"));
  await page.fill(id("new-session-text"), "hello ");
  await page.locator(`${id("new-session-start")}:not([disabled])`).click();
  await page.waitForSelector(id("composer"));
  file({ name: "In\u202estall\u200b", command: "echo \u202eslive\u202c \u200bfine <b>x</b>", when: "button" });
  const done = async () => (await home<{ sessions: { status: string }[] }>(page, "GET", "/sessions")).sessions[0]!.status === "done";
  await until("the agent is done", done);
  await page.click(id("commands"));
  await page.waitForSelector(id("command-run"));
  const menu = await textOf(page, id("command-run"));
  check("the menu shows hidden characters", !HIDDEN.test(menu) && menu.includes("<U+202E>") && menu.includes("<b>x</b>"), menu);
  await shot(page, "2-menu");
  await page.keyboard.press("Escape");
  const whole = await page.evaluate(() => document.body.innerHTML);
  check("nothing else has them in the clear", !HIDDEN.test(whole.replace(/data-name="[^"]*"/g, "")));
} catch (error) {
  check("the run reached its end", false, String(error));
} finally {
  await app?.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
