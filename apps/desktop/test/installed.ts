// The package for Linux: its first run, starting with the computer, and a second version over the first one.
// It unpacks the package into a folder, so nothing is installed here. With --system it installs it for real:
// only scripts/check-package.sh does that, in a container, and it says so with ADE_IN_CONTAINER=1.
// Usage: pnpm build && cargo build --release && cargo build --release --example fake_agent, then:
// node test/installed.ts [--shots <folder>] [--system <folder with both packages>]
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { accessSync, constants, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { homedir } from "node:os";
import { join } from "node:path";
import { _electron, type ElectronApplication, type Page } from "playwright-core";
import { argument, check, finish, folder, root, shot, typeFolder, until } from "./harness.ts";
import { agentsFile, project } from "./other-server.ts";

const id = (name: string) => `[data-testid="${name}"]`;
const row = (name: string) => `[data-setting="${name}"]`;
const textOf = async (page: Page, selector: string) => (await page.locator(selector).first().textContent()) ?? "";
const count = (page: Page, selector: string) => page.locator(selector).count();

// Two versions of the same app
const system = argument("--system");
if (system && process.env.ADE_IN_CONTAINER !== "1") throw new Error("--system installs and removes ADE on this computer. Use scripts/check-package.sh");
const place = JSON.stringify({ releases: "acme/ade" });
const install = (version: string) => {
  if (system) {
    const made = join(system, readdirSync(system).find((name) => name.startsWith(`ade_${version}_`))!);
    execFileSync("sudo", ["apt-get", "install", "--yes", "--no-install-recommends", made], { stdio: "ignore" });
    execFileSync("sudo", ["tee", "/opt/ADE/resources/app/build.json"], { input: place });
    return made;
  }
  const made = execFileSync(join(root, "scripts/package-linux.sh"), ["--version", version, "--no-build", "--fast", "--out", folder], { encoding: "utf8" }).trim();
  execFileSync("dpkg-deb", ["--extract", made, join(folder, "system")]);
  // Where this copy of the source code comes from is not for a test.
  writeFileSync(join(folder, "system/opt/ADE/resources/app/build.json"), place);
  return made;
};
const program = system ? "/opt/ADE/ade" : join(folder, "system/opt/ADE/ade");
const first = install("0.1.0");
const has = execFileSync("dpkg-deb", ["--contents", first], { encoding: "utf8", maxBuffer: 16 * 1024 * 1024 }).split("\n");
check("everything in the package belongs to root", has.filter(Boolean).every((line) => line.includes(" root/root ")));
check("only the sandbox of Chromium has special rights", has.filter((line) => /^...[sS]|^......[sS]/.test(line)).map((line) => line.split(" ").at(-1)).join() === "./opt/ADE/chrome-sandbox");
check("nobody else can write there", has.filter((line) => line && !line.startsWith("l")).every((line) => line[5] !== "w" && line[8] !== "w"));
const scripts = execFileSync("dpkg-deb", ["--info", first], { encoding: "utf8" });
check("and it runs no scripts", !/\b(pre|post)(inst|rm)\b/.test(scripts), scripts);

// A pretend GitHub
let answer: { status: number; body: unknown } = { status: 404, body: {} };
const asked: { url: string | undefined; headers: string }[] = [];
const github = createServer((request, response) => {
  asked.push({ url: request.url, headers: JSON.stringify(request.headers) });
  response.writeHead(answer.status, { "Content-Type": "application/json" }).end(JSON.stringify(answer.body));
}).listen(0, "127.0.0.1");
await new Promise((done) => github.once("listening", done));

const home = system ? homedir() : join(folder, "person");
mkdirSync(home, { recursive: true });
const { ADE_URL, ADE_TOKEN, ADE_USER_DATA, ADE_DATA, ADE_DAEMON, ADE_WINDOW, ADE_BENCH, XDG_CONFIG_HOME, ...rest } = process.env;
const env = {
  ...(rest as Record<string, string>), HOME: home, ADE_MACHINE_PORT: "0", ADE_AGENTS: agentsFile("installed", "Agent at home"),
  ADE_RELEASES_TEST: `http://127.0.0.1:${(github.address() as AddressInfo).port}`,
};
const entry = join(home, ".config/autostart/ade.desktop");

let app: ElectronApplication | undefined;
let running: ChildProcess | undefined;
const ended = () => running!.exitCode !== null;
async function start(...args: string[]): Promise<Page> {
  app = await _electron.launch({ executablePath: program, args, env, chromiumSandbox: system !== undefined });
  running = app.process();
  const page = await app.firstWindow();
  page.setDefaultTimeout(10_000);
  page.on("pageerror", (error) => check("no page errors", false, String(error)));
  return page;
}
const isSeen = () => app!.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().some((window) => window.isVisible()));
/** What the user does with the button of the window. */
const closeWindow = () => app!.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]!.close());
/** Starts it once more, as from the list of apps. Gives how that one ended. */
const again = (...args: string[]) => new Promise<number | null>((done) => spawn(program, args, { env, stdio: "ignore" }).once("exit", done));
const settings = async (page: Page, name: string) => {
  if ((await count(page, id("settings"))) === 0) await page.click(id("rail-settings"));
  await page.click(id(`settings-${name}`));
};
const about = (page: Page) => textOf(page, row("version"));

try {
  let page = await start();
  await page.waitForSelector(`${id("first-run")}[data-screen="role"]`);
  check("its first run begins", existsSync(join(home, ".config/ADE/computer.json")));
  await shot(page, "1-first-run");
  // Chromium draws the buttons of the window itself, in the empty strip at the top.
  const strip = await page.evaluate(() => {
    const { windowControlsOverlay: overlay } = navigator as unknown as { windowControlsOverlay: { getTitlebarAreaRect: () => DOMRect } };
    return { left: innerWidth - overlay.getTitlebarAreaRect().width, height: overlay.getTitlebarAreaRect().height };
  });
  check("the window has its buttons", strip.left > 60 && strip.height === 36, strip);
  if (system) {
    const pages = readdirSync("/proc").filter((name) => /^\d+$/.test(name)).flatMap((process) => {
      try {
        return readFileSync(`/proc/${process}/cmdline`, "utf8").includes("--type=renderer") ? [readFileSync(`/proc/${process}/status`, "utf8")] : [];
      } catch {
        return [];
      }
    });
    check("its page is locked up in the sandbox of Chromium", pages.length > 0 && pages.every((status) => /^Seccomp:\t2$/m.test(status) && /^NSpid:\t\d+\t/m.test(status)), pages);
    const mayWrite = ["/opt/ADE", program, "/opt/ADE/resources/app/build.json"].filter((path) => {
      try {
        accessSync(path, constants.W_OK);
        return true;
      } catch {
        return false;
      }
    });
    check("what the user starts can't change the app", mayWrite.length === 0, mayWrite);
  }
  await page.click(id("first-continue"));
  await until("its own server finds the agent", async () => (await count(page, id("first-agent"))) === 1);
  await typeFolder(page, project("work/acme-api"));
  await page.fill(id("new-session-text"), "Say hello");
  await until("the task can start", async () => page.locator(id("new-session-start")).isEnabled());
  await page.click(id("new-session-start"));
  await until("the agent answers", async () => (await textOf(page, "body")).includes("You said: Say hello"));

  // Start when you log in
  await settings(page, "computer");
  check("it doesn't start with the computer by itself", (await textOf(page, row("autostart"))).includes("Off") && !existsSync(entry));
  check("and then it needs no other way to quit", (await count(page, row("quit"))) === 0);
  await page.click(id("autostart"));
  await until("it is on", async () => (await textOf(page, row("autostart"))).includes("On"));
  const file = readFileSync(entry, "utf8");
  check("the file of the desktop starts this program without a window", file.includes(`\nExec="${program}" --background\n`), file);
  await shot(page, "2-start-when-you-log-in");
  writeFileSync(entry, `${file}Hidden=true\n`);
  await settings(page, "about");
  await page.reload();
  await settings(page, "computer");
  await until("it sees that another program turned it off", async () => (await textOf(page, row("autostart"))).includes("Off"));
  await page.click(id("autostart"));
  await until("and it can be on again", async () => (await textOf(page, row("autostart"))).includes("On") && readFileSync(entry, "utf8") === file);

  await closeWindow();
  await until("closing the window hides it", async () => !(await isSeen()));
  check("and ADE goes on", !ended());
  check("a start with the computer ends at once when one runs", (await again("--background")) === 0 && !(await isSeen()));
  check("a start from the list of apps, too", (await again()) === 0);
  await until("but it shows the window", isSeen);

  // A newer version
  await app!.evaluate(({ shell }) => { (globalThis as { opened?: string[] }).opened = []; shell.openExternal = async (address) => void (globalThis as { opened?: string[] }).opened!.push(address); });
  await settings(page, "about");
  await until("ADE has looked for a newer version", async () => (await about(page)).includes("There is no newer version"));
  check("it asks for the newest release, and says nothing about the user", asked.length === 1 && asked[0]!.url === "/repos/acme/ade/releases/latest" && !/cookie|authorization|linux|electron|0\.1\.0/i.test(asked[0]!.headers), asked);
  check("there is no sign on Settings", (await count(page, id("rail-settings-dot"))) === 0);
  const look = async (status: number, body: unknown) => {
    const before = asked.length;
    answer = { status, body };
    await page.click(id("look-now"));
    await until("it has looked", async () => asked.length === before + 1 && page.locator(id("look-now")).isEnabled());
  };
  for (const [what, body] of Object.entries({
    "an older one": { tag_name: "v0.0.9" }, "the same one": { tag_name: "v0.1.0" }, "one for trying": { tag_name: "v0.3.0", prerelease: true },
    "one that isn't out": { tag_name: "v0.3.0", draft: true }, "something else": { tag_name: "v0.3.0; get it at https://example.com" }, "nothing": [],
  })) {
    await look(200, body);
    check(`${what} is no newer version`, (await about(page)).includes("There is no newer version"), await about(page));
  }
  await look(500, {});
  await until("it says when nobody answered", async () => (await about(page)).includes("GitHub did not answer. The last look was"));
  await look(200, { tag_name: "v0.2.0", html_url: "https://example.com/trap" });
  await until("it says what is new", async () => (await about(page)).includes("ADE 0.2.0 is here. You have 0.1.0"));
  await shot(page, "3-newer");
  await page.click(id("get-version"));
  const opened = () => app!.evaluate(() => (globalThis as { opened?: string[] }).opened!);
  await until("the page with it opens in the browser", async () => (await opened()).length === 1);
  check("at an address that is not from the answer", (await opened()).join() === "https://github.com/acme/ade/releases/latest", await opened());
  await page.click(id("rail-settings"));
  await until("the page is closed", async () => (await count(page, id("settings"))) === 0);
  check("Settings has a sign", (await page.locator(id("rail-settings")).getAttribute("aria-label")) === "Settings, ADE 0.2.0 is here" && (await count(page, id("rail-settings-dot"))) === 1);
  await settings(page, "about");
  await page.click(id("looking"));
  await until("without looking, nothing is new", async () => (await textOf(page, row("looking"))).includes("Off") && !(await about(page)).includes("0.2.0"));
  check("and it can't look now", (await count(page, id("look-now"))) === 0);

  // The next version comes while the first one runs
  install("0.2.0");
  await page.reload();
  await settings(page, "about");
  await until("it says that another version waits", async () => (await about(page)).includes("ADE 0.2.0 is installed. Quit and open ADE to use it"));
  await shot(page, "4-installed");
  await page.click(id("quit"));
  await until("ADE ends", async () => ended());
  page = await start("--background");
  await page.waitForSelector(id("rail-settings"), { state: "attached" });
  check("a start with the computer shows no window", !(await isSeen()));
  await until("the session from before is there", async () => (await textOf(page, "body")).includes("Say hello"));
  await again();
  await until("the list of apps shows it", isSeen);
  await settings(page, "about");
  check("it is the second version", (await textOf(page, `${row("version")} .status`)) === "0.2.0");
  check("and still doesn't look for newer ones", (await textOf(page, row("looking"))).includes("Off"));
  await settings(page, "computer");
  check("it still starts with the computer", (await textOf(page, row("autostart"))).includes("On"));
  await page.click(id("autostart"));
  await until("turned off, its file is gone", async () => (await textOf(page, row("autostart"))).includes("Off") && !existsSync(entry));
  await page.click(id("autostart"));
  await until("it is on once more", async () => existsSync(entry) && page.locator(id("role-switch")).isEnabled());
  await page.click(id("role-switch"));
  await page.click(id("role-stop"));
  await until("a computer that only controls others doesn't start it", async () => !existsSync(entry) && (await count(page, `${id("first-run")}[data-screen="none"]`)) === 1);
  await closeWindow().catch(() => {});
  await until("and closing the window ends ADE", async () => ended());
  check("only the first look asked by itself", asked.length === 9, asked.length);
  if (system) {
    execFileSync("sudo", ["apt-get", "remove", "--yes", "ade"], { stdio: "ignore" });
    check("removing it takes the app, and leaves what the user has", !existsSync("/opt/ADE") && !existsSync("/usr/share/applications/ade.desktop") && existsSync(join(home, ".config/ADE/server/ade.sqlite3")));
  }
} catch (error) {
  check("the suite went through", false, String(error));
} finally {
  if (running?.exitCode === null) running.kill();
  github.close();
}
finish();
