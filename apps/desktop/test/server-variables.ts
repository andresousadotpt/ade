// Variables on three servers: the one of the app, and two others on this computer, all of them real, with a pretend agent.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/server-variables.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { readdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, shot, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

type Known = { variables: { name: string; value: string | null; updatedAt: number; project: { name: string } | null }[] };
const id = (name: string) => `[data-testid="${name}"]`;
const named = (testId: string, name: string) => `${id(testId)}[data-name="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent()) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const SECRET = ["made-up", "database", "one"].join(":");
/** Whether a file in this folder has one of these texts. */
const has = (path: string, texts: string[]): boolean => readdirSync(path, { withFileTypes: true }).some((entry) => {
  const one = join(path, entry.name);
  if (entry.isDirectory()) return has(one, texts);
  return entry.isFile() && texts.some((text) => readFileSync(one).includes(text));
});

const hetzner = new Other("hetzner-1");
const mini = new Other("mac-mini");
let app: ElectronApplication | undefined;
try {
  await Promise.all([hetzner.start(), mini.start()]);
  let page: Page;
  ({ app, page } = await launch({ ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), ADE_AGENTS: agentsFile("home", "Agent at home") }));
  const here = await page.evaluate(() => (navigator.userAgent.includes("Mac") ? "This Mac" : "This computer"));
  const at = async (from: Other | undefined): Promise<Known["variables"]> => (from ? await from.ask<Known>("GET", "/variables") : await home<Known>(page, "GET", "/variables")).variables;
  const on = async (from: Other | undefined, name: string) => (await at(from)).find((one) => one.name === name);

  // The same project on two of them, in another folder on each.
  for (const other of [hetzner, mini]) await other.ask("POST", "/sessions", { agent: "pretend", folder: project(`${other.name}-work/acme-api`), text: "Say hello" });
  const { me, door } = await home<{ me: string; door: number }>(page, "GET", "/shared");
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [`http://127.0.0.1:${door}`] } });
  for (const other of [hetzner, mini]) {
    const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
    await other.ask("POST", "/shared/join", { invitation, name: other.name, control: true });
  }
  await page.click(id("rail-servers"));
  await until("all three are ready", async () => (await count(page, `${id("server")}[data-state="ready"]`)) === 3, 30_000);
  await page.click(id("servers-environment"));
  await until("the project of the others is above the list", async () => (await page.locator(id("variable-filter")).allTextContents()).join() === "All,acme-api");

  // One secret for two of three
  const tick = (name: string) => page.locator(`${named("variable-on", name)} input[type="checkbox"]`);
  const add = async (name: string, value: string, plain = false) => {
    await page.click(id("variable-add"));
    await page.fill(id("variable-name"), name);
    if (plain) await page.click(`${id("variable-kind")} >> text=Plain`);
    await page.fill(id("variable-value"), value);
  };
  const choose = async (menu: string, value: string) => {
    await page.click(id(menu));
    await page.click(`${id(`${menu}-choice`)}[data-value="${value}"]`);
  };
  const save = async (name: string) => {
    await page.click(id("variable-save"));
    await until(`${name} is saved`, async () => (await textOf(page, id("variable-done"))).startsWith(`${name} is saved.`));
  };
  const about = (name: string) => textOf(page, named("variable", name));
  await add("DATABASE_URL", SECRET);
  check("a server without the project can't be chosen", (await tick(here).isDisabled()) && (await textOf(page, named("variable-on", here))).includes("acme-api is not there"), await textOf(page, named("variable-on", here)));
  await page.click(id("variable-save"));
  check("without a server nothing is saved", (await textOf(page, id("variable-problem"))) === "Choose at least one server");
  await tick("hetzner-1").click();
  await tick("mac-mini").click();
  check("the dialog says who can open it", (await textOf(page, id("variable-openers"))) === `2 servers can open this. ${here} keeps a locked copy without the name.`, await textOf(page, id("variable-openers")));
  await shot(page, "1-add");
  await save("DATABASE_URL");
  await until("both have it", async () => (await on(hetzner, "DATABASE_URL")) !== undefined && (await on(mini, "DATABASE_URL")) !== undefined);
  await until("the row says where it is", async () => (await about("DATABASE_URL")).includes("Secret for acme-api, development. On hetzner-1 and mac-mini"));
  check("it is one row", (await count(page, id("variable"))) === 1);
  check("this computer doesn't have it", (await at(undefined)).length === 0);
  check("and no file here has its name or its value", !has(join(folder, "home"), ["DATABASE_URL", SECRET]));

  // Another value for one of them. A plain one, so that the test can read it.
  await add("LOG_LEVEL", "debug", true);
  await choose("variable-project", "all");
  for (const name of ["hetzner-1", "mac-mini"]) await tick(name).click();
  await tick(here).setChecked(false);
  await page.click(`${named("variable-on", "mac-mini")} ${id("variable-own")}`);
  await page.fill(id("variable-own-value"), "warning");
  await shot(page, "2-another-value");
  await save("LOG_LEVEL");
  await until("each server has its own value", async () => (await on(hetzner, "LOG_LEVEL"))?.value === "debug" && (await on(mini, "LOG_LEVEL"))?.value === "warning");
  await until("the row shows none of them", async () => (await about("LOG_LEVEL")).includes("Different values") && !(await about("LOG_LEVEL")).includes("debug"));

  // A new value for one
  const before = (await on(mini, "DATABASE_URL"))!.updatedAt;
  const old = (await on(hetzner, "DATABASE_URL"))!.updatedAt;
  await page.click(`${named("variable", "DATABASE_URL")} ${id("variable-replace")}`);
  await page.fill(id("variable-value"), `${SECRET}:two`);
  await tick("mac-mini").click();
  await save("DATABASE_URL");
  await until("only that one has the new value", async () => (await on(hetzner, "DATABASE_URL"))!.updatedAt > old);
  check("the other one keeps what it had", (await on(mini, "DATABASE_URL"))!.updatedAt === before && (await at(mini)).length === 2);

  // More servers, and fewer
  await page.click(`${named("variable", "LOG_LEVEL")} ${id("variable-servers")}`);
  await tick(here).click();
  await tick("mac-mini").click();
  await shot(page, "3-servers");
  await page.click(id("servers-save"));
  await until("a server that has it passes it on", async () => (await on(undefined, "LOG_LEVEL"))?.value === "debug");
  await until("and another one loses it", async () => (await on(mini, "LOG_LEVEL")) === undefined);
  await until("with one value again, the row shows it", async () => (await about("LOG_LEVEL")).includes("LOG_LEVEL = debug"));

  // One that is off
  await mini.stop();
  await until("the page says who is off", async () => /^mac-mini is (offline|not connected)/.test((await page.locator(id("variable-away")).textContent({ timeout: 1_000 }).catch(() => "")) ?? ""), 30_000);
  await add("NPM_TOKEN", ["made-up", "token"].join(":"));
  await choose("variable-project", "all");
  await tick(here).setChecked(false);
  await tick("mac-mini").click();
  await tick("hetzner-1").click();
  await save("NPM_TOKEN");
  await until("only the other one has it now", async () => (await on(hetzner, "NPM_TOKEN")) !== undefined);
  check("the page says that one gets it later", (await textOf(page, id("variable-done"))).includes("mac-mini gets it when it is back"), await textOf(page, id("variable-done")));
  await mini.start();
  await until("when it is back, it gets it", async () => (await on(mini, "NPM_TOKEN")) !== undefined, 30_000);

  // One that only the lost server has
  await add("STAGING_KEY", ["made-up", "staging"].join(":"));
  await tick("hetzner-1").click();
  await save("STAGING_KEY");
  await until("it is there", async () => (await on(hetzner, "STAGING_KEY")) !== undefined);
  await until("everything is in one list", async () => (await count(page, id("variable"))) === 4 && (await count(page, id("variable-away"))) === 0, 30_000);
  await shot(page, "4-environment");

  // A server is lost
  await page.click(id("servers-all"));
  await page.locator(named("server", "hetzner-1")).locator(id("server-menu")).click();
  await page.click(id("server-remove"));
  await page.check(id("remove-retire"));
  await page.click(id("remove-next"));
  await until("the question names what it knows", async () => (await page.locator(id("remove-server-variables")).textContent({ timeout: 1_000 }).catch(() => ""))!.includes("DATABASE_URL, NPM_TOKEN and STAGING_KEY"));
  await shot(page, "5-remove");
  await page.click(id("remove-server-sure"));
  await until("it is gone", async () => (await count(page, id("server"))) === 2);
  await page.click(id("servers-environment"));
  await until("the page says what to replace", async () => (await page.locator(id("lost-row")).evaluateAll((rows) => rows.map((row) => (row as HTMLElement).dataset["name"]).join())) === "DATABASE_URL,NPM_TOKEN,STAGING_KEY");
  check("the list of what there is has no old server", !(await page.locator(id("variable")).allTextContents()).join().includes("hetzner-1"));
  await shot(page, "6-replace-these");
  await page.click(`${named("lost-row", "DATABASE_URL")} ${id("lost-replace")}`);
  await page.fill(id("variable-value"), `${SECRET}:three`);
  await save("DATABASE_URL");
  await until("a new value is marked", async () => (await textOf(page, named("lost-row", "DATABASE_URL"))).includes("Replaced"));
  check("the others still wait", !(await textOf(page, named("lost-row", "NPM_TOKEN"))).includes("Replaced") && (await count(page, `${named("lost-row", "STAGING_KEY")} button`)) === 0);
  await page.click(id("lost-hide"));
  await until("the list can be closed", async () => (await count(page, id("lost-row"))) === 0);

  // Import and delete
  await page.click(id("variable-import"));
  const text = "IMPORTED_ONE=made-up-one\nIMPORTED_TWO=made-up-two\n";
  await page.setInputFiles(id("import-file"), { name: ".env", mimeType: "text/plain", buffer: Buffer.from(text) });
  await page.locator(id("import-row")).first().waitFor();
  await tick("mac-mini").click();
  await shot(page, "7-import");
  await page.click(id("import-save"));
  await page.click(id("import-done"));
  await until("a file goes to the chosen server", async () => (await on(mini, "IMPORTED_ONE"))?.project?.name === "acme-api" && (await on(mini, "IMPORTED_TWO")) !== undefined);
  await until("the page has them", async () => (await count(page, named("variable", "IMPORTED_ONE"))) === 1);
  await page.click(`${named("variable", "IMPORTED_ONE")} ${id("variable-remove")}`);
  await page.click(id("variable-remove-sure"));
  await until("a deleted one goes away there", async () => (await on(mini, "IMPORTED_ONE")) === undefined);

  // An agent there asks
  await mini.ask("POST", "/sessions", { agent: "pretend", folder: join(folder, "mac-mini-work/acme-api"), text: "secret MAPS_KEY" });
  await page.click(id("rail-sessions"));
  await page.locator(".session", { hasText: "MAPS_KEY" }).click();
  await until("the card says where the value is saved", async () => (await count(page, id("secret-server"))) === 1 && (await textOf(page, id("secret-server"))) === "On mac-mini");
  await shot(page, "8-value-card");
  await page.click(id("secret-decline"));
  await mini.ask("POST", "/sessions", { agent: "pretend", folder: join(folder, "mac-mini-work/acme-api"), text: "with-secret IMPORTED_TWO pnpm db:migrate" });
  await page.locator(".session", { hasText: "IMPORTED_TWO" }).click();
  await until("and the one for a command who asks", async () => (await count(page, id("command-card"))) === 1 && (await textOf(page, id("command-card"))).includes("Agent of mac-mini on mac-mini is asking."));
  await shot(page, "9-command-card");
  check("the lost server keeps what it had", (await at(hetzner)).length === 4, (await at(hetzner)).map(({ name }) => name).join());
} catch (error) {
  check("the run reached its end", false, String(error));
  const [page] = app?.windows() ?? [];
  if (page) await shot(page, "server-variables-failed").catch(() => {});
} finally {
  await app?.close().catch(() => {});
  for (const other of [hetzner, mini]) {
    other.network?.close();
    await other.stop();
  }
  rmSync(folder, { recursive: true, force: true });
}
finish();
