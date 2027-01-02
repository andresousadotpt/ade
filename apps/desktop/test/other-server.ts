// Servers that other computers would run, each with its own port and its own data, and a pretend agent.
import { spawn, type ChildProcess } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import type { Page } from "playwright-core";
import { built, folder, proxy } from "./harness.ts";

export const agentsFile = (name: string, title: string, more: object = {}) => {
  const file = join(folder, `${name}.json`);
  writeFileSync(file, JSON.stringify({ pretend: { name: title, command: built("examples/fake_agent"), args: [], askMode: "ask" }, ...more }));
  return file;
};
export const project = (name: string) => {
  const path = join(folder, name);
  mkdirSync(path, { recursive: true });
  return path;
};

/** A server that another computer would run. What others reach goes through a network that can break. */
export class Other {
  readonly name: string;
  #child: ChildProcess | undefined;
  #own = { url: "", token: "" };
  network!: Awaited<ReturnType<typeof proxy>>;
  me = "";
  #door = 0;
  #registry: string;
  #more: string[];
  /** `registry`: a pretend one. By default nothing listens there. `more`: for its command line. */
  constructor(name: string, registry = "http://127.0.0.1:1", more: string[] = []) {
    this.name = name;
    this.#registry = registry;
    this.#more = more;
  }
  /** `client`: it runs no agents, and only controls others. */
  async start(client = false): Promise<this> {
    const { ADE_TOKEN: _, ...env } = process.env;
    const args = ["--port", "0", "--data", join(folder, this.name), "--worktrees", join(folder, `${this.name}-copies`), "--market-test", this.#registry, ...(client ? ["--client"] : ["--agents", agentsFile(this.name, `Agent of ${this.name}`), "--machine-port", String(this.#door)]), ...this.#more];
    const child = spawn(built("ade-daemon"), args, { env, stdio: ["ignore", "pipe", "inherit"] });
    this.#child = child;
    const ready = await new Promise<{ port: number; token: string; machinePort: number }>((done, failed) => {
      createInterface({ input: child.stdout! }).once("line", (line) => done(JSON.parse(line)));
      child.once("exit", () => failed(new Error(`${this.name} stopped`)));
    });
    this.#own = { url: `http://127.0.0.1:${ready.port}`, token: ready.token };
    if (this.#door === 0) {
      this.#door = ready.machinePort;
      this.network = await proxy(ready.machinePort);
      this.me = (await this.ask<{ me: string }>("GET", "/shared")).me;
      await this.ask("POST", "/shared/items", { item: `machine/${this.me}`, content: { name: this.name, addresses: [this.network.url] } });
    }
    return this;
  }
  /** Like its own app. */
  async ask<T>(method: string, path: string, body?: object): Promise<T> {
    const { url, token } = this.#own;
    const response = await fetch(url + path, { method, headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" }, ...(body ? { body: JSON.stringify(body) } : {}) });
    if (!response.ok) throw new Error(`${this.name} ${path}: ${response.status} ${await response.text()}`);
    return await response.json() as T;
  }
  async sessions(): Promise<{ id: string; title: string; status: string; lastSeq: number }[]> {
    return (await this.ask<{ sessions: any[] }>("GET", "/sessions")).sessions;
  }
  async stop(): Promise<void> {
    const child = this.#child;
    if (!child || child.exitCode !== null) return;
    const gone = new Promise((done) => child.once("exit", done));
    child.kill("SIGTERM");
    await gone;
  }
}

/** Asks the server of the app, with the page's own right to do so. */
export const home = <T>(page: Page, method: string, path: string, body?: object) => page.evaluate(async ([method, path, body]) => {
  const { url, token } = await window.ade!.connection();
  const response = await fetch(url + path, { method, headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" }, ...(body ? { body: JSON.stringify(body) } : {}) });
  return (response.status === 204 ? undefined : await response.json()) as any;
}, [method, path, body] as const) as Promise<T>;
