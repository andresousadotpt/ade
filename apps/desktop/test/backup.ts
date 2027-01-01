// The page Shared settings: how far each copy is, a backup in a file and in a repository, and restoring it on an empty computer.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/backup.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

type Known = { variables: { name: string; value: string | null; project: { key: string } | null; environment: string | null }[] };
const id = (name: string) => `[data-testid="${name}"]`;
const row = (name: string) => `${id("setting")}[data-setting="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent()) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const SECRET = ["made-up", "database", "one"].join(":");
const git = (...args: string[]) => execFileSync("git", args, { maxBuffer: 64 * 1_024 * 1_024 });
const start = (name: string) => launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, name), ADE_USER_DATA: join(folder, `${name}-user`), ADE_AGENTS: agentsFile(name, "Agent at home") });
/** Whether these bytes have one of these texts. */
const has = (bytes: Buffer, texts: string[]) => texts.filter((text) => bytes.includes(text));
const add = (name: string, value: string, kind: string, project: string | null) => ({ variables: [{ name, value, kind, project, environment: "development" }] });

const hetzner = new Other("hetzner-1");
const apps: ElectronApplication[] = [];
try {
  await hetzner.start();
  const { app, page } = await start("home");
  apps.push(app);
  const work = project("work/acme-api");
  const there = project("hetzner-work/acme-api");
  await home(page, "POST", "/sessions", { agent: "pretend", folder: work, text: "Say hello" });
  await hetzner.ask("POST", "/sessions", { agent: "pretend", folder: there, text: "Say hello" });
  await home(page, "POST", "/variables", add("DATABASE_URL", SECRET, "secret", work));
  await home(page, "POST", "/variables", add("LOG_LEVEL", "debug-at-home", "plain", null));
  await hetzner.ask("POST", "/variables", add("LOG_LEVEL", "warning-there", "plain", null));
  await hetzner.ask("POST", "/variables", add("REGION", "only-at-hetzner", "plain", there));
  const { me, door } = await home<{ me: string; door: number }>(page, "GET", "/shared");
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [`http://127.0.0.1:${door}`] } });
  await home(page, "POST", "/shared/items", { item: "setting/appearance", content: { theme: "made-up-theme" } });
  const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
  await hetzner.ask("POST", "/shared/join", { invitation, name: hetzner.name, control: true });

  // The copies
  await page.click(id("rail-servers"));
  await until("both servers are ready", async () => (await count(page, `${id("server")}[data-state="ready"]`)) === 2, 30_000);
  await page.click(id("servers-shared"));
  await until("both copies are up to date", async () => (await count(page, `${id("copy")} >> text=Up to date`)) === 2, 20_000);
  check("without a kit there is no backup to save", (await page.locator(id("backup-file")).isDisabled()) && (await page.locator(id("backup-repository")).isDisabled()));

  // The kit
  await page.click(id("backup-kit"));
  await page.click(id("kit-new"));
  await page.waitForSelector(id("kit-words"));
  const words = await page.locator(`${id("kit-words")} li`).allTextContents();
  check("it shows 24 words", words.length === 24 && words.every((word) => /^[a-z]{3,8}$/.test(word)), words.length);
  const key = await textOf(page, id("kit-key"));
  await page.click(id("kit-written"));
  const asked = await page.locator(id("kit-word")).evaluateAll((fields) => fields.map((field) => Number((field as HTMLElement).dataset.place)));
  check("it asks for three of them", asked.length === 3 && new Set(asked).size === 3, asked);
  const typeAsked = async (wrong: boolean) => { for (const [i, place] of asked.entries()) await page.locator(id("kit-word")).nth(i).fill(wrong && i === 1 ? "wrong" : ` ${words[place - 1]!.toUpperCase()} `); };
  await typeAsked(true);
  await page.click(id("kit-save"));
  check("a wrong word doesn't count", (await textOf(page, id("kit-problem"))) === `Word ${asked[1]} is another one. Look at what you wrote down`, await textOf(page, id("kit-problem")));
  await shot(page, "1-check");
  await typeAsked(false);
  await page.click(id("kit-save"));
  await until("the kit is ready", async () => (await textOf(page, id("backup-done"))).startsWith("The recovery kit is ready"));
  const state = () => home<{ has: object; missing: { count: number }[] }>(page, "GET", "/backup");
  await until("hetzner-1 seals its variables for it", async () => JSON.stringify((await state()).has) === JSON.stringify({ settings: 1, variables: 2, others: 2 }) && (await state()).missing.length === 0, 20_000);
  await until("and the page says that nothing is missing", async () => (await count(page, id("backup-missing"))) === 0);

  // A file
  const file = join(folder, "backup.age");
  await app.evaluate(({ session }, path) => void session.defaultSession.once("will-download", (_event, item) => item.setSavePath(path)), file);
  await page.click(id("backup-file"));
  await until("the file is there", async () => existsSync(file) && readFileSync(file).length > 200);
  await until("the page says when", async () => (await textOf(page, row("backup-file"))).includes("Last made just now"));

  // A repository
  const repository = join(folder, "backups.git");
  git("init", "--quiet", "--bare", repository);
  await page.click(id("backup-repository"));
  await page.fill(id("repository-url"), join(folder, "nowhere"));
  await page.click(id("repository-save"));
  await until("a wrong address is said at once", async () => (await textOf(page, id("repository-problem"))) !== "");
  await shot(page, "2-repository");
  await page.fill(id("repository-url"), repository);
  await page.click(id("repository-save"));
  await until("the first backup is saved", async () => (await textOf(page, id("backup-done"))).startsWith("The first backup is in the repository"));
  check("and the row says that it is on", (await textOf(page, row("backup-repository"))).includes("Last saved just now") && (await textOf(page, row("backup-repository"))).includes("On"), await textOf(page, row("backup-repository")));
  await shot(page, "3-page");
  await page.click(id("backup-save"));
  await until("Save now makes another one", async () => git("-C", repository, "rev-list", "--count", "--all").toString().trim() === "2");
  await until("and says so", async () => (await textOf(page, id("backup-done"))) === "Saved to the repository.");

  // A server that somebody else took out of the group. The page gets a made-up answer, because every member here is honest.
  const gone = { machine: "ab".repeat(32), name: "homelab" };
  let taken: string | undefined;
  await page.route(/\/backup$/, async (route) => {
    const response = await route.fetch();
    const now = (await response.json()) as object;
    await route.fulfill({ response, json: taken === undefined ? { ...now, former: [gone], missing: [{ machine: gone.machine, count: 2 }] } : now });
  });
  await page.route(/\/shared\/remove$/, async (route) => {
    if (route.request().method() !== "POST") return route.continue();
    taken = (JSON.parse(route.request().postData()!) as { machine: string }).machine;
    await route.fulfill({ json: { ok: true }, headers: { "access-control-allow-origin": "*" } });
  });
  await page.click(id("backup-save"));
  await until("the page names a server that somebody else took out", async () => (await textOf(page, id("backup-leave-out"))) === "Leave out homelab, 2 variables missing");
  await shot(page, "3-taken-out");
  await page.click(id("backup-leave-out"));
  await until("and the user can leave it out of the backup", async () => (await count(page, id("backup-former"))) === 0 && taken === gone.machine);

  const clear = ["DATABASE_URL", SECRET, "LOG_LEVEL", "debug-at-home", "warning-there", "REGION", "only-at-hetzner", "made-up-theme", "hetzner-1", "This Mac", "acme-api", ...words.filter((word) => word.length > 6).map((word) => ` ${word} `)];
  check("the file shows nothing of it", has(readFileSync(file), clear).length === 0, has(readFileSync(file), clear));
  const objects = git("-C", repository, "cat-file", "--batch-all-objects", "--batch");
  check("and neither does anything in the repository", has(objects, clear).length === 0, has(objects, clear));
  const sentence = words.slice(0, 3).join(" ");
  const everywhere = (path: string): string[] => readdirSync(path, { withFileTypes: true, recursive: true }).filter((entry) => entry.isFile()).map((entry) => join(entry.parentPath, entry.name)).filter((one) => readFileSync(one).includes(sentence));
  check("the words are in no file of this computer", ["home", "home-user"].flatMap((name) => everywhere(join(folder, name))).length === 0);
  await app.close();
  apps.pop();
  await hetzner.stop();

  // An empty computer
  const second = await start("empty");
  apps.push(second.app);
  const fresh = second.page;
  const now = project("new/acme-api");
  await fresh.click(id("rail-servers"));
  await fresh.click(id("servers-shared"));
  const problem = () => textOf(fresh, id("restore-problem"));
  const open = async (typed: string[]) => { await fresh.fill(id("words"), typed.join(" ")); await fresh.click(id("restore-open")); };
  await fresh.click(id("backup-restore"));
  await shot(fresh, "4-restore");
  await fresh.setInputFiles(id("restore-file"), file);
  await open(words.with(3, "abandom"));
  await until("it says which word can't be right", async () => (await problem()).startsWith("Word 4 is not in the list"));
  await open([...Array<string>(23).fill("abandon"), "art"]);
  await until("other words don't open it", async () => (await problem()) === "This backup was made for other words");
  await open(words);
  await until("it shows what is in it", async () => (await count(fresh, id("restore-facts"))) === 1);
  const facts = await textOf(fresh, id("restore-facts"));
  const from = `${id("restore-from")}[data-name="hetzner-1"]`;
  check("what another server had is not taken on its own", !(await fresh.locator(from).isChecked()) && (await count(fresh, id("restore-folder"))) === 1);
  const part = await textOf(fresh, `label:has(${from})`);
  check("it says what that server had", part.includes("LOG_LEVEL = warning-there for all projects") && part.includes("REGION = only-at-hetzner in "), part);
  await fresh.check(from);
  check("with the variables of each server, and the servers", facts.includes("1 setting") && facts.includes("4 variables: 2 of This Mac and 2 of hetzner-1") && facts.includes("1 server to install again: hetzner-1"), facts);
  for (const path of [work, there]) await fresh.fill(`${id("restore-folder")}[data-path="${path}"]`, `${now}/`);
  const made = await textOf(fresh, `${id("restore")}`);
  check("it shows the key that the user could write down", key.length === 19 && made.includes(`Made by This Mac (${key})`), { key, made });
  await shot(fresh, "5-look");
  await fresh.click(id("restore-now"));
  await until("it is restored", async () => (await count(fresh, id("restore-result"))) === 1);
  const result = await textOf(fresh, id("restore-result"));
  check("it says what came back, and which value was left out", result.includes("1 setting and 3 variables came back") && result.includes("LOG_LEVEL had more than one value. The one of This Mac was taken"), result);
  await shot(fresh, "6-result");
  await fresh.click(id("restore-done"));
  const { variables } = await home<Known>(fresh, "GET", "/variables");
  const got = variables.map(({ name, value, project }) => [name, value, project?.key ?? null].join()).sort();
  check("everything is here, in the new folder", got.join("; ") === [`DATABASE_URL,,${now}`, "LOG_LEVEL,debug-at-home,", `REGION,only-at-hetzner,${now}`].join("; "), got);
  await until("the same words go on for new backups", async () => (await textOf(fresh, row("backup-kit"))).includes("Made just now"));

  // From the repository, over what is there
  await fresh.click(id("backup-restore"));
  await fresh.fill(id("restore-url"), repository);
  await fresh.click(id("restore-get"));
  await open(words);
  await fresh.waitForSelector(id("restore-facts"));
  await fresh.fill(`${id("restore-folder")}[data-path="${work}"]`, now);
  await fresh.click(id("restore-now"));
  await until("the repository opens, too", async () => (await count(fresh, id("restore-result"))) === 1);
  const again = await textOf(fresh, id("restore-result"));
  check("and what is there stays", again.includes("0 settings and 0 variables came back") && again.includes("not changed: 1 setting and DATABASE_URL and LOG_LEVEL") && again.includes("you didn't choose it: the variables of hetzner-1"), again);
  await fresh.click(id("restore-done"));

  // The end
  await fresh.click(id("backup-kit"));
  await fresh.click(id("kit-end"));
  await fresh.click(id("kit-end-sure"));
  await until("backups can be stopped", async () => fresh.locator(id("backup-file")).isDisabled());
} catch (error) {
  check("the suite ran to its end", false, String(error));
  for (const [i, app] of apps.entries()) await shot(app.windows()[0]!, `failed-${i}`).catch(() => {});
} finally {
  for (const app of apps) await app.close().catch(() => {});
  hetzner.network?.close();
  await hetzner.stop();
  rmSync(folder, { recursive: true, force: true });
}
finish();
