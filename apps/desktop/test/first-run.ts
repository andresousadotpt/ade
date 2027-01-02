// The first run with an empty folder, in both roles, and changing the role later.
// Usage: cargo build && cargo build --example fake_agent, build the app, then:
// node test/first-run.ts [--target <cargo target folder>] [--app <folder with the built app>] [--shots <folder>]
import { readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, root, shot, typeFolder, until } from "./harness.ts";
import { agentsFile, home, Other, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent()) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();
const screen = (page: Page, wanted: string) => until(`the screen "${wanted}" is there`, async () => (await count(page, `${id("first-run")}[data-screen="${wanted}"]`)) === 1, 20_000);
const isOpen = (page: Page) => until("the app is open", async () => (await count(page, id("rail-settings"))) === 1 && (await count(page, id("first-run"))) === 0, 20_000);
const saved = (name: string) => JSON.parse(readFileSync(join(folder, `${name}-user/computer.json`), "utf8")) as { role: string | null; step: string };
const isSaved = (name: string, role: string | null, step: string) => until(`${String(role)} and ${step} are saved`, async () => JSON.stringify(saved(name)) === JSON.stringify({ role, step }));

const tailnet = join(folder, "tailnet.json");
const peer = (name: string, Online: boolean) => ({ DNSName: `${name}.example.ts.net.`, OS: "linux", Online });
writeFileSync(tailnet, JSON.stringify({ BackendState: "Running", Self: peer("this-mac", true), Peer: { a: peer("hetzner-1", true), b: peer("homelab", false) } }, null, 2));
const start = (name: string) => launch({
  ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, name), ADE_USER_DATA: join(folder, `${name}-user`), ADE_AGENTS: agentsFile(name, "Agent at home"),
  PATH: `${join(root, "crates/ade-daemon/tests/pretend-computer")}:${process.env.PATH}`, PRETEND_HOME: join(folder, "far"), PRETEND_TAILNET: tailnet,
}, { fresh: true });
type Shared = { me: string; door: number | null; machines: { id: string; name: string; client: boolean; addresses: string[] }[] };
const shared = (page: Page) => home<Shared>(page, "GET", "/shared");

const hetzner = new Other("hetzner-1");
let app: ElectronApplication | undefined;
try {
  // A server
  let page: Page;
  const again = async (name: string) => { await app?.close(); ({ app, page } = await start(name)); };
  await again("mac");
  await screen(page!, "role");
  page = page!;
  check("nothing is chosen yet", JSON.stringify(saved("mac")) === JSON.stringify({ role: null, step: "role" }), saved("mac"));
  check("running agents here is ticked", await page.locator(`${id("role-server")} input`).isChecked());
  const before = await shared(page);
  check("and no agent and no door is there before the choice", before.door === null && (await home<{ agents: unknown[] }>(page, "GET", "/agents")).agents.length === 0, before);
  await shot(page, "1-role");
  await page.keyboard.press(process.platform === "darwin" ? "Meta+n" : "Control+n");
  check("the keys of the app do nothing here", (await count(page, id("first-run"))) === 1);
  await page.click(id("first-restore"));
  await page.waitForSelector(id("restore-pick"));
  await shot(page, "2-restore");
  await page.keyboard.press("Escape");
  await again("mac");
  await screen(page, "role");

  await page.click(id("first-continue"));
  await screen(page, "ready");
  await isSaved("mac", "server", "start");
  await until("its agents are there", async () => (await count(page, id("first-agent"))) === 1);
  check("it says which", (await textOf(page, id("first-agent"))).includes("Agent at home"), await textOf(page, id("first-agent")));
  check("and that nobody knows yet whether it is signed in", (await textOf(page, id("first-agent"))).includes("Not used here yet"), await textOf(page, id("first-agent")));
  check("the door for other computers is open now", (await shared(page)).door !== null);
  await shot(page, "3-ready");
  await page.click(id("first-phone"));
  await page.waitForSelector(id("phones-off"));
  await shot(page, "4-phone");
  await page.keyboard.press("Escape");
  await page.click(id("first-computer"));
  await page.waitForSelector(id("add-invite"));
  await page.keyboard.press("Escape");
  await again("mac");
  await screen(page, "ready");
  const work = project("work/acme-api");
  await typeFolder(page, work);
  await page.fill(id("new-session-text"), "Say hello");
  await until("the task can start", async () => page.locator(id("new-session-start")).isEnabled());
  await page.click(id("new-session-start"));
  await isOpen(page);
  await until("the session of the first task is open", async () => (await textOf(page, "[aria-label='Session'], .chat header, .chat")).includes("Say hello"));
  await isSaved("mac", "server", "done");
  await again("mac");
  await isOpen(page);

  // Only controls others from now on
  await page.click(id("rail-settings"));
  await page.click(id("role-switch"));
  await page.waitForSelector(id("role-facts"));
  check("it says what ends", (await textOf(page, id("role-facts"))).includes("You have no other server"), await textOf(page, id("role-facts")));
  await shot(page, "5-stop");
  await page.click(id("role-stop"));
  await screen(page, "none");
  await isSaved("mac", "client", "done");
  check("its sessions are still in its database", (await home<{ sessions: unknown[] }>(page, "GET", "/sessions")).sessions.length === 1);
  await until("it says what Tailscale says", async () => (await textOf(page, id("none-tailnet"))).includes("Tailscale is connected2 other computers"));
  await shot(page, "6-none");
  await again("mac");
  await screen(page, "none");
  await page.click(id("none-here"));
  await isOpen(page);
  await isSaved("mac", "server", "done");
  await until("the session is back", async () => (await count(page, id("session-row"))) >= 1 || (await textOf(page, "main")).includes("Say hello"));

  // A client from the start
  await hetzner.start();
  await again("laptop");
  await screen(page, "role");
  await page.click(id("role-client"));
  await shot(page, "7-client");
  await page.click(id("first-continue"));
  await screen(page, "none");
  await isSaved("laptop", "client", "start");
  await again("laptop");
  await screen(page, "none");
  await page.click(id("none-join"));
  await page.waitForSelector(id("join-line"));
  check("it offers no way into this computer", (await count(page, id("join-control"))) === 0);
  const { invitation } = await hetzner.ask<{ invitation: string }>("POST", "/shared/invite", {});
  await page.fill(id("join-line"), invitation);
  await page.fill(id("join-name"), "mac-mini");
  await shot(page, "8-join");
  await page.click(id("join-now"));
  await isOpen(page);
  await isSaved("laptop", "client", "done");
  await until("the page of the new server says what is missing", async () => (await textOf(page, id("server-away"))).includes("has not let this app in"), 20_000);
  await shot(page, "9-not-let-in");
  const { me, machines } = await shared(page);
  await until("the other server knows that this one runs no agents", async () => (await hetzner.ask<Shared>("GET", "/shared")).machines.some((machine) => machine.id === me && machine.client && machine.name === "mac-mini"));
  await hetzner.ask("POST", "/shared/control", { machine: me, allowed: true });
  await until("it can be used", async () => (await count(page, `${id("server-page")} >> text=Agent of hetzner-1`)) > 0, 30_000);
  check("this computer is no server here", machines.length === 2 && (await count(page, id("servers-one"))) === 1 && (await count(page, id("servers-self"))) === 1);
  await page.click(id("servers-self"));
  await until("its page has a name, and no address", async () => (await textOf(page, `${id("server-page")} h1`)).startsWith("This") && (await count(page, id("machine-name"))) === 1 && (await count(page, id("machine-address"))) === 0);
  await shot(page, "10-this-computer");
  await page.click(id("servers-shared"));
  await until("it is under the copies, too", async () => (await count(page, id("copy"))) === 2);
  await shot(page, "11-copies");

  // Work on the other one
  const there = project("hetzner-work/storefront");
  await page.click(id("rail-sessions"));
  await until("the form is there", async () => (await count(page, id("new-session-text"))) === 1);
  await typeFolder(page, there);
  await page.fill(id("new-session-text"), "Say hello from far away");
  await until("the task can start there", async () => page.locator(id("new-session-start")).isEnabled(), 20_000);
  await page.click(id("new-session-start"));
  await until("the other server has the session", async () => (await hetzner.sessions()).length === 1);
  await page.click(id("rail-servers"));
  await page.click(id("servers-environment"));
  await page.click(id("variable-add"));
  await page.fill(id("variable-name"), "REGION");
  await page.fill(id("variable-value"), "made-up-region");
  await page.click(id("variable-save"));
  await until("a variable goes to the other server", async () => (await hetzner.ask<{ variables: { name: string }[] }>("GET", "/variables")).variables.some(({ name }) => name === "REGION"), 20_000);
  await page.click(id("rail-settings"));
  await page.waitForSelector(id("settings-computer"));
  check("Settings has no phones of this computer", (await count(page, id("settings-phones"))) === 0);
  await page.click(id("settings-agents"));
  await page.waitForSelector(id("edits-toggle"));
  check("and the shared rules, but no agents of this computer", (await count(page, id("find-agents"))) === 0);
  await page.click(id("settings-computer"));
  await page.waitForSelector(id("role-switch"));
  await shot(page, "12-settings");

  // The other one runs no agents any more. It has to reach this one to say so
  check("Settings says what comes back", (await textOf(page, id("settings"))).includes("phones and apps that could use it before"), await textOf(page, id("settings")));
  await page.click(id("role-switch"));
  await isSaved("laptop", "server", "done");
  await until("this one is a server", async () => (await shared(page).catch(() => undefined))?.door != null, 20_000);
  const { door } = await shared(page);
  const reached = `http://127.0.0.1:${door}`;
  await home(page, "POST", "/shared/items", { item: `machine/${me}`, content: { name: "mac-mini", addresses: [reached] } });
  await until("the other one knows the address", async () => (await hetzner.ask<Shared>("GET", "/shared")).machines.some(({ addresses }) => addresses.includes(reached)), 20_000);
  await hetzner.stop();
  await hetzner.start(true);
  await page.click(id("rail-servers"));
  await page.click(id("servers-all"));
  await until("the list says that it only controls others", async () => (await count(page, id("server"))) === 1 && (await count(page, id("server-clients"))) === 1, 30_000);
  check("with its name", (await textOf(page, id("server-clients"))).includes("hetzner-1 is in the group, too"), await textOf(page, id("server-clients")));
  await shot(page, "13-no-server-any-more");
  await page.click(id("servers-environment"));
  await until("what only it has is counted", async () => (await textOf(page, id("variable-away"))).includes("hetzner-1 only controls other computers. 1 variable is only there"));
  await shot(page, "14-its-variable");

  // A client whose whole group has no server
  await page.click(id("rail-settings"));
  await page.click(id("role-switch"));
  await page.click(id("role-stop"));
  await screen(page, "none");
  check("an invitation has to wait", await page.locator(id("none-join")).isDisabled());
  await page.click(id("none-leave"));
  await page.waitForSelector(id("group-leave-sure"));
  await shot(page, "15-leave");
  await page.keyboard.press("Escape");
  await page.click(id("none-here"));
  await isOpen(page);

  // It can still be taken out of the group
  await page.click(id("rail-servers"));
  await page.click(id("servers-shared"));
  await page.click(id("copy-remove"));
  await page.check(id("remove-retire"));
  await page.click(id("remove-next"));
  await until("the question says what it knows", async () => (await count(page, id("remove-server-variables"))) === 1);
  await shot(page, "16-remove");
  await page.click(id("remove-server-sure"));
  await until("it is gone", async () => (await shared(page)).machines.length === 1 && (await count(page, id("copy"))) === 1);
  await hetzner.stop();
  await hetzner.start();

  // Without a server, and another one that comes while a dialog is open
  await page.click(id("rail-settings"));
  await page.click(id("role-switch"));
  await page.click(id("role-stop"));
  await screen(page, "none");
  check("there is no group to leave", (await count(page, id("none-leave"))) === 0);
  await page.click(id("none-install"));
  await page.waitForSelector(id("install"));
  const next = await hetzner.ask<{ invitation: string }>("POST", "/shared/invite", {});
  await home(page, "POST", "/shared/join", { invitation: next.invitation, name: "mac-mini", control: false });
  await isOpen(page);
  check("a dialog stays when the first server comes", (await count(page, id("install"))) === 1);
} catch (error) {
  check("the suite ran to its end", false, String(error));
  if (app) await shot(app.windows()[0]!, "failed").catch(() => {});
} finally {
  await app?.close().catch(() => {});
  hetzner.network?.close();
  await hetzner.stop();
  rmSync(folder, { recursive: true, force: true });
}
finish();
