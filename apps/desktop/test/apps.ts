// Marketplace, Apps: several accounts at a pretend GitHub and a pretend GitLab, and through a pretend gh.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/apps.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { chmodSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type IncomingMessage } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent()) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const DAY = 86_400_000;
/** Put together here, so that it looks like no real one in this file. */
const token = (name: string) => ["ghp", name, "0123456789abcdef"].join("_");

type Answer = { body: object; headers?: Record<string, string> };
/** Answers a token with what is known of it, and everyone else with 401. It repeats the token in the error. */
async function pretend(path: string, people: Record<string, Answer>, more: Record<string, object> = {}) {
  const heard: string[] = [];
  let slow: Promise<void> | undefined;
  const server = createServer(async (request: IncomingMessage, response) => {
    const given = request.headers.authorization?.replace("Bearer ", "") ?? "";
    heard.push(given);
    await slow;
    const known = people[given];
    const answer = request.url === path ? known : known && more[request.url!] ? { body: more[request.url!]! } : undefined;
    response.writeHead(answer ? 200 : known ? 404 : 401, { "Content-Type": "application/json", ...answer?.headers });
    response.end(JSON.stringify(answer?.body ?? { message: `no: ${given}` }));
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  return {
    origin: `http://localhost:${(server.address() as AddressInfo).port}`, heard, people,
    hold() {
      let go = () => {};
      slow = new Promise((resolve) => (go = resolve));
      return () => { slow = undefined; go(); };
    },
    end: () => server.close(),
  };
}

const ends = (at: number) => new Date(at).toISOString().replace("T", " ").replace(/\.\d+Z/, " UTC");
const octo = { login: "octo-dev", name: "Octo Dev" };
const [cli, bot, next, lab] = [token("cli"), token("bot"), token("next"), token("lab")];
const github = await pretend("/user", {
  [cli]: { body: octo, headers: { "X-OAuth-Scopes": "gist, read:org, repo, workflow" } },
  [bot]: { body: { login: "acme-bot", name: "acme-bot" }, headers: { "GitHub-Authentication-Token-Expiration": ends(Date.now() + 5.5 * DAY) } },
  [next]: { body: { login: "acme-bot", name: "acme-bot" }, headers: { "GitHub-Authentication-Token-Expiration": ends(Date.now() + 90 * DAY) } },
});
const gitlab = await pretend("/api/v4/user", { [lab]: { body: { username: "octo-dev", name: "octo-dev" } } }, { "/api/v4/personal_access_tokens/self": { scopes: ["read_api"], expires_at: "2099-03-31" } });

/** Only these are found, and not what someone has on this computer. */
const bin = join(folder, "bin");
mkdirSync(bin);
const program = (name: string, text: string) => { writeFileSync(join(bin, name), `#!/bin/sh\n${text}\n`); chmodSync(join(bin, name), 0o755); };
program("gh", "exit 1");
program("glab", "exit 1");

const apps: ElectronApplication[] = [];
try {
  const data = join(folder, "data");
  const { app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: data, ADE_CODE_TEST: github.origin, PATH: `${bin}:${process.env.PATH}` });
  apps.push(app);
  // The pages that it would open.
  await app.evaluate(({ shell }) => {
    const opened: string[] = [];
    (globalThis as { opened?: string[] }).opened = opened;
    shell.openExternal = async (address) => void opened.push(address);
  });
  const opened = () => app.evaluate(() => (globalThis as { opened?: string[] }).opened ?? []);
  const row = (name: string) => `${id("account")}[data-name="${name}"]`;
  const appRow = (name: string) => `${id("app")}[data-name="${name}"]`;

  await page.click(id("rail-market"));
  await until("the marketplace has GitHub and GitLab", async () => (await count(page, id("app"))) === 2 && (await count(page, id("app-connect"))) === 2);
  check("the name of the page has the focus", await page.locator(id("market-apps")).evaluate((item) => item === document.activeElement));
  await shot(page, "1-apps");
  await page.click(`${appRow("github")} ${id("app-open")}`);
  await until("there are no accounts", async () => (await count(page, id("account-none"))) === 1);
  await page.click(id("app-back"));
  check("and nobody was asked", github.heard.length === 0 && gitlab.heard.length === 0);

  // With a token
  await page.click(`${appRow("github")} ${id("app-connect")}`);
  await until("gh is not signed in", async () => (await textOf(page, `${id("account-how")}[data-value="program"]`)).includes("gh is not signed in"));
  check("so the token is chosen", await page.locator(`${id("account-how")}[data-value="token"] input`).isChecked());
  check("and gh can't be", await page.locator(`${id("account-how")}[data-value="program"] input`).isDisabled());
  await page.click(id("account-continue"));
  const head = await page.locator(id("account-connect")).evaluate((dialog) => ({ logo: dialog.querySelector("header > .app-icon")?.getBoundingClientRect().width, wide: dialog.getBoundingClientRect().width, inside: dialog.parentElement === document.body }));
  check("the dialog has the logo of GitHub, and is not inside the page", head.logo === 36 && head.wide === 440 && head.inside, JSON.stringify(head));
  check("the field has the focus, and hides its text", await page.locator(id("account-token")).evaluate((field) => field === document.activeElement && (field as HTMLInputElement).type === "password"));
  await page.click(id("account-connect-sure"));
  check("an empty one is not sent", (await textOf(page, id("account-problem"))) === "Paste a token first" && github.heard.length === 0);
  await page.fill(id("account-token"), token("wrong"));
  await page.keyboard.press("Enter");
  await until("a wrong one is refused", async () => (await textOf(page, id("account-problem"))) === "GitHub refused this sign-in");
  check("the button says what comes next", (await textOf(page, id("account-connect-sure"))) === "Check");
  const go = github.hold();
  await page.fill(id("account-token"), bot);
  await page.keyboard.press("Enter");
  await until("it says that it asks", async () => (await count(page, id("account-checking"))) === 1);
  go();
  await until("it shows who it is", async () => (await textOf(page, id("account-facts"))).includes("signed in as acme-bot"));
  const facts = await textOf(page, id("account-facts"));
  check("and when it ends, and that GitHub doesn't say what it may do", facts.includes("Ends on ") && facts.includes("GitHub doesn't say what this token may do"), facts);
  await page.click(id("account-create"));
  await until("the page for a new token opens with the rights for reading", async () => (await opened()).at(-1)?.startsWith("https://github.com/settings/personal-access-tokens/new?name=ADE&expires_in=90&issues=read") === true);
  await page.fill(id("account-name"), "Robot");
  await shot(page, "2-token");
  await page.click(id("account-connect-sure"));
  await until("it is in the list", async () => (await count(page, row("acme-bot"))) === 1);
  check("the page says so", (await textOf(page, id("account-done"))) === "Robot is connected.");
  check("on the page of GitHub, with its name and its login", (await count(page, `${id("app-page")}[data-name="github"]`)) === 1 && /^Robotacme-bot, github.com, with a token/.test(await textOf(page, row("acme-bot"))), await textOf(page, row("acme-bot")));
  check("it ends soon", (await textOf(page, row("acme-bot"))).includes("Ends in 5 days"));

  // With gh
  program("gh", `[ "$1 $2" = "auth token" ] && echo ${cli}`);
  await page.click(id("account-add"));
  await until("gh is found, and comes first", async () => (await textOf(page, `${id("account-how")}[data-value="program"]`)).includes("signed in as octo-dev") && (await page.locator(`${id("account-how")}[data-value="program"] input`).isChecked()));
  await shot(page, "3-gh");
  await page.click(id("account-continue"));
  await until("it warns of what gh may do", async () => (await count(page, id("account-more"))) === 1);
  const more = await textOf(page, id("account-more"));
  check("with words for each", more.includes("also push and merge") && more.includes("change the workflows") && !more.includes("read:org"), more);
  check("and that agents can use it", (await textOf(page, id("account-facts"))).includes("can run gh too"));
  await shot(page, "4-gh-rights");
  await page.click(id("account-connect-sure"));
  await until("it is in the list too", async () => (await count(page, id("account"))) === 2);

  // A GitLab of one's own
  await page.click(id("app-back"));
  const line = await textOf(page, appRow("github"));
  check("the list says which account needs the user", line.includes("Ends in 5 days") && (await page.locator(id("app-renew")).getAttribute("aria-label")) === "Renew Robot of GitHub" && (await textOf(page, id("market-apps"))).includes("1 needs you"), line);
  await page.click(`${appRow("gitlab")} ${id("app-connect")}`);
  await page.fill(id("account-address"), gitlab.origin);
  check("it waits for the whole address", (await textOf(page, `${id("account-how")}[data-value="program"]`)).includes("when the address is complete"));
  await page.press(id("account-address"), "Tab");
  await until("glab is not signed in there", async () => (await textOf(page, `${id("account-how")}[data-value="program"]`)).includes("glab is not signed in"));
  await shot(page, "5-gitlab");
  await page.click(id("account-continue"));
  await page.fill(id("account-token"), lab);
  await page.click(id("account-connect-sure"));
  await until("a token for reading gives no warning", async () => (await textOf(page, id("account-facts"))).includes("It can read: read_api") && (await count(page, id("account-more"))) === 0);
  check("the day is the one of GitLab", /31.*2099|2099.*31/.test(await textOf(page, id("account-facts"))), await textOf(page, id("account-facts")));
  await page.fill(id("account-token"), `${lab}x`);
  check("another text takes the answer away", (await count(page, id("account-facts"))) === 0 && (await textOf(page, id("account-connect-sure"))) === "Check");
  await page.fill(id("account-token"), lab);
  await page.click(id("account-connect-sure"));
  await until("it says Connect", async () => (await textOf(page, id("account-connect-sure"))) === "Connect");
  await page.click(id("account-connect-sure"));
  await until("it is the only one of GitLab", async () => (await count(page, id("account"))) === 1);
  await page.click(id("app-back"));
  check("each app counts its own", (await textOf(page, appRow("gitlab"))).includes("octo-dev"));
  await shot(page, "6-accounts");

  // The same one again
  await page.click(`${appRow("github")} ${id("app-open")}`);
  await page.click(id("account-add"));
  await until("gh is found again", async () => page.locator(`${id("account-how")}[data-value="program"] input`).isChecked());
  await page.click(id("account-continue"));
  await until("it can be checked", async () => (await textOf(page, id("account-connect-sure"))) === "Connect");
  await page.click(id("account-connect-sure"));
  await until("but not added twice", async () => (await textOf(page, id("account-problem"))) === "This account is here already");
  await page.keyboard.press("Escape");

  // Renew
  await page.click(`${row("acme-bot")} ${id("account-renew")}`);
  await page.fill(id("account-token"), cli);
  await page.click(id("account-renew-sure"));
  await until("a token of someone else is refused", async () => (await textOf(page, id("account-problem"))).startsWith("This token is of another account"));
  await shot(page, "7-renew");
  await page.fill(id("account-token"), next);
  await page.click(id("account-renew-sure"));
  await until("a new one of the same is fine", async () => (await textOf(page, row("acme-bot"))).includes("Connected"));

  // Another name
  await page.click(`${row("octo-dev")} ${id("account-open")}`);
  await page.fill(id("account-name"), "Work");
  await page.click(id("account-rename"));
  await until("it has another name", async () => (await textOf(page, id("account-named"))) === "Saved" && (await textOf(page, row("octo-dev"))).startsWith("Workocto-dev"));
  await page.keyboard.press("Escape");
  await shot(page, "10-github");

  // Disconnect
  await page.click(`${row("acme-bot")} ${id("account-open")}`);
  await shot(page, "8-details");
  await page.click(id("account-remove"));
  check("it says that the token still works there", (await textOf(page, id("account-dialog"))).includes("still works until it ends"));
  await shot(page, "9-disconnect");
  await page.click(id("account-tokens"));
  await until("and opens the page to delete it", async () => (await opened()).at(-1) === "https://github.com/settings/tokens");
  await page.click(id("account-remove-sure"));
  await until("one is left", async () => (await count(page, id("account"))) === 1);
  await page.keyboard.press("Escape");
  await until("Escape closes the marketplace", async () => (await count(page, id("market"))) === 0);

  // No token stays anywhere
  const shownText = await page.evaluate(() => document.documentElement.outerHTML + JSON.stringify(localStorage));
  const files = readdirSync(data, { recursive: true, withFileTypes: true }).filter((file) => file.isFile()).map((file) => readFileSync(join(file.parentPath, file.name)));
  const tokens = [cli, bot, next, lab];
  check("no token is on the page", tokens.every((one) => !shownText.includes(one)));
  check("or in a file of the server", files.length > 0 && files.every((file) => tokens.every((one) => !file.includes(one))), files.length);
  check("each host heard only its own", github.heard.every((one) => one !== lab) && gitlab.heard.every((one) => one === lab || one === ""));
} catch (error) {
  check("the suite ran to its end", false, String(error));
  for (const [i, app] of apps.entries()) await shot(app.windows()[0]!, `failed-${i}`).catch(() => {});
} finally {
  for (const app of apps) await app.close().catch(() => {});
  github.end();
  gitlab.end();
  rmSync(folder, { recursive: true, force: true });
}
finish();
