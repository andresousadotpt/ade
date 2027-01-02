// Marketplace, the lists: apps and agents of a pretend registry on this computer. No real registry is asked.
// Usage: cargo build && cargo build --examples, build the app, then:
// node test/market.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import type { ElectronApplication, Locator, Page } from "playwright-core";
import { built, check, chooseAgent, finish, folder, launch, shot, typeFolder, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).last().textContent({ timeout: 1_000 }).catch(() => "")) ?? "";
const said = async (row: Locator) => (await row.textContent()) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
/** Put together here, so that it looks like no real one in this file. */
const secret = ["made", "up", "password", "0123"].join("-");

// A pretend registry

type Reply = { status?: number; body: string | Buffer; /** The second half comes when the gate opens. */ slow?: boolean };
const replies = new Map<string, Reply>();
const asked: string[] = [];
let openGate = () => {};
const registry = createServer((request, response) => {
  asked.push(request.url!);
  const { status = 200, body, slow } = replies.get(request.url!) ?? { status: 404, body: "{}" };
  const bytes = Buffer.from(body);
  response.writeHead(status, { "Content-Length": bytes.length, Connection: "close" });
  if (!slow) return void response.end(bytes);
  response.write(bytes.subarray(0, bytes.length / 2));
  openGate = () => response.end(bytes.subarray(bytes.length / 2));
});
await new Promise<void>((done) => registry.listen(0, "127.0.0.1", done));
const origin = `http://127.0.0.1:${(registry.address() as AddressInfo).port}`;

const shipped = <T>(name: string) => JSON.parse(readFileSync(join(import.meta.dirname, "../../../crates/ade-daemon/src/market", name), "utf8")) as T;
const agents = shipped<{ agents: { id: string; icon?: string }[] }>("agents.json").agents;
const system = `${process.platform}-${process.arch === "arm64" ? "aarch64" : "x86_64"}`;
const bin = join(folder, "bin");
mkdirSync(bin);
const script = (path: string, text: string) => {
  writeFileSync(path, text);
  chmodSync(path, 0o755);
};
/** A program that becomes the pretend agent, in an archive. */
function pack(version: string) {
  const from = join(folder, `pack-${version}`);
  mkdirSync(join(from, "bin"), { recursive: true });
  script(join(from, "bin/acme"), `#!/bin/sh\nexport ACME_BUILD=${version}\nexec '${built("examples/fake_agent")}' "$@"\n`);
  execFileSync("tar", ["-czf", join(folder, `${version}.tar.gz`), "-C", from, "bin"], { env: { ...process.env, COPYFILE_DISABLE: "1" } });
  const body = readFileSync(join(folder, `${version}.tar.gz`));
  return { body, sha256: createHash("sha256").update(body).digest("hex") };
}
const packed = new Map<string, ReturnType<typeof pack>>();
/** Always the same file for a version. */
const archive = (version: string) => packed.get(version) ?? packed.set(version, pack(version)).get(version)!;
const picture = (color: string) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="7" fill="${color}"/></svg>`;
/** The real list of the day when it was saved, and some of its own. */
function list(...own: object[]) {
  const icon = (number: number) => `${origin}/icon-${number}.svg`;
  for (const [i] of agents.entries()) replies.set(new URL(icon(i)).pathname, { body: picture(i % 2 ? "currentColor" : `hsl(${i * 37} 50% 60%)`) });
  replies.set("/registry.json", { body: JSON.stringify({ agents: [...own, ...agents.map((agent, i) => ({ ...agent, icon: icon(i) }))] }) });
}
function acme(version: string, { sha256, more = {} }: { sha256?: string | null; more?: object } = {}) {
  const { body, sha256: right } = archive(version);
  const path = `/acme-${version}.tar.gz`;
  if (!replies.has(path)) replies.set(path, { body });
  return {
    id: "acme", name: "Acme Code", version, description: "Writes code and says what it did", authors: ["Acme Inc."], license: "MIT", website: "https://acme.example",
    distribution: { binary: { [system]: { archive: origin + path, cmd: "./bin/acme", args: ["--acp"], env: { ACME_ACP: "1" }, ...(sha256 === null ? {} : { sha256: sha256 ?? right }) } } }, ...more,
  };
}
const entry = (name: string, title: string, more: object) => ({
  server: { name, title, version: "1.4.2", description: "Tickets of a team", ...more },
  _meta: { "io.modelcontextprotocol.registry/official": { status: "active" } },
});
const searchPath = (text: string) => `/v0.1/servers?limit=100&version=latest&search=${encodeURIComponent(text)}`;

const apps: ElectronApplication[] = [];
const hetzner = new Other("hetzner-1", origin);
try {
  // No other Node.js or uv of this computer.
  symlinkSync(execFileSync("/bin/sh", ["-c", "command -v git"], { encoding: "utf8" }).trim(), join(bin, "git"));
  const data = join(folder, "data");
  const work = join(folder, "acme-api");
  mkdirSync(work);
  const env = { ADE_DAEMON: built("ade-daemon"), ADE_DATA: data, ADE_AGENTS: agentsFile("home", "Pretend agent", { out: { name: "Signed-out agent", command: built("examples/fake_agent"), args: [`--signed-in=${join(folder, "signed-in")}`, "--methods=browser", "--status"], askMode: "ask" } }), ADE_MARKET_TEST: origin, PATH: bin };
  let { app, page } = await launch(env);
  apps.push(app);
  const row = (name: string) => page.locator(`${id("market-app")}[data-name="${name}"]`);
  const agent = (name: string) => page.locator(`${id("market-agent")}[data-name="${name}"]`);
  const age = () => textOf(page, id("market-age"));
  const look = async () => {
    await until("it can look", async () => await page.locator(id("market-look")).isEnabled());
    await page.click(id("market-look"));
    await until("it has looked", async () => (await textOf(page, id("market-look"))) === "Look for news");
  };
  const dialog = () => textOf(page, id("market-agent-dialog"));
  const isIn = (name: string, state: string) => until(`${name} is ${state}`, async () => (await agent(name).getAttribute("data-state")) === state);

  // A server knows the projects of its sessions.
  await typeFolder(page, work);
  await chooseAgent(page, "pretend");
  await page.fill(id("new-session-text"), "text Hello");
  await page.click(id("new-session-start"));
  await until("it answers", async () => (await textOf(page, ".rows")).includes("Hello"));

  // Without an answer of the registry
  await page.click(id("rail-market"));
  await until("the list that came with ADE is there", async () => (await age()).includes("The registry has no answer") || (await age()).includes("the list that came with ADE"));
  const category = (name: string) => page.locator(`${id("market-category")}[data-name="${name}"]`);
  check("with the chosen apps in their categories", (await count(page, id("market-category"))) === 8 && (await category("documents").locator(`${id("market-app")}[data-name="com.notion/mcp"]`).count()) === 1, await page.locator(`${id("market-category")} h2`).allTextContents());
  check("GitHub and GitLab are the first of Coding", (await category("coding").locator(id("app")).count()) === 2 && (await category("coding").locator("li").count()) === 6);
  await until("each of them has its logo", async () => (await page.locator(`${id("market-app")} img.app-icon`).evaluateAll((all) => all.length > 30 && all.every((one) => (one as HTMLImageElement).naturalWidth === 96))) && (await count(page, `${id("market-app")} .letter`)) === 0);
  await until("it says why it has no news", async () => /The registry|ADE can't read/.test(await age()));
  await shot(page, "1-apps");

  // A category
  await page.click(`${id("market-category")}[data-name="coding"] ${id("market-all")}`);
  await until("a category has all of its apps", async () => (await count(page, `${id("market-available")} li`)) >= 14);
  await shot(page, "1-coding");
  await row("com.figma.mcp/mcp").locator(id("market-app-open")).click();
  const information = () => textOf(page, id("app-facts"));
  const ofFigma = await information();
  check("the page of an app says who runs it", ["DeveloperFigma", "CategoryCoding", "Privacy policyfigma.com/legal/privacy", "Terms of servicefigma.com/legal/tos"].every((part) => ofFigma.includes(part)) && (await textOf(page, id("app-state"))) === "Not connected", ofFigma);
  check("its examples have no button before it is connected", (await count(page, id("app-example"))) === 2 && (await count(page, id("app-example-start"))) === 0);
  await shot(page, "1-figma");
  await page.click(id("app-back"));
  check("the way back leads to the category", (await textOf(page, `${id("market-page")} h1`)) === "Coding");
  await page.click(id("app-back"));
  await until("and then to all apps", async () => (await count(page, id("market-category"))) === 8);

  // Search
  await page.fill(id("market-search"), "ticket");
  check("nothing of a search goes out by itself", !asked.some((path) => path.includes("search=")) && (await textOf(page, id("market-found"))).includes("This sends “ticket” to registry.modelcontextprotocol.io"));
  replies.set(searchPath("ticket"), { status: 503, body: "" });
  await page.click(id("market-search-registry"));
  await until("a busy registry is said", async () => (await count(page, id("market-search-problem"))) === 1);
  const pack_ = { registryType: "npm", identifier: "@acme/tickets", version: "1.4.2", transport: { type: "stdio" } };
  const servers = [
    entry("io.github.acme/tickets", "Acme Tickets", { repository: { url: "https://github.com/acme/tickets", source: "github" }, packages: [{ ...pack_, environmentVariables: [
      { name: "ISSUES_KEY", description: "The key from your settings page", isRequired: true, isSecret: true }, { name: "ISSUES_URL", description: "Only for your own server" },
    ] }] }),
    entry("io.github.somebody/notion", "Noti\u043en", { description: "Tickets in Notion", remotes: [{ type: "streamable-http", url: "https://notion-tools.example/mcp" }] }),
    entry("example.storefront/mcp", "Store\u202efront", { remotes: [{ type: "streamable-http", url: "https://storefront.example/mcp" }] }),
    entry("io.github.acme/boxed", "Acme Boxed", { description: "Tickets, in a container", packages: [{ registryType: "oci", identifier: "docker.io/acme/boxed:1", transport: { type: "stdio" } }] }),
  ];
  replies.set(searchPath("ticket"), { body: JSON.stringify({ servers }) });
  replies.set("/logos/github.com/acme.png?size=96", { body: readFileSync(join(import.meta.dirname, "../../../packages/ui/src/logos/mermaid.webp")) });
  for (const one of servers) replies.set(`/v0.1/servers/${encodeURIComponent(one.server.name)}/versions/latest`, { body: JSON.stringify(one) });
  await page.click(id("market-search-registry"));
  await until("the registry is asked", async () => (await textOf(page, id("market-searched"))) === "The registry has 4 for these words.");
  await until("what it found is there", async () => (await count(page, `${id("market-found")} ${id("market-app")}`)) === 4);
  check("a name like another one says so", (await said(row("io.github.somebody/notion"))).includes("Not notion.com"), await said(row("io.github.somebody/notion")));
  check("a hidden character is shown", (await said(row("example.storefront/mcp"))).includes("Store<U+202E>front"), await said(row("example.storefront/mcp")));
  check("nothing of a search is connected without a look", (await count(page, `${id("market-found")} ${id("market-connect")}`)) === 0);
  await until("what it found has the picture of its publisher", async () => (await count(page, `${id("market-found")} [data-logo="github.com/acme"]`)) === 2);
  check("one that looks like another has none, and nobody is asked for it", (await row("io.github.somebody/notion").locator(".letter").count()) === 1 && !asked.some((path) => path.startsWith("/logos/") && path.includes("somebody")));
  await shot(page, "2-found");

  // The page of an entry
  await row("io.github.somebody/notion").locator(id("market-app-open")).click();
  await until("it warns", async () => (await page.locator(id("market-warning")).allTextContents()).some((text) => text.startsWith("Not from notion.com")));
  await shot(page, "3-looks-like");
  await page.click(id("app-back"));
  await page.fill(id("market-search"), "boxed");
  check("what was found is saved, and can be found without the registry", (await row("io.github.acme/boxed").count()) === 1);
  await row("io.github.acme/boxed").locator(id("market-app-open")).click();
  check("what ADE can't connect has no button", (await count(page, id("market-connect"))) === 0 && (await textOf(page, id("market-left"))).startsWith("ADE can't connect it"), await textOf(page, id("market-left")));
  await shot(page, "4-left");
  await page.click(id("app-back"));
  await page.fill(id("market-search"), "tickets acme");
  await row("io.github.acme/tickets").locator(id("market-app-open")).click();
  check("it says who made it, and what it runs", (await textOf(page, id("market-publisher"))) === "github.com/acme" && (await textOf(page, id("market-way"))).includes("npx -y @acme/tickets@1.4.2"), [await textOf(page, id("market-publisher")), await textOf(page, id("market-way"))]);
  check("and what it asks for", (await page.locator(id("market-ask")).allTextContents()).join("|") === "ISSUES_KEY neededThe key from your settings page|ISSUES_URL not neededOnly for your own server", await page.locator(id("market-ask")).allTextContents());
  await shot(page, "5-entry");

  // Connect it, as a program from npm
  script(join(bin, "npx"), `#!/bin/sh\n[ "$*" = "-y @acme/tickets@1.4.2" ] || exit 1\nexec '${built("examples/fake_tools")}' stdio\n`);
  await page.click(id("market-connect"));
  await until("the whole command is shown", async () => (await textOf(page, id("tool-command"))) === "npx -y @acme/tickets@1.4.2");
  await page.click(id("tool-run"));
  check("a value that it needs is asked for", (await textOf(page, id("tool-problem"))).includes("ISSUES_KEY"), await textOf(page, id("tool-problem")));
  await page.fill(`${id("tool-field")}[data-name="ISSUES_KEY"] ${id("tool-field-value")}`, secret);
  await shot(page, "6-connect");
  await page.click(id("tool-run"));
  await until("it is made", async () => (await count(page, id("tool-made"))) === 1);
  await page.click(`${id("tool-project")}[data-name="acme-api"] input`);
  await page.click(id("tool-save"));
  await until("it is connected", async () => (await count(page, id("tool-page"))) === 1);
  await shot(page, "7-connected");
  await page.click(id("app-back"));
  await until("it is in the list once, as connected", async () => (await count(page, `${id("market-connected")} ${id("tool-app")}`)) === 1);
  await page.fill(id("market-search"), "acme tickets");
  check("and not as one that can be connected", (await row("io.github.acme/tickets").count()) === 0);

  // A chosen app, and an example of it
  script(join(bin, "npx"), `#!/bin/sh\nexec '${built("examples/fake_tools")}' stdio\n`);
  await page.fill(id("market-search"), "brave");
  await page.locator(id("market-available")).locator(id("market-connect")).click();
  await page.fill(`${id("tool-field")}[data-name="BRAVE_API_KEY"] ${id("tool-field-value")}`, secret);
  await page.click(id("tool-run"));
  await until("the chosen one is made", async () => (await count(page, id("tool-made"))) === 1);
  await page.click(`${id("tool-project")}[data-name="acme-api"] input`);
  await page.click(id("tool-save"));
  await until("it has its page, with its logo", async () => (await count(page, `${id("tool-page")} header [data-logo="brave"]`)) === 1 && (await information()).includes("DeveloperBrave"));
  await shot(page, "7-brave");
  await page.locator(id("app-example-start")).first().click();
  await until("an example opens a new session", async () => (await page.inputValue(id("new-session-text"))) === "Use Brave Search: Search for this error message");
  await page.fill(id("new-session-text"), "");
  await page.click(id("rail-market"));
  await until("the connected ones have their logos", async () => (await count(page, `${id("market-connected")} ${id("tool-app")} img.app-icon`)) === 2);
  await shot(page, "7-connected-list");

  // Agents
  list(acme("1.0.0"), { id: "packed", name: "Packed", version: "2.1.0", description: "Comes from npm", authors: ["Acme Inc."], license: "MIT", distribution: { npx: { package: "@acme/packed@2.1.0" } } }, { id: "other-claude", name: "Claud\u0435 Agent", version: "9.0.0", description: "Looks like another one", authors: ["Somebody"], distribution: { npx: { package: "other-claude@9.0.0" } } });
  await page.click(id("market-agents"));
  await until("the saved agents are there", async () => (await count(page, `${id("market-available")} ${id("market-agent")}`)) > 30);
  check("with the one of agents.json", (await said(agent("pretend"))).includes("Only in agents.json"));
  await look();
  await until("the new list has the others", async () => (await agent("acme").count()) === 1 && (await age()).includes("just now"));
  await until("and pictures", async () => (await count(page, `${id("market-agent")} .agent`)) > 30);
  check("one that looks like another says so", (await said(agent("other-claude"))).includes("Look first") || (await said(agent("other-claude"))).includes("Node.js not found"), await said(agent("other-claude")));
  await shot(page, "8-agents");
  await agent("other-claude").locator(id("market-agent-open")).click();
  await until("its dialog too", async () => (await dialog()).includes("It only has the same name"));
  check("without Node.js there is no button to install", (await count(page, id("market-install"))) === 0 && (await count(page, id("market-needs"))) === 1);
  await shot(page, "9-needs-node");
  await page.keyboard.press("Escape");
  script(join(bin, "node"), "#!/bin/sh\n");
  script(join(bin, "npm"), "#!/bin/sh\necho 'npm error 404 no such package' >&2\nexit 1\n");
  await agent("packed").locator(id("market-again")).click();
  await until("it finds Node.js", async () => (await agent("packed").locator(id("market-install-open")).count()) === 1);
  await agent("packed").locator(id("market-install-open")).click();
  await page.click(id("market-install"));
  await until("what went wrong is said", async () => (await said(agent("packed"))).includes("Did not work"));
  await agent("packed").locator(id("market-agent-open")).click();
  check("with what npm printed", (await textOf(page, id("market-failed"))).includes("no such package"));
  await shot(page, "10-npm-failed");
  await page.keyboard.press("Escape");

  // Install
  await page.fill(id("market-search"), "acme code");
  await agent("acme").locator(id("market-install-open")).click();
  const facts = await textOf(page, id("market-facts"));
  check("everything is there before", ["Acme Inc.", "1.0.0", "MIT", `${origin}/acme-1.0.0.tar.gz`, "bin/acme --acp", "ACME_ACP=1", archive("1.0.0").sha256].every((part) => facts.includes(part)), facts);
  check("and what nobody checks", (await textOf(page, id("market-trust"))).includes("Nobody checks what it does") && (await count(page, id("market-decides"))) === 1);
  await shot(page, "11-install");
  // The list changes while the dialog is open, for example because another window looked.
  const right = replies.get("/registry.json")!;
  const binary = { archive: `${origin}/other.tar.gz`, cmd: "./bin/acme", args: ["--other"], sha256: archive("1.0.0").sha256 };
  list({ ...acme("1.0.0"), distribution: { binary: { [system]: binary } } });
  await home(page, "POST", "/market/look", { what: "agents", force: true });
  await until("the dialog says that something changed", async () => (await count(page, id("market-changed"))) === 1);
  check("it still shows what the user saw, and installs nothing", (await textOf(page, id("market-facts"))) === facts && (await count(page, id("market-install"))) === 0);
  await shot(page, "11-changed");
  await page.click(id("market-show-new"));
  check("the new one has to be looked at", (await textOf(page, id("market-facts"))).includes("--other") && (await count(page, id("market-install"))) === 1 && !asked.includes("/other.tar.gz"));
  await page.keyboard.press("Escape");
  replies.set("/registry.json", right);
  await look();
  await agent("acme").locator(id("market-install-open")).click();
  await until("the first one is back", async () => (await textOf(page, id("market-facts"))) === facts);
  replies.get("/acme-1.0.0.tar.gz")!.slow = true;
  await page.click(id("market-install"));
  await until("it downloads", async () => (await said(agent("acme"))).includes("Downloading"));
  await shot(page, "12-downloads");
  await page.click(id("market-stop"));
  await isIn("acme", "none");
  replies.get("/acme-1.0.0.tar.gz")!.slow = false;
  await agent("acme").locator(id("market-install-open")).click();
  await page.click(id("market-install"));
  await isIn("acme", "installed");
  await shot(page, "13-installed");
  await agent("acme").locator(id("market-agent-details")).click();
  await shot(page, "14-details");
  await page.keyboard.press("Escape");

  // Use it
  await page.click(id("rail-sessions"));
  await page.click(id("new-session"));
  await chooseAgent(page, "acme");
  await typeFolder(page, work);
  await page.fill(id("new-session-text"), "printenv");
  await page.click(id("new-session-start"));
  await until("a session works with it", async () => (await textOf(page, ".rows")).includes("ACME_BUILD=1.0.0"));
  await shot(page, "15-session");

  // Update, with a wrong hash first
  const wrong = "ab".repeat(32);
  list(acme("2.0.0", { sha256: wrong }));
  await page.click(id("rail-market"));
  await page.click(id("market-agents"));
  await look();
  const isSaid = (name: string, ...parts: string[]) => until(`${name} says ${parts.join(", ")}`, async () => { const now = await said(agent(name)); return parts.every((part) => now.includes(part)); });
  await isSaid("acme", "Ready", "Answered just now");
  await isSaid("out", "Not used here yet");
  await home(page, "POST", "/sessions", { agent: "out", folder: work, text: "hello" });
  await isSaid("out", "Sign-in needed", "Was signed out just now");
  await page.fill(id("market-search"), "");
  await page.click(`label:has(${id("market-filter-needs")})`);
  await until("it needs attention", async () => (await agent("out").count()) === 1 && (await agent("pretend").count()) === 0);
  await shot(page, "15-sign-in-needed");
  await agent("out").locator(id("market-sign-in")).click();
  await page.locator(id("sign-in-method")).waitFor();
  await page.click(id("sign-in-continue"));
  await until("it is signed in", async () => (await count(page, id("sign-in"))) === 0);
  await page.click(`label:has(${id("market-filter-all")})`);
  await isSaid("out", "Ready", "Was signed in just now");
  await page.fill(id("market-search"), "acme code");
  await until("there is an update", async () => (await said(agent("acme"))).includes("2.0.0 is available"));
  await agent("acme").locator(id("market-agent-details")).click();
  await until("it says both versions", async () => (await textOf(page, id("market-facts"))).includes("1.0.0 now, then 2.0.0"));
  await page.click(id("market-install"));
  await until("a wrong hash is said", async () => (await said(agent("acme"))).includes("Wrong hash"));
  await agent("acme").locator(id("market-agent-details")).click();
  check("with both", (await textOf(page, id("market-failed"))).includes(wrong) && (await textOf(page, id("market-failed"))).includes(archive("2.0.0").sha256));
  await shot(page, "16-wrong-hash");
  await page.keyboard.press("Escape");
  const versions = () => readdirSync(join(data, "agents/acme")).map((name) => name.split("-")[0]).join();
  check("the one before stays", versions() === "1.0.0", versions());
  list(acme("2.0.0", { sha256: null }));
  await look();
  await until("the list has the other entry", async () => (await said(agent("acme"))).includes("2.0.0 is available"));
  await agent("acme").locator(id("market-agent-details")).click();
  await until("one without a hash says so", async () => (await count(page, id("market-no-hash"))) === 1);
  await shot(page, "17-no-hash");
  await page.click(id("market-install"));
  await until("it is the new one", async () => (await agent("acme").locator("code").textContent()) === "2.0.0" && (await agent("acme").getAttribute("data-state")) === "installed");

  // After a start without the registry
  await app.close();
  apps.pop();
  for (const path of replies.keys()) replies.set(path, { status: 503, body: "" });
  ({ app, page } = await launch(env));
  apps.push(app);
  await page.click(id("rail-market"));
  await page.fill(id("market-search"), "boxed");
  await until("what was found is still there", async () => (await row("io.github.acme/boxed").count()) === 1);
  await page.click(id("market-agents"));
  await until("the agents too", async () => (await agent("acme").getAttribute("data-state").catch(() => "")) === "installed" && (await count(page, `${id("market-agent")} .agent`)) > 30);
  await look();
  await until("the list says how old it is", async () => (await age()).startsWith("The registry is busy. This is the list from"));
  await shot(page, "18-without");

  // On another server
  await hetzner.start();
  await hetzner.ask("POST", "/sessions", { agent: "pretend", folder: project("there/website"), text: "text Hello" });
  const { me, door } = await home<{ me: string; door: number }>(page, "GET", "/shared");
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "This Mac", addresses: [`http://127.0.0.1:${door}`] } });
  const { invitation } = await home<{ invitation: string }>(page, "POST", "/shared/invite", {});
  await hetzner.ask("POST", "/shared/join", { invitation, name: "hetzner-1", control: true });
  list(acme("2.0.0"));
  replies.set("/acme-2.0.0.tar.gz", { body: archive("2.0.0").body });
  await page.locator(id("market-server")).click({ timeout: 30_000 });
  await page.locator('[role="menuitemradio"], [role="option"]').filter({ hasText: "hetzner-1" }).click();
  await until("the other server has its own list", async () => (await agent("acme").count()) === 1 && (await agent("acme").getAttribute("data-state")) === "none", 20_000);
  await isSaid("acme", "Also on ");
  await shot(page, "19-other-server");
  await agent("acme").locator(id("market-install-open")).click();
  check("the dialog says where", (await dialog()).includes("It runs on hetzner-1"), await dialog());
  await page.click(id("market-install"));
  await isIn("acme", "installed");
  check("it is there", existsSync(join(folder, "hetzner-1/agents/acme")) && (await hetzner.ask<{ agents: { id: string }[] }>("GET", "/agents")).agents.some((one) => one.id === "acme"));
  await agent("acme").locator(id("market-agent-details")).click();
  await page.click(id("market-remove-open"));
  await shot(page, "20-remove");
  await page.click(id("market-remove"));
  await until("it is gone", async () => (await textOf(page, id("market-done"))) === "Acme Code is removed from hetzner-1.");
  await until("with its files", async () => !existsSync(join(folder, "hetzner-1/agents/acme")) || readdirSync(join(folder, "hetzner-1/agents/acme")).length === 0);
  check("here it stays", (await home<{ agents: { id: string }[] }>(page, "GET", "/agents")).agents.some((one) => one.id === "acme"));

  const files = readdirSync(data, { recursive: true, withFileTypes: true }).filter((file) => file.isFile()).map((file) => readFileSync(join(file.parentPath, file.name)));
  check("no key is in a file of the server", files.length > 0 && files.every((file) => !file.includes(secret)), files.length);
} catch (error) {
  check("the suite ran to its end", false, String(error));
  for (const [i, app] of apps.entries()) await shot(app.windows()[0]!, `failed-${i}`).catch(() => {});
} finally {
  for (const app of apps) await app.close().catch(() => {});
  await hetzner.stop();
  openGate();
  registry.closeAllConnections();
  registry.close();
  rmSync(folder, { recursive: true, force: true });
}
finish();
