import { spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { createInterface } from "node:readline";

export type Endpoint = { url: string; token: string };

const LOCAL = new Set(["127.0.0.1", "localhost"]);
const STOP_TIMEOUT = 2_000;
/** A server that hangs must not keep the app open. */
const WORKING_TIMEOUT = 1_000;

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
  /** This computer only controls others. Most of the rest is then left out. */
  client: boolean;
  program: string;
  /** The same program, which stays when its file is replaced. */
  kept?: string | undefined;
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
  /** A pretend GitHub on this computer, for the tests. */
  codeTest?: string | undefined;
  /** The address of pretend registries, for tests. */
  marketTest?: string | undefined;
  /** A file with pretend sizes of the disks, for tests. */
  diskTest?: string | undefined;
  bench: boolean;
};

/** The server refuses --agents together with --bench, so real agents win. */
export function daemonArgs({ client, data, agents, worktrees, phones, servers, machinePort, codeTest, marketTest, diskTest, bench }: DaemonOptions): string[] {
  const always = ["--port", "0", "--data", data, "--worktrees", worktrees, ...(servers ? ["--servers", servers] : []), ...(codeTest ? ["--code-test", codeTest, "--watch-ms", "500"] : []), ...(marketTest ? ["--market-test", marketTest] : []), ...(diskTest ? ["--disk-test", diskTest] : [])];
  if (client) return [...always, "--client"];
  return [
    ...always, "--machine-port", machinePort,
    ...(agents ? ["--agents", agents] : bench ? ["--bench"] : []),
    ...(phones ? ["--phone-port", phones.port, "--phone-origin", phones.origin, "--phone-files", phones.files] : []),
  ];
}

/** Runs the server next to the app, and starts it again if it stops. */
export class Daemon {
  #options: DaemonOptions;
  #child: ChildProcess | undefined;
  #endpoint: Promise<Endpoint>;
  #stopping = false;
  #ending: Promise<void> = Promise.resolve();
  /** One change of the role after the other. */
  #changing: Promise<unknown> = Promise.resolve();
  /** Goes up with each of them, so that a restart from before starts nothing beside it. */
  #turn = 0;

  constructor(options: DaemonOptions) {
    this.#options = options;
    this.#endpoint = this.#start();
  }

  endpoint(): Promise<Endpoint> {
    return this.#endpoint;
  }

  #start(): Promise<Endpoint> {
    const started = new Promise<Endpoint>((resolve, reject) => {
      const { program, kept, data } = this.#options;
      if (!existsSync(program)) throw new Error(`no server at ${program}. Build it, or set ADE_DAEMON`);
      mkdirSync(data, { recursive: true });
      // The server makes its own token and gives it to us in its first line, through a pipe that only we read.
      // An agent runs as the same user, so it might read a token from the server's environment or arguments.
      const { ADE_TOKEN: _, ...env } = process.env;
      const child = spawn(kept ?? program, daemonArgs(this.#options), {
        argv0: program,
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
        reject(new Error(`the server stopped (${signal ?? code})`));
        // Another one is in its place already, or nobody wants one any more.
        if (this.#child !== child) return;
        this.#child = undefined;
        if (this.#stopping) return;
        console.error(`ade-daemon stopped (${signal ?? code}), starting it again`);
        // The page asks for the endpoint before each attempt, so it finds the new port and token.
        const turn = this.#turn;
        this.#endpoint = new Promise((go) => setTimeout(go, 1_000)).then(() => (turn === this.#turn ? this.#start() : this.#endpoint));
        this.#endpoint.catch(() => {});
      });
    });
    started.catch((error: unknown) => console.error(String(error)));
    return started;
  }

  /** Ends the server and starts it in the other role. Answers when it runs. */
  setClient(client: boolean): Promise<void> {
    const change = this.#changing.then(async () => {
      if (this.#stopping) throw new Error("ADE is closing");
      // It may not run, although it was asked to.
      if (this.#options.client === client) return void (await this.#endpoint);
      this.#options = { ...this.#options, client };
      this.#turn++;
      // Whoever asks from now on waits for the new one.
      this.#endpoint = this.#end().then(() => {
        if (this.#stopping) throw new Error("ADE is closing");
        return this.#start();
      });
      this.#endpoint.catch(() => {});
      await this.#endpoint;
    });
    this.#changing = change.catch(() => {});
    return change;
  }

  /** How many agents end with this server, and how many of them go on the next time. Nothing when it doesn't say. */
  async working(): Promise<{ working: number; goOn: number } | undefined> {
    if (!this.#child) return undefined;
    try {
      const signal = AbortSignal.timeout(WORKING_TIMEOUT);
      const gone = new Promise<never>((_, no) => signal.addEventListener("abort", () => no(new Error("no answer"))));
      const { url, token } = await Promise.race([this.#endpoint, gone]);
      const answer = await fetch(`${url}/working`, { headers: { authorization: `Bearer ${token}` }, signal });
      const { working, goOn } = await answer.json() as { working: unknown; goOn: unknown };
      return Number.isInteger(working) && Number.isInteger(goOn) ? { working: working as number, goOn: goOn as number } : undefined;
    } catch {
      return undefined;
    }
  }

  async stop(): Promise<void> {
    this.#stopping = true;
    await this.#end();
  }

  /** Ends when none runs any more, also when another call ends it. */
  #end(): Promise<void> {
    const child = this.#child;
    this.#child = undefined;
    if (child) this.#ending = this.#kill(child);
    return this.#ending;
  }

  async #kill(child: ChildProcess): Promise<void> {
    const gone = new Promise((resolve) => child.once("exit", resolve));
    child.kill("SIGTERM");
    const force = setTimeout(() => child.kill("SIGKILL"), STOP_TIMEOUT);
    await gone;
    clearTimeout(force);
  }
}
