import { spawn, type ChildProcess } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync } from "node:fs";
import { createInterface } from "node:readline";

export type Endpoint = { url: string; token: string };

const LOCAL = new Set(["127.0.0.1", "localhost"]);
const STOP_TIMEOUT = 2_000;

/** A server that someone else started. Only this machine is allowed. */
export function givenEndpoint(env: NodeJS.ProcessEnv): Endpoint | undefined {
  if (!env.ADE_URL || !env.ADE_TOKEN) return undefined;
  const url = new URL(env.ADE_URL);
  if (url.protocol !== "http:" || !LOCAL.has(url.hostname)) throw new Error("ADE_URL must be http://127.0.0.1 or http://localhost");
  return { url: url.origin, token: env.ADE_TOKEN };
}

/** Runs the server next to the app, and starts it again if it stops. */
export class Daemon {
  #program: string;
  #data: string;
  #bench: boolean;
  #token = process.env.ADE_TOKEN || randomBytes(32).toString("base64url");
  #child: ChildProcess | undefined;
  #endpoint: Promise<Endpoint>;
  #stopping = false;

  constructor(options: { program: string; data: string; bench: boolean }) {
    this.#program = options.program;
    this.#data = options.data;
    this.#bench = options.bench;
    this.#endpoint = this.#start();
  }

  endpoint(): Promise<Endpoint> {
    return this.#endpoint;
  }

  #start(): Promise<Endpoint> {
    const started = new Promise<Endpoint>((resolve, reject) => {
      if (!existsSync(this.#program)) throw new Error(`no server at ${this.#program}. Build it, or set ADE_DAEMON`);
      mkdirSync(this.#data, { recursive: true });
      const args = ["--port", "0", "--data", this.#data, ...(this.#bench ? ["--bench"] : [])];
      const child = spawn(this.#program, args, {
        // The token goes through the environment. Arguments are visible to every program.
        env: { ...process.env, ADE_TOKEN: this.#token },
        stdio: ["ignore", "pipe", "inherit"],
      });
      this.#child = child;
      createInterface({ input: child.stdout }).on("line", (line) => {
        try {
          const message = JSON.parse(line) as { ready?: boolean; port?: number };
          if (message.ready && message.port) resolve({ url: `http://127.0.0.1:${message.port}`, token: this.#token });
        } catch {
          // Not the ready line.
        }
      });
      child.once("error", reject);
      child.once("exit", (code, signal) => {
        this.#child = undefined;
        reject(new Error(`the server stopped (${signal ?? code})`));
        if (this.#stopping) return;
        console.error(`ade-daemon stopped (${signal ?? code}), starting it again`);
        // The page asks for the endpoint before each attempt, so it finds the new port.
        this.#endpoint = new Promise((go) => setTimeout(go, 1_000)).then(() => this.#start());
        this.#endpoint.catch(() => {});
      });
    });
    started.catch((error: unknown) => console.error(String(error)));
    return started;
  }

  async stop(): Promise<void> {
    this.#stopping = true;
    const child = this.#child;
    if (!child) return;
    const gone = new Promise((resolve) => child.once("exit", resolve));
    child.kill("SIGTERM");
    const force = setTimeout(() => child.kill("SIGKILL"), STOP_TIMEOUT);
    await gone;
    clearTimeout(force);
  }
}
