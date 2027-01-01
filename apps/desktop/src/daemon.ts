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

/** Where phones connect: a port on this machine, the one address that they use, and the files of their app. */
export type PhoneDoor = { port: string; origin: string; files: string };

/** The server checks the same, but a server that refuses to start would also take the desktop app down. */
export function phoneDoor(env: NodeJS.ProcessEnv, files: string): PhoneDoor | undefined {
  const { ADE_PHONE_PORT: port, ADE_PHONE_ORIGIN: origin } = env;
  if (!port && !origin) return undefined;
  const url = URL.parse(origin ?? "");
  const local = url?.protocol === "http:" && url.hostname === "localhost";
  const problem = !/^\d{1,5}$/.test(port ?? "") || Number(port) > 65_535 ? "ADE_PHONE_PORT must be a port number"
    : !url || url.href !== `${url.origin}/` || !(url.protocol === "https:" || local) ? "ADE_PHONE_ORIGIN must be an address like https://computer.tailnet.ts.net, without anything after it"
    : !existsSync(files) ? "the phone app is not built"
    : undefined;
  if (!problem) return { port: port!, origin: url!.origin, files };
  console.error(`Phones can't connect: ${problem}`);
  return undefined;
}

/** A port that is in use only means that other computers can't connect. */
export function machinePort({ ADE_MACHINE_PORT: port }: NodeJS.ProcessEnv): string {
  if (!port || (/^\d{1,5}$/.test(port) && Number(port) <= 65_535)) return port || "41830";
  console.error("ADE_MACHINE_PORT must be a port number");
  return "41830";
}

export type DaemonOptions = {
  program: string;
  data: string;
  /** The file that says how to start each agent. */
  agents: string | undefined;
  /** Where it makes separate copies of projects. */
  worktrees: string;
  phones: PhoneDoor | undefined;
  /** A folder with the programs for other systems, to install on other computers. */
  servers: string | undefined;
  /** The port for the user's other computers, on this machine only. */
  machinePort: string;
  bench: boolean;
};

/** The server refuses --agents together with --bench, so real agents win. */
export function daemonArgs({ data, agents, worktrees, phones, servers, machinePort, bench }: DaemonOptions): string[] {
  return [
    "--port", "0", "--data", data, "--worktrees", worktrees, "--machine-port", machinePort,
    ...(agents ? ["--agents", agents] : bench ? ["--bench"] : []),
    ...(servers ? ["--servers", servers] : []),
    ...(phones ? ["--phone-port", phones.port, "--phone-origin", phones.origin, "--phone-files", phones.files] : []),
  ];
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
