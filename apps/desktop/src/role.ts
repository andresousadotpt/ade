import { chmodSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

// What this computer does, and how far the first run is. docs/first-run.md is the contract.

/** `server`: agents run here. `client`: it only controls other computers. */
export type Role = "server" | "client";
export type Step = "role" | "start" | "done";
/** Null while the user has not chosen. */
export type Setup = { role: Role | null; step: Step };

const ROLES: readonly unknown[] = ["server", "client"] satisfies Role[];
const STEPS: readonly unknown[] = ["role", "start", "done"] satisfies Step[];
export const isRole = (value: unknown): value is Role => ROLES.includes(value);
export const isStep = (value: unknown): value is Step => STEPS.includes(value);

/** The database of a server, which the helper of a client has, too. */
const DATABASE = "ade.sqlite3";

/** Lies next to that database while this computer is no server, so that a lost choice doesn't make it one. */
const MARK = "no-server";

/** Undefined when it is no such file. Without a role, only the first step makes sense. */
export function readSetup(text: string): Setup | undefined {
  try {
    const { role, step } = JSON.parse(text) as Record<string, unknown>;
    if (role === null && step === "role") return { role, step };
    return isRole(role) && isStep(step) ? { role, step } : undefined;
  } catch {
    return undefined;
  }
}

function read(file: string): Setup | undefined {
  try {
    return readSetup(readFileSync(file, "utf8"));
  } catch (error) {
    console.error("computer.json", error);
    return undefined;
  }
}

/** Keeps the choice on the disk. Each change is there before anything acts on it. */
export class SetupFile {
  #file: string;
  #mark: string;
  #now: Setup;

  /** `data`: the folder of the server. One that was used before comes from an ADE without a first run. */
  constructor(file: string, data: string) {
    this.#file = file;
    this.#mark = join(data, MARK);
    const there = existsSync(file);
    const saved = there ? read(file) : undefined;
    // A file that can't be read is no reason to start a server on a computer that had none, so ADE asks again.
    const used = !there && !existsSync(this.#mark) && existsSync(join(data, DATABASE));
    this.#now = saved ?? (used ? { role: "server", step: "done" } : { role: null, step: "role" });
    try {
      // The helper makes a database, too, so this must be there before it starts.
      if (saved) this.#setMark(saved.role);
      else this.#save(this.#now);
    } catch (error) {
      // The app can still open. Saving a choice says what is wrong.
      console.error("computer.json", error);
    }
  }

  now(): Setup {
    return this.#now;
  }

  setRole(role: Role): void {
    if (this.#now.role !== role) this.#save({ ...this.#now, role });
  }

  setStep(step: Step): void {
    if (this.#now.role === null) throw new Error("choose what this computer does first");
    if (this.#now.step !== step) this.#save({ ...this.#now, step });
  }

  #setMark(role: Role | null): void {
    if (role === "server") return rmSync(this.#mark, { force: true });
    if (existsSync(this.#mark)) return;
    mkdirSync(dirname(this.#mark), { recursive: true });
    writeFileSync(this.#mark, "", { mode: 0o600 });
  }

  #save(next: Setup): void {
    // The app can end in between. So the mark is there before the file says "client", and goes after it says "server".
    if (next.role !== "server") this.#setMark(next.role);
    mkdirSync(dirname(this.#file), { recursive: true });
    // Never half a file, also when the computer goes off.
    const draft = `${this.#file}.new`;
    writeFileSync(draft, `${JSON.stringify(next)}\n`, { mode: 0o600 });
    chmodSync(draft, 0o600);
    renameSync(draft, this.#file);
    this.#now = next;
    if (next.role === "server") this.#setMark(next.role);
  }
}
