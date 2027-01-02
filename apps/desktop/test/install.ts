// A server on another computer, over ssh. The other computer is a pretend one: its ssh runs each command here, with
// another home folder. See crates/ade-daemon/tests/pretend-computer. No real ssh, Tailscale, service or agent is used.
// Usage: cargo build && cargo build --example fake_agent, build the app, then: node test/install.ts [--shots <folder>]
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { connect, createServer, type Server, type Socket } from "node:net";
import { join } from "node:path";
import type { ElectronApplication, Page } from "playwright-core";
import { built, check, finish, folder, launch, root, shot, typeFolder, until } from "./harness.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const named = (testId: string, name: string) => `${id(testId)}[data-name="${name}"]`;
const tabOf = (tab: string) => `${id("server-tab")}[data-tab="${tab}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent()) ?? "";

const far = join(folder, "far");
const data = join(far, ".local/share/ade/data");
const project = join(folder, "acme-api");
for (const path of [data, project]) mkdirSync(path, { recursive: true });
writeFileSync(join(data, "agents.json"), JSON.stringify({ pretend: { name: "Pretend", command: built("examples/fake_agent"), args: [], askMode: "ask" } }));
const tailnet = join(folder, "tailnet.json");
const peer = (name: string, OS: string, Online: boolean) => ({ DNSName: `${name}.example.ts.net.`, OS, Online });
writeFileSync(tailnet, JSON.stringify({ BackendState: "Running", Self: peer("hetzner-1", "linux", true), Peer: { a: { ...peer("hetzner-1", "linux", true), sshHostKeys: ["ssh-ed25519 AAAA"] }, b: peer("mac-mini", "macOS", true), c: peer("old-laptop", "linux", false) } }, null, 2));

/** Below the ports that the system gives to others, so it is still free when the server starts again. */
const freePort = (): Promise<number> => new Promise((done) => {
  const port = 30_000 + Math.floor(Math.random() * 2_000);
  const server = createServer();
  server.once("error", () => done(freePort()));
  server.listen(port, "127.0.0.1", () => server.close(() => done(port)));
});
/** What carries the port to the other computers. It can say that the server there is an old one. */
class Carrier {
  old = false;
  #server: Server;
  #sockets = new Set<Socket>();
  constructor(to: number) {
    this.#server = createServer((near) => {
      const there = connect(to, "127.0.0.1");
      near.pipe(there);
      // As many letters as before, so the length stays right.
      there.on("data", (part: Buffer) => near.write(this.old ? Buffer.from(part.toString("latin1").replace('"version":"0.1.0"', '"version":"0.0.9"'), "latin1") : part));
      for (const [one, other] of [[near, there], [there, near]] as const) {
        this.#sockets.add(one);
        one.on("error", () => other.destroy()).on("close", () => { this.#sockets.delete(one); other.destroy(); });
      }
    });
  }
  listen = (port: number) => new Promise<void>((done) => void this.#server.listen(port, "127.0.0.1", done));
  close(): void {
    this.#server.close();
    for (const socket of this.#sockets) socket.destroy();
  }
}

const [port, carried] = [await freePort(), await freePort()];
const carrier = new Carrier(port);
const service = join(far, ".pretend-service");
const state = (page: Page, wanted: string) => until(`it is ${wanted}`, async () => (await page.locator(`${id("install-state")}[data-state="${wanted}"]`).count()) === 1, 30_000);
let app: ElectronApplication | undefined;
try {
  let page: Page;
  ({ app, page } = await launch({
    ADE_DAEMON: built("ade-daemon"), ADE_DATA: join(folder, "home"), PATH: `${join(root, "crates/ade-daemon/tests/pretend-computer")}:${process.env.PATH}`,
    PRETEND_HOME: far, PRETEND_PORT: String(port), PRETEND_TAILNET: tailnet,
  }));
  const open = async () => {
    if ((await page.locator(id("servers")).count()) === 0) await page.click(id("rail-servers"));
    await page.click(id("servers-all"));
    await page.click(id("server-add"));
    await page.click(id("add-install"));
  };
  await open();
  await page.locator(named("tailnet-machine", "hetzner-1")).waitFor();
  check("the computers of the network are there, and one that is off can't be chosen", (await page.locator(id("tailnet-machine")).count()) === 3 && await page.locator(`${named("tailnet-machine", "old-laptop")} input`).isDisabled());
  check("it says how each one signs in", (await textOf(page, named("tailnet-machine", "hetzner-1"))).includes("Linux, signs in with Tailscale SSH") && (await textOf(page, named("tailnet-machine", "mac-mini"))).includes("signs in with your own ssh"));
  await page.click(named("tailnet-machine", "hetzner-1"));
  await shot(page, "1-tailnet");

  // What goes wrong has its own words
  await page.click(id("install-by-hand"));
  await page.fill(id("install-host"), "ssh -o ProxyCommand=x hetzner-1");
  await page.click(id("install-look"));
  await until("other options are refused", async () => (await textOf(page, id("install-problem"))).includes("-p, -l, -i and -J"));
  await page.fill(id("install-host"), "ade@unknown-key");
  await page.click(id("install-look"));
  await until("an unknown computer has to be met in a terminal first", async () => (await textOf(page, id("install-problem"))).includes("compare the fingerprint"));
  check("the command and the words of ssh are there", (await textOf(page, id("install-log"))).includes("ade@unknown-key 'sh -s look ") && (await textOf(page, id("install-log"))).includes("Host key verification failed"));
  await shot(page, "2-unknown");
  await page.click(id("install-other"));

  // Looking, and then installing
  await page.fill(id("install-host"), "ade@hetzner-1");
  await page.click(id("install-look"));
  await page.locator(id("install-looked")).waitFor();
  check("it has a name and an address already", (await page.inputValue(id("install-name"))) === "hetzner-1" && (await page.inputValue(id("install-address"))) === "http://hetzner-1.example.ts.net:41830");
  check("nothing was changed until now", !existsSync(join(far, ".local/share/ade/bin")) && !existsSync(join(far, ".config")));
  await shot(page, "3-looked");
  await page.fill(id("install-address"), `http://127.0.0.1:${carried}`);
  await page.click(id("install-go"));
  await state(page, "reaching");
  await until("it says how to carry the port", async () => (await page.locator(".carry-help").count()) === 1);
  check("it says what is wrong", (await textOf(page, id("install"))).includes("Can't reach hetzner-1") && (await textOf(page, id("install-state"))).includes(`can't open port ${carried}`), await textOf(page, id("install-state")));
  check("with the command for that port", (await textOf(page, ".carry-help code")) === `tailscale serve --bg --tcp=${carried} tcp://127.0.0.1:41830`);
  await shot(page, "4-reaching");
  await carrier.listen(carried);
  await state(page, "done");
  await shot(page, "5-connected");
  await page.click(id("set-up-agents"));
  await until("it ends with its agents", async () => (await page.locator(id("ready-agent")).count()) === 1);
  check("with the next step", await page.locator(id("ready-session")).isEnabled());
  await shot(page, "5-agents");
  await page.click(id("ready-done"));
  await page.click(named("servers-one", "hetzner-1"));
  await until("the app uses it directly", async () => (await page.locator(".server-facts").count()) === 1 && !(await textOf(page, ".server-facts")).includes("…"));
  await until("its agents are there", async () => (await page.locator(id("server-agent")).count()) === 1);
  check("the page doesn't call the same version old", (await page.locator(id("server-old")).count()) === 0);

  // A session there
  await page.click(id("server-new-session"));
  await typeFolder(page, project);
  await page.fill(id("new-session-text"), "Say hello far away");
  await until("the form is ready", () => page.locator(id("new-session-start")).isEnabled());
  await page.click(id("new-session-start"));
  await until("the agent there answers", async () => (await page.locator(".row.text").count()) > 0);

  // Updating it
  carrier.old = true;
  await page.click(id("rail-servers"));
  await page.click(named("servers-one", "hetzner-1"));
  await page.locator(id("server-old")).waitFor();
  await shot(page, "6-old");
  const before = readFileSync(service, "utf8");
  await page.click(id("server-update"));
  await page.locator(id("install-looked")).waitFor();
  await shot(page, "7-update");
  carrier.old = false;
  await page.click(id("install-go"));
  await state(page, "done");
  check("the new server runs", readFileSync(service, "utf8") !== before);
  await page.click(id("install-done"));
  await until("it is not old any more", async () => (await page.locator(id("server-old")).count()) === 0, 15_000);
  await page.click(id("rail-sessions"));
  await page.locator(".session", { hasText: "Say hello far away" }).click();
  await until("the app is connected again", async () => (await textOf(page, '.composer-bar [role="status"]')) === "", 20_000);
  await page.fill(id("composer"), "And once more");
  await page.press(id("composer"), "Enter");
  await until("the session goes on after the update", async () => (await page.locator(".row.user", { hasText: "And once more" }).count()) === 1 && (await page.locator(".row.text").count()) > 1);

  // Removing it
  await page.click(id("rail-servers"));
  await page.click(named("servers-one", "hetzner-1"));
  await page.click(tabOf("settings"));
  await page.click(id("server-uninstall"));
  await page.locator(id("install-looked")).waitFor();
  await shot(page, "8-uninstall");
  await page.click(id("install-go"));
  await state(page, "done");
  check("nothing of it is left there", !existsSync(join(far, ".local/share/ade")) && !existsSync(join(far, ".config/systemd/user/ade.service")) && !existsSync(service));
  await page.click(id("install-done"));
  await until("and it is not in the list", async () => (await page.locator(id("servers-one")).count()) === 1);
} catch (error) {
  check("the run reached its end", false, String(error));
  const [page] = app?.windows() ?? [];
  if (page) await shot(page, "install-failed").catch(() => {});
} finally {
  await app?.close().catch(() => {});
  carrier.close();
  if (existsSync(service)) process.kill(Number(readFileSync(service, "utf8")));
  rmSync(folder, { recursive: true, force: true });
}
finish();
