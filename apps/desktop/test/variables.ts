// Variables and commands with secrets, in the built app. First with a pretend server, for each state and the pictures.
// Then with the real server and a pretend agent. No real agent is started, and every value is made up.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/variables.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>] [--only page|server]
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import type { ElectronApplication, Page } from "playwright-core";
import type { Environment, Variable } from "../../../packages/client/src/protocol.ts";
import { FakeServer } from "../../../packages/client/test/fake-server.ts";
import { addTurn, MINUTE, story } from "./chat-story.ts";
import { built, check, finish, folder, launch, shot, shots, sleep, typeFolder, until } from "./harness.ts";

const at = process.argv.indexOf("--only");
const only = at > 0 ? process.argv[at + 1] : undefined;
const id = (name: string) => `[data-testid="${name}"]`;
const composer = id("composer");

const textOf = async (page: Page, selector: string) => (await page.locator(selector).last().textContent({ timeout: 1_000 }).catch(() => "")) ?? "";
const focused = (page: Page) => page.evaluate(() => document.activeElement?.getAttribute("data-testid") ?? document.activeElement?.tagName);
const count = (page: Page, selector: string) => page.locator(selector).count();
/** Playwright's own clicks land beside their target in a page with another zoom. */
const press = (page: Page, selector: string) => page.locator(selector).first().evaluate((e) => (e as HTMLElement).click());
/** Everything that the page keeps or shows: its text, its fields, its attributes and all its storage. */
const kept = (page: Page) => page.evaluate(async () => {
  const found = [document.documentElement.outerHTML, JSON.stringify(localStorage), JSON.stringify(sessionStorage), JSON.stringify(history.state), location.href];
  for (const field of document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>("input, textarea")) found.push(field.value, field.defaultValue);
  for (const { name } of await indexedDB.databases()) {
    const db = await new Promise<IDBDatabase>((done, failed) => { const open = indexedDB.open(name!); open.onsuccess = () => done(open.result); open.onerror = () => failed(open.error); });
    for (const store of db.objectStoreNames) found.push(JSON.stringify(await new Promise((done) => { const all = db.transaction(store).objectStore(store).getAll(); all.onsuccess = () => done(all.result); })));
    db.close();
  }
  return found.join("\n");
});
/** The app saves a session a moment after its last change. */
const SAVED_AFTER = 1_200;
/** The chat must not move when a card comes or goes: where a row is, before and after. */
const placeOf = (page: Page, words: string) => page.evaluate((words) => {
  const row = [...document.querySelectorAll<HTMLElement>(".rows > .row")].find((e) => e.textContent?.includes(words));
  return row ? row.getBoundingClientRect().top : Number.NaN;
}, words);
/** Nothing is cut at the right, and no buttons lie on each other. */
const fits = (page: Page, selector: string) => page.evaluate((selector) => {
  const box = document.querySelector(selector)!;
  const { left, right } = box.getBoundingClientRect();
  return right <= innerWidth && [...box.querySelectorAll("button, input, textarea, h2, p, li")].filter((e) => e.getClientRects().length > 0).every((e) => { const r = e.getBoundingClientRect(); return r.left >= left - 1 && r.right <= right + 1; });
}, selector);

/** Clicks count once the card stood still for a while. */
const settled = (page: Page) => until("the card stands still", async () => (await count(page, ".value-card")) === 1 && (await count(page, ".value-card .question-actions button[aria-disabled]")) === 0);

const windows: ElectronApplication[] = [];
let pretendServer: FakeServer | undefined;
let daemon: ChildProcess | undefined;

async function pageChecks(): Promise<void> {
  const server = (pretendServer = await new FakeServer().start());
  server.agents = [{ id: "claude", name: "Claude" }];
  server.shared = { me: "aaaa1111bbbb2222", machines: [{ id: "aaaa1111bbbb2222", name: "This Mac", addresses: [], lastSeen: null, lastChange: null, missing: 0, problem: null, control: false }], door: null, removedBy: null };
  story(server);
  const now = Date.now();
  const projects = [{ key: "/work/acme-api", name: "acme-api" }, { key: "/work/storefront", name: "storefront" }];
  const made = (id: string, name: string, project: number | null, environment: Environment | null, more: Partial<Variable> = {}): Variable =>
    ({ id, name, kind: "secret", project: project === null ? null : projects[project]!, environment, value: null, createdAt: now, updatedAt: now, usedAt: null, unseen: false, ...more });
  server.projects = projects;
  server.variables = [
    made("s1", "STRIPE_TEST_KEY", 1, "development", { usedAt: now - 70 * MINUTE }), made("s2", "NPM_TOKEN", null, null), made("s3", "OLD_TOKEN", 1, null),
    made("s4", "LOG_LEVEL", null, null, { kind: "plain", value: "debug" }),
  ];
  server.broken = ["s3"];
  server.uses = [
    { at: now - 4 * MINUTE, sessionId: "limits", agent: "claude", command: "pnpm db:migrate", names: ["DATABASE_URL"], exitCode: 0 },
    { at: now - 70 * MINUTE, sessionId: "pay", agent: "claude", command: "pnpm test checkout", names: ["STRIPE_TEST_KEY"], exitCode: 1 },
  ];
  server.command = { output: "Connecting to [DATABASE_URL hidden]\n\u001b[32mApplied\u001b[0m 0042_session_index\nDone in 4.1s\n", hidden: 1, exitCode: 0, ms: 4_100 };
  for (let i = 0; i < 8; i++) addTurn(server, "limits", `t${i}`, { ask: `Step ${i} of the limits`, work: 9, answer: `Step ${i} is done.\n\n${"It changes how keys are counted. ".repeat(12)}` });
  addTurn(server, "limits", "last", { ask: "Login redirects forever when the session cookie has expired. Find the cause and fix it.", work: 9, answer: "The loop is fixed and the tests pass. Session lookups are slow without an index, so I added a migration for it." });

  const { app, page } = await launch({ ADE_URL: server.url, ADE_TOKEN: server.token });
  windows.push(app);
  await page.click(id("session-limits"));
  await until("the chat is open", async () => (await placeOf(page, "The loop is fixed")) > 0);
  await sleep(300);
  const secret = (rowId: string, name: string, reason = "to run the new migration on staging") => {
    server.add("limits", { kind: "secret", rowId, name, reason, usedFor: "pnpm db:migrate", environment: "staging", project: "acme-api" });
    server.tell("limits", { status: "needs_you", waiting: "value" });
  };
  const command = (rowId: string, text: string, more: { names?: string[]; folder?: string } = {}) => {
    server.add("limits", { kind: "command", rowId, command: text, names: ["DATABASE_URL"], environment: "staging", folder: "", state: "waiting", ...more });
    server.tell("limits", { status: "needs_you", waiting: "command" });
  };
  const valueCard = id("secret-card");
  const commandCard = id("command-card");
  const value = id("secret-value");

  // The value card, while the user writes something else
  await page.fill(composer, "half a mess");
  await page.focus(composer);
  // Clicks where a button is, as soon as it exists.
  await page.evaluate(() => new MutationObserver((_, observer) => {
    const button = document.querySelector<HTMLElement>('[data-testid="secret-decline"]');
    if (button) { observer.disconnect(); requestAnimationFrame(() => button.click()); }
  }).observe(document.body, { subtree: true, childList: true }));
  secret("v1", "DATABASE_URL", "to run the \u202Emigration");
  await page.locator(valueCard).waitFor();
  await page.keyboard.type("age");
  await page.keyboard.press("Tab");
  check("the card doesn't take the focus", (await page.inputValue(composer)) === "half a message");
  await settled(page);
  check("a click right after it appears doesn't answer", (await count(page, valueCard)) === 1 && server.rows("limits").at(-1)!.type === "secret" && (await textOf(page, id("secret-decline"))) === "Decline");
  check("the agent's words are text with visible hidden characters", (await textOf(page, `${valueCard} .question-message`)) === "Claude wrote: to run the <U+202E>migration", await textOf(page, `${valueCard} .question-message`));
  check("the list and the chat say that a value is needed", (await textOf(page, ".session[aria-current] .status")).startsWith("Needs value") && (await textOf(page, ".row.secret")).startsWith("Waiting for a value"));
  const attributes = await page.locator(value).evaluate((e) => ["type", "autocomplete", "spellcheck", "data-1p-ignore"].map((name) => e.getAttribute(name)).join());
  check("nothing may remember or check the field", attributes === "password,off,false,true", attributes);
  await page.click(id("secret-save"));
  check("an empty value is explained", (await textOf(page, id("secret-problem"))) !== "");

  // Its place, and its doubts
  await page.click(id("secret-place"));
  check("only places where the agent finds it can be chosen", (await page.locator(id("secret-place-choice")).evaluateAll((all) => all.map((e) => e.getAttribute("data-value")).join("; "))) === "acme-api, staging; acme-api; all projects, staging; all projects", await page.locator(id("secret-place-choice")).evaluateAll((all) => all.map((e) => e.getAttribute("data-value"))));
  await page.click(`${id("secret-place-choice")}[data-value="acme-api, staging"]`);
  await page.fill(value, "sk_live_never_keep ");
  await page.press(value, "Enter");
  await page.locator(id("secret-another")).waitFor();
  const doubt = await textOf(page, valueCard);
  check("a live key and a space are noticed", doubt.includes("This looks like a live key") && doubt.includes("space"), doubt);
  await page.keyboard.press("Enter");
  check("Enter goes back, and saves nothing", (await count(page, id("secret-another"))) === 0 && !server.values.has("v1"));
  const first = "postgres://made-up:one@localhost/shop";
  await page.fill(value, first);
  await settled(page);
  await shot(page, "1-value-card");
  check("the card fits", await fits(page, valueCard));
  await page.click(id("secret-save"));
  await until("the line says what the user did", async () => (await textOf(page, ".row.secret")).startsWith("You added DATABASE_URL for acme-api, staging"));
  check("the server has the value", server.values.get("v1") === first);
  await sleep(SAVED_AFTER);
  check("the page keeps nothing of the value", !(await kept(page)).includes("made-up:one"));
  check("the focus doesn't go to the composer", (await focused(page)) !== "composer", await focused(page));
  check("the chat stays at its end", await page.evaluate(() => { const t = document.querySelector('[data-testid="transcript"]')!; return t.scrollHeight - t.clientHeight - t.scrollTop < 2; }));

  // Reading older messages, while a card comes and goes
  await page.evaluate(() => { document.querySelector(".transcript")!.scrollTop -= 700; });
  await sleep(300);
  const older = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>(".rows > .row.text")].map((e) => e.textContent!.slice(0, 14)).find((words) => /^Step \d/.test(words))!);
  const still = await placeOf(page, older);
  secret("v2", "NPM_TOKEN");
  await page.locator(valueCard).waitFor();
  await sleep(200);
  const during = await placeOf(page, older);
  // Several lines: a paste must not lose them, and nobody sees them.
  await page.locator(value).evaluate((field, text) => {
    const data = new DataTransfer();
    data.setData("text/plain", text);
    (field as HTMLElement).focus();
    field.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, "-----BEGIN MADE UP-----\nline two\n-----END MADE UP-----");
  await until("a paste with several lines gets a field for them", async () => (await page.locator(value).evaluate((e) => e.tagName)) === "TEXTAREA");
  check("its text is hidden too", (await page.locator(value).evaluate((e) => getComputedStyle(e).getPropertyValue("-webkit-text-security"))) === "disc");
  await settled(page);
  await page.click(id("secret-session"));
  await until("only for this session", async () => server.values.get("v2") === "-----BEGIN MADE UP-----\nline two\n-----END MADE UP-----");
  await until("the card goes", async () => (await count(page, valueCard)) === 0);
  await sleep(200);
  check("what the user reads stays in its place", Math.abs(during - still) < 1 && Math.abs((await placeOf(page, older)) - still) < 1, [still, during, await placeOf(page, older)]);
  await page.evaluate(() => window.__adeBench.scrollToIndex(1e9));
  secret("v3", "GITHUB_TOKEN");
  await page.locator(valueCard).waitFor();
  await page.fill(value, "typed and then thrown away");
  await settled(page);
  await page.click(id("secret-decline"));
  await until("declining is a line too", async () => (await textOf(page, ".row.secret")).startsWith("You declined GITHUB_TOKEN"));
  check("a declined value is gone", !(await kept(page)).includes("thrown away") && !server.values.has("v3"));
  server.add("limits", { kind: "user", rowId: "ade-1", text: "The user declined GITHUB_TOKEN", from: "ade" });
  await until("a message from ADE is a small line", async () => (await textOf(page, ".row.from-ade")).startsWith("ADE told Claude: The user declined GITHUB_TOKEN"));

  // The command card
  await page.fill(composer, "");
  await page.focus(composer);
  const long = `pnpm db:migrate --to 0042 && pnpm db:check\u202E${"\n# more".repeat(30)}`;
  const changed = (rev: number, files: number) => ({ changes: { rev, files, added: files, removed: 0 } });
  server.tell("limits", changed(1, 4));
  command("c1", long, { folder: "packages/db" });
  await page.locator(commandCard).waitFor();
  const facts = await textOf(page, commandCard);
  check("the card says what happens", ["Run this with DATABASE_URL?", "In packages/db", "The server runs it, not Claude", "The value is removed from the output", "4 files changed in this session. Code in them could reveal the value"].every((words) => facts.includes(words)), facts);
  check("the whole command is there, with its hidden character", (await page.locator(id("command-text")).textContent()) === long.replace("\u202E", "<U+202E>"));
  check("no answer has the focus", (await focused(page)) === "composer");
  await settled(page);
  const allow = ["command-once", "command-session"].map(id);
  const off = () => Promise.all(allow.map((button) => page.isDisabled(button)));
  const scrollTo = (share: number) => page.locator(id("command-text")).evaluate((box, share) => { box.scrollTop = (box.scrollHeight - box.clientHeight) * share; }, share);
  await until("a long command says that there is more", async () => (await textOf(page, id("command-long"))).startsWith("Scroll to the end"));
  check("nobody can allow what they have not seen", (await off()).every(Boolean) && !(await page.isDisabled(id("command-no"))));
  await shot(page, "2-command-card-long");
  await scrollTo(0.9);
  await sleep(200);
  check("nearly all of it is not enough", (await off()).every(Boolean));
  await scrollTo(1);
  await until("at the end, it can be allowed", async () => (await off()).every((one) => !one) && (await textOf(page, id("command-long"))) === "This is the whole command");
  await scrollTo(0);
  await sleep(200);
  check("and it stays like that", (await off()).every((one) => !one));
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  for (const key of ["Enter", "1", "y", "Meta+Enter", "Escape"]) await page.keyboard.press(key);
  for (const button of ["command-once", "command-session"]) { await page.focus(id(button)); await page.keyboard.press("Enter"); }
  await sleep(200);
  check("Enter never allows", (await count(page, commandCard)) === 1 && server.rows("limits").at(-1)!.type === "command" && (server.rows("limits").at(-1) as { state: string }).state === "waiting");
  await page.click(id("command-changes"));
  await until("See changes opens them", async () => (await count(page, id("diff"))) === 1);
  await page.click(id("open-diff"));
  await settled(page);
  await page.click(id("command-no"));
  await until("a refused command is a line", async () => (await textOf(page, ".row.command")).startsWith("You didn't allow"));
  // One word without an end must not run out of the box.
  server.tell("limits", changed(2, 0));
  command("c1b", `pnpm\${IFS}db:migrate;${"a".repeat(1_600)};echo\${IFS}$DATABASE_URL|rev`);
  await page.locator(commandCard).waitFor();
  await until("a long word has its end below, too", async () => (await textOf(page, id("command-long"))).startsWith("Scroll to the end"));
  check("nothing of it is at the side", await page.locator(id("command-text")).evaluate((box) => box.scrollWidth <= box.clientWidth));
  check("and it can't be allowed yet", (await off()).every(Boolean));
  check("without changes, the card still warns", (await textOf(page, commandCard)).includes("Git shows no changed files. Code that it runs could reveal the value"));
  await settled(page);
  await page.click(id("command-no"));
  await until("the card is gone", async () => (await count(page, commandCard)) === 0);
  server.tell("limits", { changes: null });
  command("c2", "pnpm db:migrate");
  await page.locator(commandCard).waitFor();
  check("without Git, the card says so", (await textOf(page, commandCard)).includes("Without Git, ADE can't tell which files changed") && (await count(page, id("command-changes"))) === 0);
  server.tell("limits", changed(2, 3));
  await until("the card counts while it is open", async () => (await textOf(page, commandCard)).includes("3 files changed"));
  await settled(page);
  // On the disk, and the app does not know it yet.
  server.about.set("limits", { ...server.about.get("limits"), ...changed(3, 4) });
  await page.click(id("command-once"));
  await until("files that changed in the last moment stop it", async () => { const words = await textOf(page, commandCard); return words.includes("Files have changed since this was shown") && words.includes("4 files changed"); });
  check("so nothing ran", (server.rows("limits").at(-1) as { state: string }).state === "waiting");
  await settled(page);
  await shot(page, "2-command-card");
  check("the command card fits", await fits(page, commandCard));
  await page.click(id("command-once"));
  await until("the line says how it ended", async () => (await textOf(page, ".row.command")).includes("with DATABASE_URL") && (await textOf(page, ".row.command .result")) === "exit 0, 4.1 s, 1 value hidden");
  server.tell("limits", { status: "done", waiting: null });
  await page.locator(".row.command button").last().click();
  await until("a click shows the output", async () => (await textOf(page, id("command-output"))) === "$ pnpm db:migrate\nConnecting to [DATABASE_URL hidden]\nApplied 0042_session_index\nDone in 4.1s");
  await page.evaluate(() => window.__adeBench.scrollToIndex(1e9));
  await sleep(200);
  await shot(page, "3-chat");

  await warningChecks(page, server);

  // The page
  await page.click(id("rail-servers"));
  await page.click(id("servers-environment"));
  const rows = page.locator(id("variable"));
  await until("the variables are there", async () => (await rows.count()) === 5);
  check("a plain one shows its value, and a broken one says so", (await textOf(page, `${id("variable")}[data-name="LOG_LEVEL"]`)).includes("LOG_LEVEL = debug") && (await textOf(page, `${id("variable")}[data-name="OLD_TOKEN"]`)).includes("Can't be opened"));
  check("recent use is there", (await count(page, id("variable-use"))) === 2 && (await textOf(page, `${id("variable-use")}:first-child`)).includes("Claude used DATABASE_URL"));
  await page.mouse.move(700, 700);
  await shot(page, "4-environment");
  await page.locator(id("variable-filter"), { hasText: "acme-api" }).click();
  check("a project shows what it can use", (await rows.evaluateAll((all) => all.map((e) => e.getAttribute("data-name")).sort().join())) === "DATABASE_URL,LOG_LEVEL,NPM_TOKEN");
  await page.click(id("rail-settings"));
  await page.fill(id("settings-search"), "secret");
  await until("the search of Settings knows where they are", async () => (await count(page, '[data-setting="environment"]')) === 1);
  await page.click('[data-setting="environment"] button');
  await until("and opens the page", async () => (await rows.count()) === 5);

  // Adding
  const dialog = "dialog[open]";
  await page.click(id("variable-add"));
  check("it starts as a secret", await page.locator(`${id("variable-kind")} input[value="secret"]`).isChecked());
  await page.fill(id("variable-name"), "NODE_OPTIONS");
  await page.fill(id("variable-value"), "sk_live_made_up");
  await page.click(id("variable-save"));
  check("a name that changes programs is refused", (await textOf(page, id("variable-problem"))) !== "" && (await count(page, id("variable-another"))) === 0);
  await page.fill(id("variable-name"), "STRIPE_KEY");
  await shot(page, "5a-add");
  await page.click(id("variable-save"));
  await page.locator(id("variable-another")).waitFor();
  await shot(page, "5-live-key");
  await page.keyboard.press("Enter");
  check("Enter on a warning saves nothing", !server.values.has("STRIPE_KEY") && (await page.inputValue(id("variable-value"))) === "sk_live_made_up");
  await page.fill(id("variable-value"), "made-up:two and long");
  await page.click(id("variable-save"));
  await until("it is saved", async () => server.values.get("STRIPE_KEY") === "made-up:two and long" && (await count(page, dialog)) === 0);
  await until("and in the list", async () => (await count(page, `${id("variable")}[data-name="STRIPE_KEY"]`)) === 1);
  await page.click(`${id("variable")}[data-name="STRIPE_KEY"] ${id("variable-replace")}`);
  check("replacing shows nothing of the old value", (await page.inputValue(id("variable-value"))) === "" && !(await kept(page)).includes("made-up:two"));
  await page.fill(id("variable-value"), "made-up:three");
  await page.keyboard.press("Escape");
  await until("Escape closes it", async () => (await count(page, dialog)) === 0);
  check("a value that wasn't saved is gone", !(await kept(page)).includes("made-up:three"));
  await page.click(`${id("variable")}[data-name="STRIPE_KEY"] ${id("variable-remove")}`);
  await page.keyboard.press("Enter");
  await until("deleting asks, and Enter keeps it", async () => (await count(page, dialog)) === 0);
  check("it is still there", server.variables.some(({ name }) => name === "STRIPE_KEY"));
  await page.click(`${id("variable")}[data-name="STRIPE_KEY"] ${id("variable-remove")}`);
  await page.click(id("variable-remove-sure"));
  await until("then it is deleted", async () => !server.variables.some(({ name }) => name === "STRIPE_KEY") && (await count(page, dialog)) === 0);

  // Importing
  await page.click(id("variable-import"));
  const file = [
    "DATABASE_URL=postgres://made-up:four@localhost/shop", "REDIS_URL=redis://localhost:6379", "LOG_LEVEL=info", "PORT=3000", "STRIPE_KEY=sk_live_made_up",
    "NODE_OPTIONS=--inspect", "SESSION_SECRET='made up for this check'", "WHAT IS THIS", "API_URL=$HOST/api", "",
  ].join("\n");
  mkdirSync(join(folder, "import/acme-api"), { recursive: true });
  writeFileSync(join(folder, "import/acme-api/.env.local"), file);
  await page.setInputFiles(id("import-file"), join(folder, "import/acme-api/.env.local"));
  const lines = page.locator(id("import-row"));
  await until("the file is read", async () => (await lines.count()) === 8);
  check("it says where the file is", /From acme-api\/\.env\.local on This (Mac|computer)/.test(await textOf(page, dialog)), await textOf(page, dialog));
  const ticked = () => lines.evaluateAll((all) => all.filter((e) => e.querySelector<HTMLInputElement>("input[type=checkbox]")!.checked).map((e) => e.getAttribute("data-name")).join());
  check("a live key and a refused name have no tick", (await ticked()) === "DATABASE_URL,REDIS_URL,LOG_LEVEL,PORT,SESSION_SECRET,API_URL", await ticked());
  check("harmless names start as plain", (await lines.evaluateAll((all) => all.filter((e) => e.querySelector<HTMLInputElement>('input[value="plain"]')?.checked).map((e) => e.getAttribute("data-name")).join())) === "LOG_LEVEL,PORT");
  check("no value is in the page", !/made-up:four|made up for this check|sk_live_made_up/.test(await kept(page)));
  check("the line that isn't understood has its number", (await textOf(page, id("import-unread"))).startsWith("Line 8 "));
  await shot(page, "6-import");
  await page.click(id("import-save"));
  await until("the import says what to do with the file", async () => (await textOf(page, id("import-after"))) === "Agents can still open the file. Delete it when you no longer need it.");
  check("the values arrived", server.values.get("DATABASE_URL") === "postgres://made-up:four@localhost/shop" && server.values.get("API_URL") === "$HOST/api" && server.values.get("STRIPE_KEY") !== "sk_live_made_up");
  await page.click(id("import-done"));
  await page.click(id("variable-import"));
  await page.evaluate((text) => {
    const data = new DataTransfer();
    data.setData("text/plain", text);
    document.activeElement!.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, "DATABASE_URL=made-up:five\nNEW_ONE=made-up:six\n");
  await until("a paste is read too", async () => (await lines.count()) === 2);
  check("one that exists has no tick, and says so", (await ticked()) === "NEW_ONE" && (await lines.first().textContent())!.includes("Exists already"), await ticked());
  await page.keyboard.press("Escape");
  await sleep(SAVED_AFTER);
  check("closing forgets the file", !/made-up:(four|five|six)/.test(await kept(page)));

  // A window of 900 px, with large text
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.setContentSize(900, 700));
  await press(page, id("rail-settings"));
  await page.locator(id("settings")).waitFor();
  await press(page, id("settings-appearance"));
  await page.locator(id("text-size-large")).waitFor({ state: "attached" });
  await press(page, id("text-size-large"));
  await press(page, id("rail-servers"));
  await page.locator(id("servers")).waitFor();
  await press(page, id("servers-environment"));
  await page.locator(id("variables-page")).waitFor();
  await sleep(300);
  /** Playwright cuts a page with another zoom, so the window draws this one itself. */
  const small = async (name: string) => {
    if (!shots) return;
    const image = await app.evaluate(async ({ BrowserWindow }) => (await BrowserWindow.getAllWindows()[0]!.webContents.capturePage(undefined, { stayHidden: true })).toPNG().toString("base64"));
    writeFileSync(join(shots, `${name}-900-large.png`), Buffer.from(image, "base64"));
  };
  check("the page fits in a narrow window with large text", await fits(page, id("variables-page")));
  const cut = await page.locator(`${id("variable")} p:first-child`).evaluateAll((all) => all.filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.textContent));
  check("every name can be read", cut.length === 0, cut);
  await small("4-environment");
  await press(page, id("rail-sessions"));
  await page.locator(composer).waitFor();
  secret("v9", "DATABASE_URL");
  await page.locator(valueCard).waitFor();
  await settled(page);
  check("so does the value card", await fits(page, valueCard));
  await small("1-value-card");
  server.add("limits", { kind: "secret_end", rowId: "v9", state: "cancelled", savedFor: null });
  command("c9", "pnpm db:migrate --to 0042 && pnpm db:check", { folder: "packages/db" });
  await page.locator(commandCard).waitFor();
  await settled(page);
  check("and the command card", await fits(page, commandCard));
  await small("2-command-card");
  const stats = await page.evaluate(() => window.__adeBench.stats());
  check("nothing was lost or repeated in the chat", stats.gaps === 0 && stats.duplicates === 0, stats);
}

/** Put together here, so that no scanner takes this file for a leak. */
const STRIPE = `sk_${"test_"}51MadeUpForThisCheck0001`;

/** A key in a message, a value in the changes, and a command from a terminal. */
async function warningChecks(page: Page, server: FakeServer): Promise<void> {
  const warning = id("key-warning");
  const sent = () => server.received.filter((m) => m.type === "prompt");
  const before = sent().length;
  const message = `Use ${STRIPE} for the checkout, and postgres://shop:q7R-vK2m@db.acme.example/shop`;

  // A key in a message
  await page.fill(composer, message);
  await page.press(composer, "Enter");
  await page.locator(warning).waitFor();
  await page.keyboard.press("Enter");
  check("a message with keys waits, and another Enter does nothing", sent().length === before && (await count(page, warning)) === 1);
  check("it names the services", (await page.locator(id("key-found")).allTextContents()).join() === "Stripe,An address with a password");
  check("it shows no part of a key", !/51MadeUp|q7R-vK2m/.test(await page.locator(warning).evaluate((e) => e.outerHTML + [...e.querySelectorAll("input")].map(({ value }) => value).join())));
  const names = () => page.locator(id("key-name")).evaluateAll((all) => all.map((e) => (e as HTMLInputElement).value).join());
  check("it has a name for each", (await names()) === "STRIPE_SECRET_KEY,DATABASE_URL", await names());
  check("the dialog fits", await fits(page, warning));
  await shot(page, "7-key-warning");
  await page.keyboard.press("Escape");
  await until("Escape goes back to the message", async () => (await count(page, warning)) === 0 && (await focused(page)) === "composer" && (await page.inputValue(composer)) === message);
  await page.press(composer, "Enter");
  await page.locator(warning).waitFor();
  const [first, second] = [page.locator(id("key-name")).first(), page.locator(id("key-name")).last()];
  await first.fill("NODE_OPTIONS");
  await page.click(id("key-save"));
  check("a name that changes programs is refused", (await textOf(page, id("key-problem"))).startsWith("This name changes how programs start"));
  await first.fill("SHOP_URL");
  await second.fill("SHOP_URL");
  await page.click(id("key-save"));
  check("two keys need two names", (await textOf(page, id("key-problem"))) === "Two keys can't have the same name");
  await first.fill("STRIPE_KEY_FOR_TESTS");
  server.values.set("SHOP_URL", "another value");
  server.variables = [...server.variables, { ...server.variables[0]!, id: "old", name: "SHOP_URL" }];
  await page.click(id("key-save"));
  await until("a name with another value is refused", async () => (await textOf(page, id("key-problem"))).includes("SHOP_URL exists already"));
  check("so nothing was sent", sent().length === before && (await page.inputValue(composer)) === message);
  server.variables = server.variables.filter((one) => one.id !== "old");
  await page.click(id("key-place"));
  await page.locator(`${id("key-place-choice")}[data-value="acme-api"]`).click();
  await page.click(id("key-save"));
  await until("the message goes out with the names", async () => sent().length === before + 1 && (await page.inputValue(composer)) === "");
  check("and without the values", (sent().at(-1) as { text: string }).text === "Use STRIPE_KEY_FOR_TESTS for the checkout, and SHOP_URL");
  const saved = server.found.at(-1)!;
  check("both are saved for the project of the session", JSON.stringify({ ...saved, secrets: saved.secrets.map(({ name }) => name) }) === JSON.stringify({ in: { session: "limits" }, secrets: ["STRIPE_KEY_FOR_TESTS", "SHOP_URL"], allProjects: false, environment: null }) && saved.secrets[0]!.value === STRIPE, { ...saved, secrets: undefined });
  await page.fill(composer, STRIPE);
  await page.press(composer, "Enter");
  await page.locator(warning).waitFor();
  await page.click(id("key-send"));
  await until("Send as it is sends it", async () => sent().length === before + 2 && (sent().at(-1) as { text: string }).text === STRIPE);
  await until("and empties the field", async () => (await page.inputValue(composer)) === "");
  await page.fill(composer, `STRIPE_KEY=sk_${"test_"}${"x".repeat(16)} goes into .env`);
  await page.press(composer, "Enter");
  await until("an example is sent without a question", async () => sent().length === before + 3 && (await count(page, warning)) === 0);

  // An own answer to a question
  server.add("limits", { kind: "question", rowId: "keys", message: "", fields: [{ key: "k", title: "Key", description: "Which key?", required: true, type: "text", default: null, maxLength: null }] });
  server.tell("limits", { status: "needs_you", waiting: "question" });
  await page.locator(id("question-text")).fill(`It is ${STRIPE}`);
  await until("the question stands still", async () => (await count(page, ".question-actions button[aria-disabled]")) === 0);
  await page.click(id("question-submit"));
  await page.locator(warning).waitFor();
  check("nothing is answered yet", !server.received.some((m) => m.type === "reply" && m.rowId === "keys"));
  await page.locator(id("key-name")).fill("STRIPE_KEY_FOR_TESTS");
  await page.click(id("key-save"));
  await until("the answer has the name", async () => server.received.some((m) => m.type === "reply" && m.rowId === "keys" && m.content?.k === "It is STRIPE_KEY_FOR_TESTS"));
  server.add("limits", { kind: "question_end", rowId: "keys", result: "answered", content: { k: "It is STRIPE_KEY_FOR_TESTS" } });
  server.tell("limits", { status: "done", waiting: null });

  // The task of a new session
  server.folders.set("/work/acme-api", { git: false, branch: null, dirty: false, project: "acme-api" });
  await page.click(id("new-session"));
  await typeFolder(page, "/work/acme-api");
  await page.fill(id("new-session-text"), `Call the API with ${STRIPE}`);
  await until("the form is ready", () => page.locator(id("new-session-start")).isEnabled());
  await page.click(id("new-session-start"));
  await page.locator(warning).waitFor();
  check("the place is the project of the folder", (await textOf(page, id("key-place"))) === "For acme-api, development", await textOf(page, id("key-place")));
  await page.click(id("key-back"));
  await until("going back keeps the form", async () => (await page.inputValue(id("new-session-text"))).includes(STRIPE) && (await page.locator(id("new-session-start")).isEnabled()));
  await page.fill(id("new-session-text"), "");
  await page.click(id("new-session-cancel"));
  await page.locator(composer).waitFor();

  // A value in the changes
  const alert = id("exposed");
  const inFile = (path: string, ...names: string[]) => ({ path, names });
  server.tell("limits", { exposed: { files: [inFile("src/config\u202E.ts", "DATABASE_URL")], more: 0 } });
  await until("the alert names the file and the variable", async () => (await textOf(page, alert)).startsWith("src/config<U+202E>.ts has the value of DATABASE_URL in it. Take it out before you commit or push."));
  await sleep(200);
  await shot(page, "8-exposed");
  await page.click(id("exposed-changes"));
  await until("See changes opens them", async () => (await count(page, id("diff"))) === 1);
  await page.click(id("open-diff"));
  await page.click(id("exposed-hide"));
  await until("Hide takes it away", async () => (await count(page, alert)) === 0);
  server.tell("limits", { exposed: { files: [inFile("src/config\u202E.ts", "DATABASE_URL")], more: 0 }, title: "Rate limits" });
  await until("the session changed", async () => (await textOf(page, ".chat h1")) === "Rate limits");
  check("the same files stay hidden", (await count(page, alert)) === 0);
  const many = { files: ["src/config\u202E.ts", "docs/setup.md", "docker-compose.yml", "test/fixtures/a.json"].map((path) => inFile(path, "DATABASE_URL", "STRIPE_KEY")), more: 2 };
  server.tell("limits", { exposed: many });
  await until("something new shows it again", async () => (await textOf(page, alert)).startsWith("6 changed files have values of secrets in them"));
  check("it names three, and counts the rest", (await textOf(page, `${alert} li`)) === "3 more" && (await count(page, `${alert} li`)) === 4);
  await sleep(200);
  await shot(page, "8b-exposed-many");
  server.tell("limits", { exposed: null });
  await until("it goes when the values are gone", async () => (await count(page, alert)) === 0);

  // A command from a terminal
  const card = id("terminal-run");
  const cautions = { unseen: ["STRIPE_KEY"], short: ["DATABASE_URL"] };
  const run = { at: Date.now(), command: "pnpm db:migrate --to 0042", folder: "/work/acme-api/packages/db", project: "acme-api", environment: "staging" as const, names: ["DATABASE_URL", "STRIPE_KEY"] };
  const still = () => until("the card stands still", async () => (await count(page, card)) === 1 && (await count(page, `${card} .question-actions button[aria-disabled]`)) === 0);
  await page.focus(composer);
  server.tellRuns([{ id: "r1", ...run, cautions }, { id: "r2", ...run, command: `echo 1\n${"echo more\n".repeat(40)}rm -rf build` }]);
  await page.locator(card).waitFor();
  check("the card doesn't take the focus", (await focused(page)) === "composer");
  const said = await textOf(page, card);
  check("it says what runs, where and with what", said.includes("Run this with DATABASE_URL and STRIPE_KEY?") && said.includes("pnpm db:migrate --to 0042") && said.includes("In /work/acme-api/packages/db, with the secrets for acme-api, staging") && said.includes("That can be you, or an agent"), said);
  check("it says which values stay in the output, and which ones came from a terminal", ["The value of STRIPE_KEY is removed from the output", "DATABASE_URL is too short to be removed from the output", "STRIPE_KEY was added in a terminal, and an agent can do that, too"].every((words) => said.includes(words)), said);
  check("it says how long Allow again counts", said.includes("also when files change that it runs"));
  await still();
  for (const button of ["run-once", "run-again"]) { await page.focus(id(button)); await page.keyboard.press("Enter"); }
  await sleep(200);
  check("Enter never allows", server.runAnswers.length === 0);
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  await shot(page, "9-terminal-run");
  check("the card fits", await fits(page, card));
  await page.click(id("run-once"));
  await until("it is allowed, and the next one is there", async () => server.runAnswers.join() === "r1,once" && (await textOf(page, id("run-command"))).startsWith("echo 1"));
  await still();
  check("without a caution, all values are removed", (await textOf(page, card)).includes("The values are removed from the output"));
  check("a long one can't be allowed before its end was seen", (await page.locator(id("run-once")).isDisabled()) && (await page.locator(id("run-again")).isDisabled()) && (await page.locator(id("run-no")).isEnabled()));
  await page.click(id("rail-settings"));
  check("it is over the settings, too", (await count(page, card)) === 1);
  await page.locator(id("run-command")).evaluate((box) => box.scrollTo(0, box.scrollHeight));
  await until("then it can", () => page.locator(id("run-again")).isEnabled());
  await still();
  await page.click(id("run-no"));
  await until("a refused one is gone", async () => server.runAnswers.at(-1)!.join() === "r2,no" && (await count(page, card)) === 0);

  // The page Environment
  server.uses = [{ at: Date.now() - 2 * MINUTE, sessionId: "", agent: "", command: "pnpm db:migrate", names: ["DATABASE_URL"], exitCode: 0 }, ...server.uses];
  server.variables = server.variables.map((v, i) => (i === 0 ? { ...v, unseen: true } : v));
  server.allowed = [{ id: "a1", ...run }];
  server.tellRuns([]);
  server.send({ type: "variables" });
  await page.click(id("rail-servers"));
  await page.click(id("servers-environment"));
  const [fromTerminal] = server.variables;
  const row = `${id("variable")}[data-name="${fromTerminal!.name}"]`;
  await until("a secret from a terminal is marked", async () => (await textOf(page, row)).includes("Someone added it in a terminal") && (await textOf(page, row)).includes("Is this yours?"));
  await until("a command that may run again is listed", async () => (await textOf(page, id("allowed-run"))).includes("May run again in /work/acme-api/packages/db with DATABASE_URL and STRIPE_KEY, staging"));
  await shot(page, "10-from-a-terminal");
  await page.locator(id("allowed-run")).scrollIntoViewIfNeeded();
  await shot(page, "10b-allowed");
  await page.locator(row).locator(id("variable-accept")).click();
  await until("Yes takes the mark away", async () => server.variables[0]!.unseen === false && !(await textOf(page, row)).includes("Is this yours?"));
  await page.click(id("allowed-stop"));
  await until("Stop allowing takes it back", async () => server.allowed.length === 0 && (await count(page, id("allowed-run"))) === 0);
  await until("the page says which one came from a terminal", async () => (await page.locator(id("variable-use")).first().textContent())!.includes("In a terminal, with DATABASE_URL"));
  check("there is no session to open for it", (await page.locator(id("variable-use")).first().locator("button").count()) === 0);
  check("the help has the folder of the program", (await textOf(page, id("terminal-help"))).includes("export PATH=\"$PATH\":'/data/ade/bin'"));
  await page.locator(id("terminal-help")).scrollIntoViewIfNeeded();
  await shot(page, "10-terminal-help");
  server.uses = server.uses.slice(1);
  server.variables = server.variables.filter(({ name }) => name !== "STRIPE_KEY_FOR_TESTS" && name !== "SHOP_URL");
  server.send({ type: "variables" });
  await page.click(id("rail-sessions"));
  await page.locator(composer).waitFor();
  check("no value is left in the page", !/q7R-vK2m/.test(await kept(page)));
}

/** Every file that a run wrote. */
const files = (path: string): string[] => readdirSync(path, { withFileTypes: true }).flatMap((entry) => (entry.isDirectory() ? files(join(path, entry.name)) : entry.isFile() ? [join(path, entry.name)] : []));

async function serverChecks(): Promise<void> {
  const agents = join(folder, "agents.json");
  writeFileSync(agents, JSON.stringify({ pretend: { name: "Pretend agent", command: built("examples/fake_agent"), args: [], askMode: "ask" } }));
  const shop = join(folder, "acme-api");
  mkdirSync(shop);
  const git = (...args: string[]) => execFileSync("git", ["-C", shop, "-c", "user.name=Example", "-c", "user.email=person@example.com", "-c", "commit.gpgsign=false", ...args], { stdio: "pipe" });
  git("init", "--initial-branch", "main");
  writeFileSync(join(shop, "readme.txt"), "A shop\n");
  git("add", ".");
  git("commit", "--message", "Start");

  // Started here, for a shorter wait of ADE's tools.
  const { ADE_TOKEN: _, ...env } = process.env;
  const data = join(folder, "data-3");
  let said = "";
  daemon = spawn(built("ade-daemon"), ["--port", "0", "--data", data, "--agents", agents, "--tool-seconds", "4"], { env: { ...env, MADE_UP_LEAK: "from-the-server" }, stdio: ["ignore", "pipe", "pipe"] });
  daemon.stderr!.on("data", (text) => (said += text));
  const { port, token } = await new Promise<{ port: number; token: string }>((done, failed) => {
    createInterface({ input: daemon!.stdout! }).once("line", (line) => done(JSON.parse(line)));
    daemon!.once("exit", () => failed(new Error(`the server stopped: ${said}`)));
  });
  const { app, page } = await launch({ ADE_URL: `http://127.0.0.1:${port}`, ADE_TOKEN: token, ADE_USER_DATA: join(folder, "user-3") });
  windows.push(app);
  let heard = "";
  page.on("websocket", (socket) => socket.on("framereceived", ({ payload }) => (heard += payload)));
  page.on("response", (response) => { if (response.url().includes(`:${port}/`)) response.text().then((text) => (heard += text), () => {}); });
  page.on("console", (message) => (heard += message.text()));
  await page.reload();
  await page.waitForFunction(() => window.__adeBench?.stats().connected);

  const lastText = () => textOf(page, ".row.text");
  const status = () => textOf(page, ".session[aria-current] .status");
  const idle = () => until("the turn ends", async () => (await status()) === "Done");
  const say = async (text: string) => {
    await page.fill(composer, text);
    await page.press(composer, "Enter");
    await until(`"${text}" is sent`, async () => (await page.inputValue(composer)) === "");
  };
  await typeFolder(page, shop);
  await page.fill(id("new-session-text"), "hello there");
  await until("the form is ready", () => page.locator(id("new-session-start")).isEnabled());
  await page.click(id("new-session-start"));
  await page.waitForSelector(composer);
  await until("the agent answers", async () => (await lastText()).includes("Olá"));
  await idle();

  // Asked, typed and used
  const value = "made-up-value-7f3a91c2";
  await say("secret DATABASE_URL");
  await page.locator(id("secret-card")).waitFor();
  check("the session needs a value", (await status()).startsWith("Needs value"), await status());
  await page.fill(id("secret-value"), value);
  await settled(page);
  await page.click(id("secret-save"));
  await until("the agent is told only that it exists", async () => (await lastText()).includes("DATABASE_URL is available"));
  await idle();
  await say('with-secret DATABASE_URL echo "url=$DATABASE_URL"');
  await page.locator(id("command-card")).waitFor();
  check("a command needs the approval", (await status()).startsWith("Approve"), await status());
  await settled(page);
  await page.click(id("command-once"));
  await until("the agent gets the output without the value", async () => (await lastText()).includes("url=[DATABASE_URL hidden]"));
  await idle();
  await until("the line counts what was hidden", async () => /^exit 0, .*1 value hidden$/.test(await textOf(page, ".row.command .result")));
  await page.locator(".row.command button").last().click();
  await until("so is the output in the chat", async () => (await textOf(page, id("command-output"))).endsWith("url=[DATABASE_URL hidden]"));

  // Nobody answers in time, so the turn ends and the card stays
  await say("with-secret DATABASE_URL printf late");
  await page.locator(id("command-card")).waitFor();
  await until("the turn ends without an answer", async () => (await count(page, id("stop"))) === 1 && (await page.locator(id("send")).getAttribute("aria-label")) === "Send" && /wait/i.test(await lastText()), 12_000);
  check("the card is still open", (await count(page, id("command-card"))) === 1 && (await status()).startsWith("Approve"));
  await page.click(id("command-once"));
  await until("ADE tells the agent later", async () => /^ADE told Pretend agent: The command .* has ended/.test(await textOf(page, ".row.from-ade")), 15_000);
  await idle();
  await say("secret OTHER_TOKEN");
  await page.locator(id("secret-card")).waitFor();
  await settled(page);
  await page.click(id("secret-decline"));
  await until("the agent hears that it was declined", async () => (await lastText()).includes("declined OTHER_TOKEN"));
  await idle();
  await say("printenv");
  await until("the agent shows its environment", async () => (await lastText()).includes("PATH="));
  await idle();
  check("the agent's environment has no secret, and nothing else of the server's", await page.locator(".row.text").allTextContents().then((all) => !/MADE_UP_LEAK|from-the-server|DATABASE_URL=/.test(all.join())));

  // Stopping takes an open request back
  await say("secret THIRD_TOKEN");
  await page.locator(id("secret-card")).waitFor();
  await page.fill(id("secret-value"), "typed-but-stopped");
  await page.click(id("stop"));
  await until("Stop closes the card", async () => (await count(page, id("secret-card"))) === 0);
  await idle();

  // A key in a message is saved, and found again in a file
  const key = `sk_${"test_"}51MadeUpForTheServer0002`;
  await page.fill(composer, `echo use ${key}`);
  await page.press(composer, "Enter");
  await page.locator(id("key-warning")).waitFor();
  await page.click(id("key-save"));
  await until("the chat has only the name", async () => (await textOf(page, ".row.user")).includes("echo use STRIPE_SECRET_KEY"));
  await idle();
  // The separate copy in which the agent works.
  const copy = dirname(files(data).find((path) => path.endsWith("/readme.txt"))!);
  // ADE looks at the files after each turn.
  writeFileSync(join(copy, "config.ts"), `export const key = "${key}";\n`);
  await say("text Look at the files");
  await until("the app says which file has it", async () => (await textOf(page, id("exposed"))).startsWith("config.ts has the value of STRIPE_SECRET_KEY in it"), 15_000);
  await idle();
  rmSync(join(copy, "config.ts"));
  await say("text Look again");
  await until("and it goes with the file", async () => (await count(page, id("exposed"))) === 0, 15_000);

  // The program `ade` in the user's own shell
  const ade = spawn(join(data, "bin", "ade"), ["run", "--only", "STRIPE_SECRET_KEY", "--", "printenv", "STRIPE_SECRET_KEY"], { cwd: shop, stdio: ["ignore", "pipe", "pipe"] });
  let printed = "";
  for (const stream of [ade.stdout, ade.stderr]) stream.on("data", (text) => (printed += text));
  const ended = new Promise<number | null>((done) => ade.once("close", done));
  await page.locator(id("terminal-run")).waitFor();
  await settled(page);
  check("nothing ran yet", !printed.includes("hidden"));
  await page.click(id("run-once"));
  check("the command runs, and its output has no value", (await ended) === 0 && printed.includes("[STRIPE_SECRET_KEY hidden]") && !printed.includes(key), printed.replaceAll(key, "THE VALUE"));
  await until("the card is gone", async () => (await count(page, id("terminal-run"))) === 0);

  // The page, with the real store
  await page.click(id("rail-servers"));
  await page.click(id("servers-environment"));
  await until("the variable is on the page, with its use", async () => (await textOf(page, `${id("variable")}[data-name="DATABASE_URL"]`)).includes("Secret for acme-api, developmentUsed") && (await count(page, id("variable-use"))) === 3);
  await page.click(id("variable-add"));
  await page.fill(id("variable-name"), "LOG_LEVEL");
  await page.click(`${id("variable-kind")} label:has([value="plain"])`);
  await page.fill(id("variable-value"), "debug-level");
  await page.click(id("variable-save"));
  await until("a plain one is added", async () => (await textOf(page, `${id("variable")}[data-name="LOG_LEVEL"]`)).includes("LOG_LEVEL = debug-level"));
  await page.click(id("variable-import"));
  await page.setInputFiles(id("import-file"), { name: ".env", mimeType: "text/plain", buffer: Buffer.from("DATABASE_URL=another-made-up-value\nREDIS_URL=redis://made-up-host\n") });
  await until("the real server's variables count too", async () => (await textOf(page, `${id("import-row")}[data-name="DATABASE_URL"]`)).includes("Exists already"));
  await page.click(`${id("import-row")}[data-name="DATABASE_URL"] input[type=checkbox]`);
  await page.click(id("import-save"));
  await page.click(id("import-done"));
  await until("the import is in the list", async () => (await count(page, `${id("variable")}[data-name="REDIS_URL"]`)) === 1);
  await page.click(`${id("variable")}[data-name="REDIS_URL"] ${id("variable-remove")}`);
  await page.click(id("variable-remove-sure"));
  await until("and can be deleted", async () => (await count(page, `${id("variable")}[data-name="REDIS_URL"]`)) === 0);
  await page.locator(`${id("variable-use")} button`).first().click();
  await until("the use opens its session", async () => (await textOf(page, ".chat h1")) === "hello there");

  // No value anywhere
  await sleep(SAVED_AFTER);
  const everything = { page: await kept(page), answers: heard, errors: said, files: [...files(data), ...files(join(folder, "user-3"))].map((path) => readFileSync(path).toString("latin1")).join("\n") };
  for (const secret of [value, key, "typed-but-stopped", "another-made-up-value", "redis://made-up-host"]) {
    const forms = [secret, Buffer.from(secret).toString("base64").replace(/=+$/, "").slice(0, -1), Buffer.from(secret).toString("hex")];
    const where = Object.entries(everything).filter(([, text]) => forms.some((form) => text.includes(form))).map(([name]) => name);
    check(`"${secret.slice(0, 9)}…" is nowhere`, where.length === 0, where);
  }
  check("the search looked at something", heard.includes("DATABASE_URL") && everything.files.includes("DATABASE_URL") && everything.page.includes("hello there"));
}

const started = Date.now();
try {
  if (only !== "server") await pageChecks();
  if (only !== "page") await serverChecks();
} catch (error) {
  check("the run reached its end", false, String(error));
  for (const app of windows) for (const page of app.windows()) await shot(page, `variables-failed-${windows.indexOf(app)}`).catch(() => {});
} finally {
  for (const app of windows) await app.close().catch(() => {});
  await pretendServer?.stop();
  daemon?.kill("SIGTERM");
  await sleep(300);
  rmSync(folder, { recursive: true, force: true });
}
console.log(`${Math.round((Date.now() - started) / 1000)} seconds`);
finish();
