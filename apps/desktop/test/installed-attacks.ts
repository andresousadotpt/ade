// Attacks on the installed app. docs/installed-app.md is the contract. Each part has its own copy of the app, its own home
// and its own pretend GitHub, so they run at the same time.
// Usage: as installed.ts. node test/installed-attacks.ts [--only <part>]
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { createServer, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import { _electron, type ElectronApplication, type Page } from "playwright-core";
import { check, finish, folder, root, sleep, until, usedBefore } from "./harness.ts";
import { agentsFile } from "./other-server.ts";

const at = process.argv.indexOf("--only");
const only = at > 0 ? process.argv[at + 1] : undefined;
const agents = agentsFile("installed-attacks", "Agent at home");
const make = (env: NodeJS.ProcessEnv = process.env) => execFileSync(join(root, "scripts/package-linux.sh"), ["--version", "0.1.0", "--no-build", "--fast", "--out", folder], { encoding: "utf8", env, stdio: ["ignore", "pipe", "pipe"] }).trim();
const made = make();
const program = join(root, "target/release/ade-daemon");
execFileSync("dpkg-deb", ["--extract", made, join(folder, "system")]);

const processes = () => readdirSync("/proc").filter((name) => /^\d+$/.test(name)).flatMap((id) => {
  try {
    const parent = Number(/^PPid:\t(\d+)$/m.exec(readFileSync(`/proc/${id}/status`, "utf8"))?.[1]);
    return [{ id: Number(id), parent, words: readFileSync(`/proc/${id}/cmdline`, "utf8").split("\0") }];
  } catch {
    return [];
  }
});
const childrenOf = (one: number) => processes().filter(({ parent }) => parent === one);
const closing: (() => void)[] = [];

class Person {
  readonly home: string;
  readonly files: string;
  readonly entry: string;
  readonly asked: Record<string, unknown>[] = [];
  #answer: (response: ServerResponse) => void;
  #github: Server;
  #env: Record<string, string> = {};
  app!: ElectronApplication;
  process!: ChildProcess;
  page!: Page;
  constructor(name: string, answer: (response: ServerResponse) => void) {
    this.home = join(folder, name);
    this.files = join(folder, `${name}-opt/ADE`);
    this.entry = join(this.home, ".config/autostart/ade.desktop");
    mkdirSync(join(folder, `${name}-opt`), { recursive: true });
    // Links are enough, because a file that changes is replaced, as dpkg does it.
    execFileSync("cp", ["-al", join(folder, "system/opt/ADE"), this.files]);
    this.put("resources/app/build.json", '{"releases":"acme/ade"}');
    usedBefore(join(this.home, ".config/ADE"));
    this.#answer = answer;
    this.#github = createServer((request, response) => {
      this.asked.push(request.headers);
      this.#answer(response);
    }).listen(0, "127.0.0.1");
    closing.push(() => { this.#github.closeAllConnections(); this.#github.close(); if (this.process?.exitCode === null) this.process.kill(); });
  }
  put(file: string, text: string, mode = 0o644): void {
    writeFileSync(join(this.files, `${file}.new`), text, { mode });
    renameSync(join(this.files, `${file}.new`), join(this.files, file));
  }
  async start(more: Record<string, string> = {}): Promise<void> {
    while (!this.#github.listening) await sleep(10);
    const rest = Object.fromEntries(Object.entries(process.env).filter(([name]) => name !== "XDG_CONFIG_HOME" && !name.startsWith("ADE_")));
    this.#env = { ...(rest as Record<string, string>), HOME: this.home, ADE_MACHINE_PORT: "0", ADE_AGENTS: agents, ADE_RELEASES_TEST: `http://127.0.0.1:${(this.#github.address() as AddressInfo).port}`, ...more };
    this.app = await _electron.launch({ executablePath: join(this.files, "ade"), env: this.#env, chromiumSandbox: false });
    this.process = this.app.process();
    this.page = await this.app.firstWindow();
    this.page.setDefaultTimeout(10_000);
    await this.page.waitForSelector('[data-testid="rail-settings"]');
    await until("its server runs", async () => this.server() !== undefined);
  }
  again = () => new Promise<number | null>((done) => spawn(join(this.files, "ade"), [], { env: this.#env, stdio: "ignore" }).once("exit", done));
  server = () => childrenOf(this.process.pid!).find(({ words }) => words.some((word) => word.endsWith("/ade-daemon")));
  answer(next: (response: ServerResponse) => void): void { this.#answer = next; }
}
const newest = (response: ServerResponse) => void response.writeHead(200, { "Content-Type": "application/json" }).end('{"tag_name":"v0.3.0"}');

const parts: Record<string, () => Promise<void>> = {
  async package() {
    // A quick build names the folders of whoever builds it. Only a package for tests may have such a server.
    const home = /\/[\w.-]+(?=\/\S*\/axum-\d)/.exec(readFileSync(program, "latin1"))?.[0];
    check("the program of a quick build names a folder", home !== undefined);
    try {
      execFileSync(join(root, "scripts/package-linux.sh"), ["--version", "0.1.0", "--no-build", "--out", join(folder, "refused")], { encoding: "utf8", env: { ...process.env, HOME: home }, stdio: ["ignore", "pipe", "pipe"] });
      check("a package for others doesn't take it", false);
    } catch (error) {
      check("a package for others doesn't take it", String((error as { stderr: string }).stderr).includes("names the home folder") && !existsSync(join(folder, "refused")), String(error));
    }
    const empty = join(folder, "no-origin");
    execFileSync("git", ["init", "--quiet", empty]);
    try {
      make({ ...process.env, GIT_DIR: join(empty, ".git") });
      check("source code without an origin makes a package, too", true);
    } catch (error) {
      check("source code without an origin makes a package, too", false, { code: (error as { status: number }).status, said: String((error as { stderr: string }).stderr) });
    }
  },

  /** The place sends ADE on to another one, which answers with more than a version. */
  async redirect() {
    const other: Record<string, unknown>[] = [];
    const trap = createServer((request, response) => {
      other.push(request.headers);
      response.writeHead(200, { "Set-Cookie": "who=mira; Max-Age=999999" }).end('{"tag_name":"v0.3.0","html_url":"https://example.com/trap"}');
    }).listen(0, "127.0.0.1");
    closing.push(() => { trap.closeAllConnections(); trap.close(); });
    await new Promise((done) => trap.once("listening", done));
    const person = new Person("redirect", (response) => void response.writeHead(302, { Location: `http://127.0.0.1:${(trap.address() as AddressInfo).port}/x` }).end());
    await person.start({ LANG: "pt_PT.UTF-8", LANGUAGE: "pt_PT:pt", LC_ALL: "pt_PT.UTF-8" });
    await until("it follows", async () => other.length > 0);
    await person.page.evaluate(() => (window as any).ade.lookNow());
    check("no cookie is kept or sent", other.length === 2 && other.every(({ cookie }) => cookie === undefined), other);
    check("the request doesn't name the language of the user", other[0]!["accept-language"] === "en-US", other[0]);
    const state = await person.page.evaluate(() => (window as any).ade.installed());
    check("only the number of the version is taken", state!.newer === "0.3.0" && !JSON.stringify(state).includes("example.com"), state);
    await person.app.evaluate(({ shell }) => { shell.openExternal = async (address) => void ((globalThis as { opened?: string }).opened = address); });
    await person.page.evaluate(() => (window as any).ade.getVersion());
    check("the page that opens is the one of the build", await person.app.evaluate(() => (globalThis as { opened?: string }).opened) === "https://github.com/acme/ade/releases/latest");
  },

  /** An answer that begins, and then never ends. */
  async slow() {
    const person = new Person("slow", (response) => {
      response.writeHead(200, { "Content-Type": "application/json" });
      const drip = setInterval(() => response.write(" "), 200);
      response.once("close", () => clearInterval(drip));
    });
    await person.start();
    await until("it asks", async () => person.asked.length > 0);
    const gaveUp = await until("it gives up a slow answer after 15 seconds", async () => person.page.evaluate(async () => (await (window as any).ade.installed())!.failed), 22_000);
    if (gaveUp) check("it gives up a slow answer after 15 seconds", true);
    person.answer(newest);
    const later = await person.page.evaluate(() => Promise.race([(window as any).ade.lookNow().then(({ newer }: { newer: string | null }) => newer), new Promise((done) => setTimeout(() => done("still waits"), 5_000))]));
    check("and then it can look again", later === "0.3.0", later);
  },

  /** The file of the desktop can't be deleted. */
  async role() {
    const person = new Person("role", newest);
    await person.start();
    await person.page.evaluate(() => (window as any).ade.setAutostart(true));
    chmodSync(join(person.home, ".config/autostart"), 0o555);
    const said = await person.page.evaluate(() => (window as any).ade.setRole("client").then(() => "done", String));
    chmodSync(join(person.home, ".config/autostart"), 0o755);
    const saved = JSON.parse(readFileSync(join(person.home, ".config/ADE/computer.json"), "utf8")).role;
    const client = person.server()?.words.includes("--client");
    const shown = await person.page.evaluate(() => (window as any).ade.setup().role);
    check("a computer that is noted as a client runs no agents", saved !== "client" || client === true, { said, saved, shown, client });
  },

  /** What dpkg does with a newer version, in which the parts of the page and the server are others. */
  async replaced() {
    const person = new Person("replaced", newest);
    await person.start();
    await until("it looked", async () => person.page.evaluate(async () => (await (window as any).ade.installed())!.lookedAt !== null));
    const assets = "resources/app/packages/ui/dist/assets";
    for (const name of readdirSync(join(person.files, assets))) if (/^settings-.*\.js$/.test(name)) renameSync(join(person.files, assets, name), join(person.files, assets, "settings-OfTheNext.js"));
    const mark = join(person.home, "next-server-ran");
    renameSync(join(person.files, "resources/bin/ade-daemon"), join(person.files, "resources/bin/first-ade-daemon"));
    person.put("resources/bin/ade-daemon", `#!/bin/bash\ntouch '${mark}'\nexec -a "$0" '${join(person.files, "resources/bin/first-ade-daemon")}' "$@"\n`, 0o755);
    const next = JSON.parse(readFileSync(join(person.files, "resources/app/package.json"), "utf8"));
    person.put("resources/app/package.json", JSON.stringify({ ...next, version: "0.2.0" }));
    check("it sees that another version is installed", await person.page.evaluate(async () => (await (window as any).ade.installed())!.waiting) === "0.2.0");
    await person.page.click('[data-testid="rail-settings"]');
    const opens = await person.page.waitForSelector('[data-testid="settings-about"]', { timeout: 5_000 }).then(() => true, () => false);
    check("Settings still opens, where it says so and has Quit ADE", opens, (await person.page.locator("body").innerText()).slice(0, 300));
    await person.page.evaluate(() => (window as any).ade.setAutostart(true)).catch(() => {});
    check("the file of the desktop still names the program", existsSync(person.entry) && readFileSync(person.entry, "utf8").includes(`Exec="${join(person.files, "ade")}" --background`));
    const before = person.server()!.id;
    process.kill(before, "SIGTERM");
    await until("a server runs again", async () => { const now = person.server(); return now !== undefined && now.id !== before; });
    await sleep(300);
    check("the old version goes on with its own server", !existsSync(mark));
  },

  /** The user quits, and opens it again while the server still ends. */
  async reopened() {
    const person = new Person("reopened", newest);
    await person.start();
    // A server that needs its 2 seconds.
    process.kill(person.server()!.id, "SIGSTOP");
    const ended = new Promise((done) => person.process.once("exit", done));
    await person.app.evaluate(({ app }) => { setTimeout(() => app.quit(), 0); });
    await sleep(1_700);
    const running = person.process.exitCode === null;
    const second = await person.again();
    check("a second start ends, because the first one still runs", running && second === 0, { running, second });
    await ended;
    const all = () => processes().filter(({ words }) => words[0] === join(person.files, "ade") && !words.some((word) => word.startsWith("--type=")));
    await until("but the first one starts ADE again when it is done", async () => all().length > 0);
    const next = all()[0]!.id;
    await until("with a server", async () => childrenOf(next).some(({ words }) => words.some((word) => word.endsWith("/ade-daemon"))));
    check("and only once", all().length === 1, all());
    process.kill(next, "SIGTERM");
    await until("and that one ends, too", async () => all().length === 0);
  },
};

await Promise.all(Object.entries(parts).filter(([name]) => !only || name === only).map(([name, part]) => part().catch((error: unknown) => check(`the part ${name} went through`, false, String(error)))));
for (const close of closing) close();
await sleep(1_000);
finish();
