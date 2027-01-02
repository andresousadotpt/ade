import { chmodSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, isAbsolute, join } from "node:path";

// What only an installed ADE can do: start with the computer, and say that there is a newer one. docs/installed-app.md is the contract.

export type InstalledState = {
  /** Null where ADE can't do it. */
  autostart: boolean | null;
  /** If ADE looks for new versions. Null without a place to look. */
  looks: boolean | null;
  /** A version that can be had. */
  newer: string | null;
  /** A version that is installed, and not yet running. */
  waiting: string | null;
  lookedAt: number | null;
  /** The last try had no answer. */
  failed: boolean;
};

const DAY = 24 * 60 * 60 * 1_000;
const HOUR = 60 * 60 * 1_000;
/** The start of the app is not the moment for this. */
const FIRST_LOOK = 60_000;
const ANSWER_TIMEOUT = 15_000;
/** The answer has the notes of the version in it. */
const MAX_ANSWER = 1_000_000;

const VERSION = /^v?(0|[1-9]\d{0,5})\.(0|[1-9]\d{0,5})\.(0|[1-9]\d{0,5})$/;
const parts = (version: string): number[] | undefined => VERSION.exec(version)?.slice(1).map(Number);

/** False when one of them is no version. */
export function isNewer(version: string, than: string): boolean {
  const [a, b] = [parts(version), parts(than)];
  if (!a || !b) return false;
  const at = a.findIndex((part, index) => part !== b[index]);
  return at >= 0 && a[at]! > b[at]!;
}

/** The version in an answer of GitHub, and nothing else of it. Null when it names none that is meant for everybody. */
export function readRelease(text: string): string | null {
  try {
    const { tag_name: tag, draft, prerelease } = JSON.parse(text) as Record<string, unknown>;
    if (typeof tag !== "string" || draft === true || prerelease === true) return null;
    return parts(tag)?.join(".") ?? null;
  } catch {
    return null;
  }
}

/** "owner/name", or undefined. It becomes a part of an address. */
export const readPlace = (value: unknown): string | undefined =>
  typeof value === "string" && /^[A-Za-z0-9][A-Za-z0-9-]{0,38}\/(?!\.{1,2}$)[A-Za-z0-9._-]{1,100}$/.test(value) ? value : undefined;

/** One argument of `Exec`. The rules are in the Desktop Entry Specification, and both of its ways to escape apply here. */
function quoted(argument: string): string {
  if (/[\0-\x1f\x7f]/.test(argument)) throw new Error("the folder of ADE has a name that can't be written there");
  return `"${argument.replace(/["`$\\]/g, "\\$&")}"`.replaceAll("\\", "\\\\").replaceAll("%", "%%");
}
const command = (program: string) => `Exec=${quoted(program)} --background`;
/** The desktop passes over the file when this program is gone, such as after removing ADE. Here, only the signs of every value are escaped. */
const needs = (program: string) => `TryExec=${program.replaceAll("\\", "\\\\")}`;

export const autostartFile = (program: string): string =>
  ["[Desktop Entry]", "Type=Application", "Name=ADE", "Comment=Runs coding agents and schedules without a window", command(program), needs(program), "Icon=ade", "Terminal=false", "X-GNOME-Autostart-enabled=true", ""].join("\n");

/** If the computer starts this program with such a file. Other programs can turn it off in there. */
export function startsIt(file: string, program: string): boolean {
  const lines = file.split("\n").map((line) => line.trim());
  const at = lines.indexOf("[Desktop Entry]");
  if (at < 0) return false;
  const end = lines.findIndex((line, index) => index > at && line.startsWith("["));
  const values = new Map(lines.slice(at + 1, end < 0 ? undefined : end).filter((line) => !line.startsWith("#") && line.includes("=")).map((line) => {
    const [key = "", ...value] = line.split("=");
    return [key.trim(), value.join("=").trim()] as const;
  }));
  return `Exec=${values.get("Exec") ?? ""}` === command(program) && values.get("Hidden") !== "true" && values.get("X-GNOME-Autostart-enabled") !== "false";
}

function readText(file: string): string | undefined {
  try {
    return readFileSync(file, "utf8");
  } catch {
    return undefined;
  }
}
function readObject(file: string): Record<string, unknown> {
  try {
    const value: unknown = JSON.parse(readText(file) ?? "");
    return typeof value === "object" && value !== null ? value as Record<string, unknown> : {};
  } catch {
    return {};
  }
}
/** Never half a file. */
function write(file: string, text: string, mode: number): void {
  mkdirSync(dirname(file), { recursive: true });
  const draft = `${file}.new`;
  writeFileSync(draft, text, { mode });
  chmodSync(draft, mode);
  renameSync(draft, file);
}

export type InstalledOptions = {
  /** The version that runs. */
  version: string;
  /** The folder with package.json and build.json of the app. */
  app: string;
  /** The program that the computer starts, or nothing where ADE doesn't know how. */
  program: string | undefined;
  env: NodeJS.ProcessEnv;
  home: string;
  /** Where ADE keeps what the user chose here. */
  file: string;
  fetch: (address: string, options: RequestInit) => Promise<Response>;
  changed: (state: InstalledState) => void;
};

export class Installed {
  #options: InstalledOptions;
  #entry: string;
  #place: string | undefined;
  #test: string | undefined;
  #looks: boolean;
  #found: string | null = null;
  #lookedAt: number | null = null;
  #failed = false;
  #looking: Promise<void> | undefined;
  #told = "";

  constructor(options: InstalledOptions) {
    this.#options = options;
    const { env, home, app, file } = options;
    const config = env.XDG_CONFIG_HOME && isAbsolute(env.XDG_CONFIG_HOME) ? env.XDG_CONFIG_HOME : join(home, ".config");
    this.#entry = join(config, "autostart/ade.desktop");
    this.#place = readPlace(readObject(join(app, "build.json")).releases);
    // A pretend GitHub for the tests, on this computer only.
    this.#test = /^http:\/\/127\.0\.0\.1:\d{1,5}$/.test(env.ADE_RELEASES_TEST ?? "") ? env.ADE_RELEASES_TEST : undefined;
    const saved = readObject(file);
    this.#looks = saved.looks !== false;
    if (typeof saved.found === "string" && parts(saved.found)) this.#found = saved.found;
    if (typeof saved.lookedAt === "number" && Number.isFinite(saved.lookedAt)) this.#lookedAt = saved.lookedAt;
  }

  /** Begins to look by itself. */
  start(): void {
    setTimeout(() => this.#lookIfDue(), this.#test ? 0 : FIRST_LOOK).unref();
    setInterval(() => this.#lookIfDue(), HOUR).unref();
  }

  now(): InstalledState {
    const { version, app, program } = this.#options;
    const there = readObject(join(app, "package.json")).version;
    const waiting = typeof there === "string" && parts(there) && there !== version ? there : null;
    return {
      autostart: program === undefined ? null : this.startsWithComputer(),
      looks: this.#place === undefined ? null : this.#looks,
      newer: this.#looks && this.#place !== undefined && this.#found !== null && isNewer(this.#found, waiting ?? version) ? this.#found : null,
      waiting,
      lookedAt: this.#lookedAt,
      failed: this.#failed,
    };
  }

  startsWithComputer(): boolean {
    const { program } = this.#options;
    return program !== undefined && startsIt(readText(this.#entry) ?? "", program);
  }

  setAutostart(on: boolean): void {
    const { program } = this.#options;
    if (program === undefined) throw new Error("refused");
    if (on) write(this.#entry, autostartFile(program), 0o644);
    else rmSync(this.#entry, { force: true });
    this.tell();
  }

  setLooking(on: boolean): void {
    if (this.#place === undefined) throw new Error("refused");
    const before = this.#looks;
    this.#looks = on;
    if (!this.#save()) {
      this.#looks = before;
      throw new Error("the choice could not be saved");
    }
    this.tell();
  }

  /** Only if something changed. */
  tell(): void {
    const state = this.now();
    const text = JSON.stringify(state);
    if (text === this.#told) return;
    this.#told = text;
    this.#options.changed(state);
  }

  /** The page where a person gets the newest version. It comes from the build, and never from an answer. */
  page(): string | undefined {
    return this.#place && `https://github.com/${this.#place}/releases/latest`;
  }

  #lookIfDue(): void {
    this.tell();
    const since = Date.now() - (this.#lookedAt ?? 0);
    // A clock that was wrong must not stop this for years.
    if (this.#looks && this.#place !== undefined && (since >= DAY || since < 0)) void this.look();
  }

  /** One at a time. Never fails: `now` says how it went. */
  look(): Promise<void> {
    return this.#looking ??= this.#ask().finally(() => {
      this.#looking = undefined;
      this.tell();
    });
  }

  async #ask(): Promise<void> {
    if (this.#place === undefined) return;
    try {
      const answer = await this.#options.fetch(`${this.#test ?? "https://api.github.com"}/repos/${this.#place}/releases/latest`, {
        headers: { accept: "application/vnd.github+json", "user-agent": "ADE" }, credentials: "omit", cache: "no-store", signal: AbortSignal.timeout(ANSWER_TIMEOUT),
      });
      // Without a release, GitHub knows no newest one.
      if (!answer.ok && answer.status !== 404) throw new Error(`GitHub answered with ${answer.status}`);
      this.#found = answer.ok ? readRelease(await textOf(answer)) : null;
      this.#lookedAt = Date.now();
      this.#failed = false;
      this.#save();
    } catch (error) {
      console.error("no answer about new versions", error);
      this.#failed = true;
    }
  }

  #save(): boolean {
    try {
      write(this.#options.file, `${JSON.stringify({ looks: this.#looks, found: this.#found, lookedAt: this.#lookedAt })}\n`, 0o600);
      return true;
    } catch (error) {
      console.error("installed.json", error);
      return false;
    }
  }
}

/** The text of an answer, if it isn't too long. */
async function textOf(answer: Response): Promise<string> {
  const pieces: Uint8Array[] = [];
  let length = 0;
  for await (const piece of answer.body ?? []) {
    length += piece.length;
    if (length > MAX_ANSWER) throw new Error("the answer is too long");
    pieces.push(piece);
  }
  return Buffer.concat(pieces).toString("utf8");
}

/** Where the files of ADE are. An installed one has its program beside the app, and one from the source code in `target`. */
export function programOf(root: string, resources: string | undefined): string {
  if (resources !== undefined) return join(resources, "bin/ade-daemon");
  return ["release", "debug"].map((kind) => join(root, "target", kind, "ade-daemon")).find(existsSync) ?? join(root, "target/release/ade-daemon");
}
