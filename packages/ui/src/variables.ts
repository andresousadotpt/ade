import type { CommandRow, Environment, Project, SecretRow, Variable } from "@ade/client";
import { duration } from "./folds.ts";
import { showHidden } from "./hidden-characters.ts";

// What the app knows about variables without drawing them. Nothing here keeps a value.

type Kind = Variable["kind"];

export const PROMISE = "ADE never sends a secret to an agent. Commands that you approve can use it, and code that they run could reveal it.";
/** The server takes this many at once. */
export const MOST = 200;
/** And keeps this many. */
export const MOST_SAVED = 1_000;
const LONGEST = { name: 100, value: 32 * 1_024 };
/** The server doesn't remove shorter values from the output, because that would damage normal text. */
const SHORT = 8;

/** The server refuses the same names, in `environment.rs`: they change how programs start, or where they connect. */
export const RESERVED = new Set([
  "PATH", "HOME", "SHELL", "USER", "LOGNAME", "TMPDIR", "IFS", "ENV", "BASH_ENV", "ZDOTDIR", "PROMPT_COMMAND", "NODE_OPTIONS", "NODE_PATH", "NODE_EXTRA_CA_CERTS",
  "JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS", "_JAVA_OPTIONS", "DOTNET_STARTUP_HOOKS", "RUBYOPT", "RUBYLIB", "PERL5OPT", "PERL5LIB", "PERL5DB", "LUA_INIT", "PHPRC",
  "PHP_INI_SCAN_DIR", "MAKEFLAGS", "GNUMAKEFLAGS", "MFLAGS", "RUSTC", "RUSTDOC", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "PSQLRC", "OPENSSL_CONF", "OPENSSL_MODULES",
  "OPENSSL_ENGINES", "SSH_AUTH_SOCK", "SSL_CERT_FILE", "SSL_CERT_DIR", "__CF_USER_TEXT_ENCODING", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY", "FTP_PROXY",
]);
export const RESERVED_STARTS = ["LD_", "DYLD_", "GIT_", "PYTHON", "NPM_CONFIG_", "ADE_", "XDG_"];

/** Why a name can't be used. */
export function nameProblem(name: string): string | undefined {
  if (name === "") return "Type a name";
  if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)) return "Use only letters without accents, digits and _, and no digit at the start";
  if (name.length > LONGEST.name) return `Use at most ${LONGEST.name} characters`;
  const capitals = name.toUpperCase();
  return RESERVED.has(capitals) || RESERVED_STARTS.some((start) => capitals.startsWith(start)) ? "This name changes how programs start or connect, so ADE doesn't take it" : undefined;
}

/** Why a value can't be saved. */
export function valueProblem(value: string): string | undefined {
  if (value === "") return "Type a value";
  if (value.includes("\0")) return "The value has a character that no variable can hold";
  return new TextEncoder().encode(value).length > LONGEST.value ? "The value is too long. 32 KB is the limit" : undefined;
}

export type Doubt = { id: "live" | "space" | "short" | "exists"; title: string; about: string; /** For a list. */ brief: string };

/** What looks wrong with a value, before it is saved. The user decides. None of this holds a part of the value. */
export function doubts(value: string, kind: Kind): Doubt[] {
  const found: Doubt[] = [];
  const live = ["sk_live_", "rk_live_"].find((start) => value.trimStart().startsWith(start));
  if (live) found.push({ id: "live", title: "This looks like a live key", about: `The value starts with ${live}. Agents could move real money with it.`, brief: "Looks like a live key" });
  if (value !== value.trim()) {
    found.push({ id: "space", title: "There is a space or a new line at the start or the end", about: "The value has a space or a new line at the start or the end. That often comes from copying, and programs take it as part of the value.", brief: "Space or new line at the start or the end" });
  }
  if (kind === "secret" && [...value].length < SHORT) {
    found.push({ id: "short", title: "This value is short", about: `ADE doesn't remove values under ${SHORT} characters from the output of commands, because that would damage normal text.`, brief: "Too short to be removed from output" });
  }
  return found;
}

/** "acme-api, development" or "all projects". Without an environment it is for both. */
export const placeWords = (project: string | null, environment: Environment | null): string =>
  [project === null ? "all projects" : showHidden(project).text, environment].filter(Boolean).join(", ");

export const ENVIRONMENTS: [Environment | null, string][] = [["development", "Development"], ["staging", "Staging"], [null, "Development and staging"]];

/** Names for the projects. Two folders can have the same name, and then the path tells them apart. */
export function projectNames(projects: Project[]): Map<string, string> {
  const count = new Map<string, number>();
  for (const { name } of projects) count.set(name, (count.get(name) ?? 0) + 1);
  return new Map(projects.map(({ key, name }) => [key, showHidden(count.get(name)! > 1 ? `${name} (${key.replace(/^\/(?:Users|home)\/[^/]+(?=\/|$)/, "~")})` : name).text]));
}

/** The projects of sessions and of variables, each one once. */
export function allProjects(projects: Project[], variables: Variable[]): Project[] {
  const all = new Map<string, Project>();
  for (const project of [...projects, ...variables.flatMap(({ project }) => (project ? [project] : []))]) if (!all.has(project.key)) all.set(project.key, project);
  return [...all.values()];
}

/** The variable that a new one with this name and place would replace. */
export const sameAs = (variables: Variable[], name: string, project: string | null, environment: Environment | null): Variable | undefined =>
  variables.find((v) => v.name === name && (v.project?.key ?? null) === project && v.environment === environment);

/** What a project can use: its own variables, and those for all. */
export const usableBy = (variables: Variable[], project: string | undefined): Variable[] => (project === undefined ? variables : variables.filter((v) => v.project === null || v.project.key === project));

const MINUTE = 60_000;
/** "4 min ago", "today at 14:02" or "3 Jan at 14:02". */
export function whenWords(at: number, now: number): string {
  const minutes = Math.floor((now - at) / MINUTE);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const time = new Date(at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  const day = new Date(at).toDateString() === new Date(now).toDateString() ? "today" : new Date(at).toLocaleDateString("en-GB", { day: "numeric", month: "short" });
  return `${day} at ${time}`;
}

/** "A, B and C" */
export const list = (names: string[]): string => (names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`);

const seconds = (ms: number) => (ms < 9_950 ? `${(ms / 1_000).toFixed(1)} s` : duration(ms));

/** What the chat says about a request for a value. */
export function secretWords({ state, name, project, savedFor }: SecretRow): string {
  const shown = showHidden(name).text;
  switch (state) {
    case "waiting": return "Waiting for a value";
    case "saved": return savedFor ? `You added ${shown} for ${placeWords(savedFor.allProjects ? null : project, savedFor.environment)}` : `You added ${shown}`;
    case "session": return `You gave ${shown} only for this session`;
    case "declined": return `You declined ${shown}`;
    default: return `The request for ${shown} was cancelled`;
  }
}

/** What the chat says about a command, around the command itself, and how it ended. */
export function commandWords({ state, names, exitCode, ms, hidden, write, problem, helper }: CommandRow): { before: string; after: string; end: string; failed: boolean } {
  const after = names.length === 0 ? "" : `with ${showHidden(list(names)).text}`;
  // A task that came from another server, and what the user said.
  if (helper && state === "done") return { before: "You allowed", after: "", end: "", failed: false };
  if (problem !== undefined) return { before: write === undefined ? "Could not run" : "Could not write", after, end: "", failed: true };
  if (write !== undefined && state !== "waiting" && state !== "cancelled") return { before: { running: "Writing", refused: "You didn't allow writing", done: "Wrote" }[state], after, end: "", failed: false };
  switch (state) {
    case "waiting": return { before: "Waiting for your approval", after: "", end: "", failed: false };
    case "running": return { before: "Running", after, end: "Running", failed: false };
    case "refused": return { before: "You didn't allow", after, end: "", failed: false };
    case "cancelled": return { before: ms === null ? "Cancelled" : "Stopped", after, end: "", failed: false };
    default: {
      const out = hidden === 0 ? "" : hidden === 1 ? "1 value hidden" : `values hidden ${hidden} times`;
      return { before: "Ran", after, end: [exitCode === null ? "ended early" : `exit ${exitCode}`, ms !== null && seconds(ms), out].filter(Boolean).join(", "), failed: exitCode !== 0 };
    }
  }
}
