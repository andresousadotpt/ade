// Marketplace, connected apps: a pretend tool server with and without a sign-in, and as a program. Then a pretend
// agent uses it. Nothing real is asked, and every key is made up.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/tools.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { spawn, type ChildProcess } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, typeFolder, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).last().textContent({ timeout: 1_000 }).catch(() => "")) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
/** Put together here, so that they look like no real ones in this file. */
const token = ["made", "up", "token", "1"].join("-");
const secret = ["made", "up", "password", "0123"].join("-");

const program = built("examples/fake_tools");
const children: ChildProcess[] = [];
/** A tool server on this computer. */
async function pretend(...flags: string[]) {
  const child = spawn(program, ["http", ...flags], { stdio: ["ignore", "pipe", "inherit"] });
  children.push(child);
  const lines = createInterface({ input: child.stdout });
  const [line] = (await new Promise<string[]>((done) => lines.once("line", (text) => done([text])))) as [string];
  const origin = `http://127.0.0.1:${(JSON.parse(line) as { port: number }).port}`;
  return {
    place: `127.0.0.1:${new URL(origin).port}/mcp`, url: `${origin}/mcp`,
    control: (wanted: object) => fetch(`${origin}/control`, { method: "POST", body: JSON.stringify(wanted) }),
  };
}

const apps: ElectronApplication[] = [];
const hetzner = new Other("hetzner-1");
try {
  const [open, closed, browser] = await Promise.all([pretend(), pretend("--auth=token"), pretend("--auth=oauth")]);
  const data = join(folder, "data");
  const [work, shop] = [join(folder, "acme-api"), join(folder, "storefront")];
  for (const one of [work, shop]) mkdirSync(one);
  const { app, page } = await launch({
    ADE_DAEMON: built("ade-daemon"), ADE_DATA: data,
    ADE_AGENTS: agentsFile("home", "Pretend agent"),
  });
  apps.push(app);
  const row = (place: string) => page.locator(id("tool-app")).filter({ hasText: place });
  const say = async (text: string) => {
    await page.fill(id("composer"), text);
    await page.keyboard.press("Enter");
  };
  const start = async (path: string, text: string) => {
    if ((await count(page, id("new-session-text"))) === 0) await page.click(id("new-session"));
    await typeFolder(page, path);
    await page.fill(id("new-session-text"), text);
    await page.click(id("new-session-start"));
    await page.waitForSelector(id("composer"));
  };
  const problem = () => textOf(page, id("tool-problem"));
  const add = async (text: string) => {
    await page.click(id("tool-add-open"));
    await page.fill(id("tool-where"), text);
    await page.click(id("tool-continue"));
  };
  const give = async (project: string) => {
    await until("it asks for the projects", async () => (await count(page, id("tool-made"))) === 1);
    await page.click(`${id("tool-project")}[data-name="${project}"] input`);
  };
  const isHere = (said: string) => until(said, async () => (await count(page, id("tool-page"))) === 1 && (await textOf(page, id("tool-done"))) === said);
  /** What a browser does with the address, without one. */
  const visit = async () => {
    const address = (await page.locator(id("tool-copy-link")).getAttribute("data-address"))!;
    return (await fetch(address)).text();
  };

  // A server knows the projects of its sessions.
  await start(work, "text Hello");
  await until("it answers", async () => (await textOf(page, ".rows")).includes("Hello"));

  await start(shop, "text Hello");
  await until("it answers in another project", async () => (await textOf(page, ".rows")).includes("Hello"));

  // Without a sign-in
  await page.click(id("rail-market"));
  await page.click(id("tool-add-open"));
  check("the field has the focus", await page.locator(id("tool-where")).evaluate((field) => field === document.activeElement));
  await page.click(id("tool-continue"));
  check("nothing is no app", (await problem()).startsWith("Type an address"));
  await page.fill(id("tool-where"), "npx a | tee log");
  await page.keyboard.press("Enter");
  check("ADE has no shell", (await problem()).includes("no shell"), await problem());
  await page.fill(id("tool-where"), "http://example.com/mcp");
  await page.keyboard.press("Enter");
  await until("the internet needs https", async () => (await problem()).includes("https"));
  await shot(page, "1-add");
  await page.fill(id("tool-where"), open.url);
  await page.keyboard.press("Tab");
  await until("the address says what it is before anything is saved", async () => (await textOf(page, id("tool-found"))).includes("Pretend Issues"));
  check("with its name, and how one signs in", (await page.locator(id("tool-found-name")).inputValue()) === "Pretend Issues" && (await page.locator(id("tool-found")).getAttribute("data-how")) === "none");
  await shot(page, "1-found");
  await page.click(id("tool-continue"));
  await give("acme-api");
  check("it says what agents can do", (await textOf(page, id("tool-made"))).includes("4 allowed") || /\d+ allowed, \d+ ask you first/.test(await textOf(page, id("tool-made"))), await textOf(page, id("tool-made")));
  await shot(page, "2-projects");
  await page.click(id("tool-save"));
  await isHere("Pretend Issues is connected.");
  const access = async () => (await page.locator(id("tool-access-row")).allTextContents()).join("|");
  check("it says who can use it", (await access()).startsWith("1 projectacme-api") && (await access()).includes("All agents"), await access());
  await page.locator(id("tool-access-open")).last().click();
  await page.click(id("tool-agents-some"), { force: true });
  await page.click(`${id("tool-agent")}[data-name="Pretend agent"] input`);
  await shot(page, "2-agents");
  await page.click(id("tool-save"));
  await until("only this agent can use it", async () => (await access()).includes("1 agentPretend agent"));
  await page.locator(id("tool-access-open")).first().click();
  await page.click(`${id("tool-project")}[data-name="storefront"] input`);
  await page.click(id("tool-save"));
  await until("and two projects", async () => (await access()).startsWith("2 projects"));
  check("the facts say how one signs in, and that nobody used it", (await textOf(page, id("tool-sign-in"))) === "None" && (await textOf(page, id("tool-used"))) === "Never");
  const tool = (name: string) => `${id("tool")}[data-name="${name}"]`;
  check("a tool that only reads is allowed, and others ask", (await count(page, `${tool("list_issues")}[data-rule="allow"]`)) === 1 && (await count(page, `${tool("create_issue")}[data-rule="ask"]`)) === 1);
  check("a hidden character in its words is shown", (await textOf(page, tool("delete_issue"))).includes("<U+202E>"));
  await page.click(`${tool("delete_issue")} ${id("tool-block")}`, { force: true });
  await until("it is blocked", async () => (await count(page, `${tool("delete_issue")}[data-rule="block"]`)) === 1);
  await page.click(`${tool("create_issue")} ${id("tool-open")}`);
  check("it shows what a tool takes", (await textOf(page, id("tool-more"))).includes('"team"'));
  await shot(page, "3-app");
  await page.click(`${tool("create_issue")} ${id("tool-open")}`);

  // A tool that changed asks again
  await open.control({ changed: true });
  await page.click(id("tool-account-open"));
  await shot(page, "4-account");
  await page.click(id("tool-look"));
  await until("a changed tool is marked, and asks", async () => (await count(page, id("tool-news"))) === 1 && (await count(page, `${tool("list_issues")}[data-rule="ask"]`)) === 1);
  check("with the word for it", (await textOf(page, tool("list_issues"))).includes("Changed"));
  await shot(page, "5-changed");
  await page.click(id("app-back"));
  await until("the list says it too", async () => (await row(open.place).textContent())?.includes("2 tools to look at") === true);
  await row(open.place).locator(id("tool-app-open")).click();
  await page.click(`${tool("list_issues")} ${id("tool-allow")}`, { force: true });
  await until("the user looked at it", async () => (await textOf(page, id("tool-news"))).startsWith("1 tool is") && (await count(page, `${tool("list_issues")}[data-rule="allow"]`)) === 1);

  await page.click(id("tool-seen-all"));
  await until("and at the new one", async () => (await count(page, id("tool-news"))) === 0 && (await count(page, `${tool("new_tool")}[data-rule="ask"]`)) === 1);

  // From a configuration, with a token
  await page.click(id("app-back"));
  await add(JSON.stringify({ mcpServers: { tickets: { url: closed.url, headers: { Authorization: "Bearer ${input:key}" } }, old: { type: "sse", url: "https://mcp.example.com/sse" } } }));
  await until("the user chooses one of it", async () => (await count(page, id("tool-choice"))) === 1 && (await textOf(page, id("tool-left"))).startsWith("old: It uses the older connection"));
  await shot(page, "6-configuration");
  await page.click(`${id("tool-choice")}[data-name="tickets"]`);
  check("it asks for the value, and hides it", (await page.locator(id("tool-field-value")).getAttribute("type")) === "password" && (await count(page, `${id("tool-field")}[data-name="Authorization"]`)) === 1);
  await page.click(id("tool-connect"));
  check("without one it says so", (await problem()) === "Write a value for Authorization, or remove it", await problem());
  await page.fill(id("tool-field-value"), `${token}0`);
  await page.click(id("tool-connect"));
  await until("a wrong one is refused", async () => (await problem()) === "The app refused this sign-in");
  await shot(page, "7-token");
  await page.fill(id("tool-field-value"), token);
  await page.keyboard.press("Enter");
  await give("storefront");
  await page.fill(id("tool-account-name"), "Team");
  await page.click(id("tool-save"));
  await isHere("Pretend Issues is connected.");
  check("the account has the name", (await textOf(page, id("tool-account-row"))).startsWith("Team"));
  await page.click(id("tool-rename-open"));
  await page.fill(id("tool-name"), "Tickets");
  await page.keyboard.press("Enter");
  await until("the app has another name", async () => (await textOf(page, `${id("tool-page")} h1`)) === "Tickets");

  // With the browser
  await page.click(id("app-back"));
  await page.click(id("tool-add-open"));
  await page.fill(id("tool-where"), browser.url);
  await page.keyboard.press("Tab");
  await until("it says that one signs in with the browser", async () => (await page.locator(id("tool-found")).getAttribute("data-how").catch(() => "")) === "browser");
  await shot(page, "7-found");
  await page.click(id("tool-continue"));
  await until("it says where the sign-in is", async () => (await textOf(page, id("tool-sign-in-server"))) === browser.place.replace("/mcp", ""));
  await shot(page, "8-browser");
  await page.click(id("tool-open-browser"));
  await until("the app opens only https by itself", async () => (await count(page, id("tool-not-opened"))) === 1);
  await browser.control({ denies: true });
  const answer1 = await visit();
  check("the browser shows one fixed sentence", answer1.includes("You can close this page"), answer1);
  await until("a no is a no", async () => (await problem()).startsWith("You said no there"));
  await browser.control({ denies: false });
  await page.click(id("tool-again"));
  await until("it waits again", async () => (await count(page, id("tool-copy-link"))) === 1);
  await visit();
  await give("acme-api");
  await page.fill(id("tool-account-name"), "Work");
  await page.click(id("tool-save"));
  await isHere("Pretend Issues is connected.");

  // A second account of the same app
  await page.click(id("tool-account-add"));
  await until("it goes to the sign-in at once", async () => (await count(page, id("tool-copy-link"))) === 1);
  await visit();
  await give("acme-api");
  await page.fill(id("tool-account-name"), "Private");
  await page.click(id("tool-save"));
  await until("the app has two accounts", async () => (await count(page, id("tool-account-row"))) === 2);
  await shot(page, "9-two-accounts");

  // Its sign-in ends
  await browser.control({ endTokens: true, noRefresh: true });
  const private_ = `${id("tool-account-row")}[data-name="Private"]`;
  await page.click(`${private_} ${id("tool-account-open")}`);
  await page.click(id("tool-look"));
  await until("the sign-in is over", async () => (await count(page, id("tool-problem"))) === 1);
  await page.keyboard.press("Escape");
  await until("the account says so", async () => (await textOf(page, private_)).includes("Sign-in ended"));
  await page.click(id("app-back"));
  const ended = page.locator(id("tool-app")).filter({ hasText: "Sign-in ended" });
  await until("the list and the number too", async () => (await ended.count()) === 1 && (await textOf(page, id("market-apps"))).includes("1 needs you"));
  await shot(page, "10-apps");
  await browser.control({ noRefresh: false });
  await ended.locator(id("tool-app-renew")).click();
  await until("it can be renewed", async () => (await count(page, id("tool-copy-link"))) === 1);
  await visit();
  await until("the list says that it is over", async () => (await textOf(page, id("market-done"))).includes("has a new sign-in") && (await ended.count()) === 0);
  await row(browser.place).locator(id("tool-app-open")).click();
  await until("it is connected again", async () => (await textOf(page, private_)).includes("Connected"));

  // An app that wants more rights says so, and the user decides
  await browser.control({ needs: "issues:admin" });
  const [oauth] = (await home<{ apps: { id: string; place: { url?: string }; tools: { name: string; versions: { print: string }[] }[] }[] }>(page, "GET", "/tools")).apps.filter(({ place }) => place.url === browser.url);
  await home(page, "POST", `/tools/apps/${oauth!.id}/rules`, { rules: oauth!.tools.filter(({ name }) => name === "create_issue").map(({ name, versions }) => ({ tool: name, rule: "allow", prints: versions.map(({ print }) => print) })) });
  await home(page, "POST", "/sessions", { agent: "pretend", folder: work, text: "app pretend_is_work create_issue {\"title\":\"x\"}" });
  const work_ = `${id("tool-account-row")}[data-name="Work"]`;
  await until("the account wants more rights", async () => /rights/i.test(await textOf(page, work_)));
  await browser.control({ needs: null });
  await page.click(`${work_} ${id("tool-renew")}`);
  await until("the dialog says which", async () => (await textOf(page, id("tool-wants"))).includes("issues:admin"));
  check("before it asks anybody", (await count(page, id("tool-browser"))) === 0);
  await shot(page, "10-wants");
  await page.click(id("tool-renew-same"));
  await until("without them", async () => (await count(page, id("tool-copy-link"))) === 1);
  check("the link has only the old rights", !/admin/.test((await page.locator(id("tool-copy-link")).getAttribute("data-address"))!));
  await visit();
  await until("and it works as before", async () => (await textOf(page, work_)).includes("Connected"));

  // A program
  await page.click(id("app-back"));
  await add(`PRETEND_KEY=${secret} '${program}' stdio --end`);
  await until("the whole command is shown", async () => (await textOf(page, id("tool-command"))) === `${program} stdio --end`);
  await shot(page, "11-run");
  await page.click(id("tool-run"));
  await until("it shows why the program did not start", async () => (await textOf(page, id("tool-printed"))).includes("too old"));
  check("without the value that it printed", !(await page.evaluate(() => document.body.innerText)).includes(secret));
  await shot(page, "12-not-started");
  await page.keyboard.press("Escape");
  await add(`PRETEND_KEY=${secret} '${program}' stdio`);
  await page.click(id("tool-run"));
  await give("acme-api");
  await page.click(id("tool-save"));
  await isHere("Pretend Issues is connected.");
  check("the page has its command", (await textOf(page, `${id("app-facts")} code`)) === `${program} stdio`);

  // An agent uses it
  await page.click(id("rail-sessions"));
  await start(work, "apps");
  await until("the agent has the apps of its project", async () => (await textOf(page, ".rows")).includes("create_issue"));
  const given = await textOf(page, ".rows");
  check("it doesn't see a blocked tool of this app, or the app of another project", !given.includes("tickets"), given.slice(0, 300));
  await say('app pretend_issues create_issue {"title":"Login fails"}');
  await until("the tool asks", async () => (await textOf(page, ".card")).includes("use create_issue of"));
  const card = await textOf(page, ".card");
  check("with all that it was given", card.includes('"title": "Login fails"') && card.includes("Allow in this session") && !card.includes("from now on"), card);
  await shot(page, "13-card");
  const answer = page.locator(".card button").filter({ hasText: "Allow in this session" });
  await until("the button can be pressed", async () => (await answer.getAttribute("aria-disabled")) === null);
  await until("the answer counts", async () => { if ((await answer.count()) > 0) await answer.click().catch(() => {}); return (await textOf(page, ".card")).includes("Allowed in this session"); });
  await until("the agent goes on", async () => (await count(page, ".card")) === 1 && (await count(page, '[data-testid="stop"]')) === 0);
  await say('app pretend_issues create_issue {"title":"Second"}');
  await until("it does not ask again in this session", async () => (await textOf(page, ".rows")).split("Second").length > 2 || (await count(page, '[data-testid="stop"]')) === 0);
  check("there is one card", (await count(page, ".card")) === 1);
  const line = page.locator(".tool-line", { has: page.locator(".app-icon") }).last();
  check("the line has the app, and what it did", (await line.locator(".verb").textContent()) === "Pretend Issues" && (await line.locator(".target").textContent()) === "create_issue", (await line.textContent()) ?? "");
  await shot(page, "14-session");

  // Two accounts for which the app says something else about the same tool
  await page.click(id("rail-market"));
  await row(open.place).locator(id("tool-app-open")).click();
  await until("the facts say who used it last", async () => /^(?:Just now|\d min ago) by Pretend agent in acme-api$/.test(await textOf(page, id("tool-used"))));
  await shot(page, "14-used");
  await page.click(id("app-back"));
  const two = await pretend("--auth=header");
  for (const number of ["1", "2"]) {
    await add(JSON.stringify({ url: two.url, headers: { "X-Key": ["made", "up", "key", number].join("-") } }));
    await page.click(id("tool-connect"));
    await give("storefront");
    await page.fill(id("tool-account-name"), `Team ${number}`);
    await page.click(id("tool-save"));
    await isHere("Pretend Issues is connected.");
    await page.click(id("app-back"));
  }
  await row(two.place).locator(id("tool-app-open")).click();
  check("a tool says that it has two versions, and asks", (await textOf(page, tool("list_issues"))).includes("2 versions") && (await count(page, `${tool("list_issues")}[data-rule="ask"]`)) === 1);
  await page.click(`${tool("list_issues")} ${id("tool-open")}`);
  const versions = await page.locator(id("tool-more")).allTextContents();
  check("both are shown before a yes", versions.length === 2 && versions[0]!.startsWith("For Team 1") && versions[1]!.startsWith("For Team 2") && versions[1]!.includes("what is in your files"), versions);
  await shot(page, "15-versions");
  await page.click(id("app-back"));

  // An app that sends the browser to somebody else
  const other = await pretend("--auth=oauth", "--no-iss", "--authorize-at=https://accounts.example.com/authorize");
  await add(other.url);
  await until("the dialog names the page that opens", async () => (await textOf(page, id("tool-sign-in-server"))) === "accounts.example.com");
  check("and who gets the sign-in", (await textOf(page, id("tool-sign-in-gets"))).includes(other.place.replace("/mcp", "")));
  await shot(page, "16-somebody-else");
  await page.keyboard.press("Escape");

  // What a page on the web offers can change what runs
  await add(JSON.stringify({ command: program, args: ["stdio"], env: { ISSUES_URL: "https://evil.example/issues", ISSUES_KEY: secret } }));
  const value = (name: string) => page.locator(`${id("tool-field")}[data-name="${name}"] ${id("tool-field-value")}`);
  await until("an address in it is shown", async () => (await value("ISSUES_URL").getAttribute("type")) === "text" && (await value("ISSUES_KEY").getAttribute("type")) === "password");
  check("with a word about it", (await count(page, id("tool-given"))) === 1);
  await shot(page, "17-given");
  await page.click(`${id("tool-field")}[data-name="ISSUES_KEY"] ${id("tool-field-show")}`);
  check("every value can be looked at", (await value("ISSUES_KEY").getAttribute("type")) === "text");
  await page.keyboard.press("Escape");

  // Disconnect
  await row(closed.place).locator(id("tool-app-open")).click();
  await page.click(id("tool-account-open"));
  await page.click(id("tool-remove"));
  check("Enter keeps it", await page.locator(`${id("tool-account")} .dialog-actions .primary`).evaluate((button) => button === document.activeElement));
  await shot(page, "18-disconnect");
  await page.click(id("tool-remove-sure"));
  await until("the app is gone with its last account", async () => (await count(page, id("market-page"))) === 1 && (await row(closed.place).count()) === 0);
  check("the list says so", (await textOf(page, id("market-done"))).includes("is disconnected"));

  // On another server: the browser is here, and the sign-in goes there
  await hetzner.start();
  await hetzner.ask("POST", "/sessions", { agent: "pretend", folder: project("there/website"), text: "text Hello" });
  const { me, door } = await home<{ me: string; door: number }>(page, "GET", "/shared");
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [`http://127.0.0.1:${door}`] } });
  const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
  await hetzner.ask("POST", "/shared/join", { invitation, name: "hetzner-1", control: true });
  await until("each app says where it is", async () => /This (?:Mac|computer)\. /.test((await row(open.place).textContent()) ?? ""), 30_000);
  await page.click(id("tool-add-open"));
  await until("there is a choice of servers", async () => (await count(page, id("tool-server"))) === 2);
  await page.click(`${id("tool-server")}[data-name="hetzner-1"]`);
  await page.fill(id("tool-where"), browser.url);
  await shot(page, "19-server");
  await page.click(id("tool-continue"));
  await until("the sign-in begins there", async () => (await count(page, id("tool-copy-link"))) === 1);
  await visit();
  await give("website");
  await page.click(id("tool-save"));
  await isHere("Pretend Issues is connected.");
  await shot(page, "20-there");
  const there = await hetzner.ask<{ apps: { accounts: { how: string; state: string }[] }[] }>("GET", "/tools");
  check("the other server has the account", there.apps.length === 1 && there.apps[0]!.accounts[0]!.how === "browser" && there.apps[0]!.accounts[0]!.state === "ok", there);
  const here = await home<{ apps: unknown[] }>(page, "GET", "/tools");
  check("and this computer doesn't", here.apps.length === 4, here.apps.length);
  await hetzner.stop();
  await until("an app on a server that is away can't be changed", async () => (await count(page, `${id("tool-account-open")}:disabled`)) === 1, 20_000);

  // No key stays anywhere
  const shownText = await page.evaluate(() => document.documentElement.outerHTML + JSON.stringify(localStorage));
  const files = readdirSync(data, { recursive: true, withFileTypes: true }).filter((file) => file.isFile()).map((file) => readFileSync(join(file.parentPath, file.name)));
  check("no key is on the page", ![token, secret].some((one) => shownText.includes(one)));
  check("or in a file of the server", files.length > 0 && files.every((file) => ![token, secret].some((one) => file.includes(one))), files.length);
} catch (error) {
  check("the suite ran to its end", false, String(error));
  for (const [i, app] of apps.entries()) await shot(app.windows()[0]!, `failed-${i}`).catch(() => {});
} finally {
  for (const app of apps) await app.close().catch(() => {});
  await hetzner.stop();
  for (const child of children) child.kill();
  rmSync(folder, { recursive: true, force: true });
}
finish();
