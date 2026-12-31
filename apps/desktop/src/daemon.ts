import { spawn, type ChildProcess } from "node:child_process";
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

export type DaemonOptions = {
  program: string;
  data: string;
  /** The file that says how to start each agent. */
  agents: string | undefined;
  bench: boolean;
};

/** The server refuses --agents together with --bench, so real agents win. */
export function daemonArgs({ data, agents, bench }: DaemonOptions): string[] {
  return ["--port", "0", "--data", data, ...(agents ? ["--agents", agents] : bench ? ["--bench"] : [])];
}

/** Runs the server next to the app, and starts it again if it stops. */
export class Daemon {
  #options: DaemonOptions;
  #child: ChildProcess | undefined;
  #endpoint: Promise<Endpoint>;
  #stopping = false;

  constructor(options: DaemonOptions) {
    this.#options = options;
    this.#endpoint = this.#start();
  }

  endpoint(): Promise<Endpoint> {
    return this.#endpoint;
  }

  #start(): Promise<Endpoint> {
    const started = new Promise<Endpoint>((resolve, reject) => {
      const { program, data } = this.#options;
      if (!existsSync(program)) throw new Error(`no server at ${program}. Build it, or set ADE_DAEMON`);
      mkdirSync(data, { recursive: true });
      // The server makes its own token and gives it to us in its first line, through a pipe that only we read.
      // An agent runs as the same user, so it might read a token from the server's environment or arguments.
      const { ADE_TOKEN: _, ...env } = process.env;
      const child = spawn(program, daemonArgs(this.#options), {
        env,
        stdio: ["ignore", "pipe", "inherit"],
      });
      this.#child = child;
      createInterface({ input: child.stdout }).on("line", (line) => {
        try {
          const message = JSON.parse(line) as { ready?: boolean; port?: number; token?: string };
          if (!message.ready || !message.port) return;
          if (message.token) resolve({ url: `http://127.0.0.1:${message.port}`, token: message.token });
          else reject(new Error("the server gave no token"));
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
        // The page asks for the endpoint before each attempt, so it finds the new port and token.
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
