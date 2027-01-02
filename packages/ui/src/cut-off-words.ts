import type { Agent, BackupState, Schedule, Scheduled, Server, Session, Shared, ToolApp, Variable } from "@ade/client";
import { many } from "./schedule-words.ts";

// What is left to do when a computer is lost, and how a schedule goes to another one. docs/removing.md is the contract.
// All of it comes from a server that can be hacked, so nothing here trusts what it said.

/**
 * What another server said the last time. No values and no tokens. `leftOut`: how many more schedules it has, that are
 * too long to keep. `more`: how many more apps.
 */
export type LastKnown = { schedules: Scheduled[]; leftOut: number; apps: KnownApp[]; more: number; secrets: KnownSecret[] };
export type KnownSecret = { id: string; name: string };
/** `url`: where it is. Only its server, when the Marketplace doesn't have the whole address, because the rest can be a key. Null for a program. */
export type KnownApp = { id: string; name: string; url: string | null; accounts: string[] };
export const NOTHING_KNOWN: LastKnown = { schedules: [], leftOut: 0, apps: [], more: 0, secrets: [] };

/** One list. It stays until the user is done with it. */
export type CutOff = {
  /** The public key of the computer. */
  id: string;
  /** The key of this computer then. With another one, it is not in that group any more. */
  me: string;
  name: string;
  at: number;
  tailscale: boolean;
  links: number;
  agents: Pick<Agent, "id" | "name" | "icon">[];
  apps: KnownApp[];
  /** Agents and apps that don't fit in the list. */
  more: number;
  /** Names of secrets that it knew. More have no name here. */
  secrets: string[];
  unnamed: number;
  /** Those that ran there, until the user moves them or leaves them. */
  schedules: Scheduled[];
  /** More of these, that are too long to keep. */
  leftOut: number;
  lost: { sessions: number; files: number };
  /** The steps that the user has done. */
  done: string[];
};

/** Nobody can read more of it in a list, and a hacked server must not fill the room of this app. */
const MOST = 30;
const MOST_ACCOUNTS = 10;
const MOST_SECRETS = 300;
const MOST_TEXT = 120;
const MOST_ICON = 20_000;
/** Of all schedules of one server, in characters. */
const MOST_SCHEDULES = 150_000;
const cut = (text: string) => (text.length > MOST_TEXT ? `${text.slice(0, MOST_TEXT - 1)}…` : text);

/** The names of the accounts, as somebody has to look for them there. */
const withAccounts = (apps: readonly ToolApp[]) => apps.map((app) => ({ ...app, accounts: app.accounts.filter(({ how }) => how !== "none") })).filter(({ accounts }) => accounts.length > 0);
export const appsOf = (apps: readonly ToolApp[], isPublic: (url: string) => boolean = () => false): KnownApp[] =>
  withAccounts(apps).slice(0, MOST).map(({ id, name, place, accounts }) => ({
    id: cut(id), name: cut(name), url: "url" in place ? (isPublic(place.url) ? place.url : (URL.parse(place.url)?.origin ?? null)) : null,
    accounts: accounts.slice(0, MOST_ACCOUNTS).map((account) => cut(account.name ?? "")),
  }));
export const moreApps = (apps: readonly ToolApp[]): number => Math.max(0, withAccounts(apps).length - MOST);

export const secretsOf = (variables: readonly Variable[]): KnownSecret[] => variables.filter(({ kind }) => kind === "secret").slice(0, MOST_SECRETS).map(({ id, name }) => ({ id: cut(id), name: cut(name) }));
/** What the list names, and how many more there are. */
export const namedSecrets = ({ names, unnamed }: { names: string[]; unnamed: number }): Pick<CutOff, "secrets" | "unnamed"> => ({ secrets: names.slice(0, MOST_SECRETS).map(cut), unnamed: unnamed + Math.max(0, names.length - MOST_SECRETS) });

/**
 * As it is kept. A moved one brings neither commands nor apps from a lost server, so they are not kept. How its last run
 * went, nobody needs to know here, and it changes again and again.
 */
const still = (one: Scheduled): Scheduled => ({ ...one, setup: { ...one.setup, apps: [] }, commands: [], last: null, working: false, next: null, week: { runs: 0, quiet: 0, ms: 0 } });
/** Those that fit. A very long one doesn't push out the others. */
export function keptSchedules(all: readonly Scheduled[]): Pick<LastKnown, "schedules" | "leftOut"> {
  let room = MOST_SCHEDULES;
  const schedules = all.map(still).filter((one) => {
    const size = JSON.stringify(one).length;
    if (size > room) return false;
    room -= size;
    return true;
  });
  return { schedules, leftOut: all.length - schedules.length };
}

/** Only those with times to come. One that is paused stays where it is. */
export const activeOf = (schedules: readonly Scheduled[] | undefined): Scheduled[] => (schedules ?? []).filter(({ paused }) => paused === null);

/** Sessions with files that changed, when the app last heard of them. Nobody knows here what was pushed. */
export function changedIn(sessions: readonly Session[]): CutOff["lost"] {
  const changed = sessions.filter(({ changes }) => changes !== null && changes.files > 0);
  return { sessions: changed.length, files: changed.reduce((sum, { changes }) => sum + changes!.files, 0) };
}

/** An agent that was never used there has no sign-in. An older server doesn't say it. */
const signedIn = (agents: readonly Agent[] | undefined) => (agents ?? []).filter(({ last }) => last !== null && last?.how !== "signed_out" && last?.how !== "failed");
export const usedAgents = (agents: readonly Agent[] | undefined): CutOff["agents"] => signedIn(agents).slice(0, MOST).map(({ id, name, icon }) => ({ id: cut(id), name: cut(name), icon: icon && icon.length <= MOST_ICON ? icon : null }));
export const moreAgents = (agents: readonly Agent[] | undefined): number => Math.max(0, signedIn(agents).length - MOST);

/**
 * The list again, for a computer that is still trusted: it can have got more since then. What only the old one has stays,
 * because what a server says now can leave something out.
 */
export function mergedCutOff(before: CutOff, now: CutOff): CutOff {
  const both = <T extends { id: string }>(old: T[], next: T[]) => [...next, ...old.filter(({ id }) => !next.some((one) => one.id === id))].slice(0, MOST);
  return {
    ...now, tailscale: now.tailscale || before.tailscale, links: Math.max(now.links, before.links), agents: both(before.agents, now.agents), apps: both(before.apps, now.apps), more: Math.max(now.more, before.more),
    secrets: [...new Set([...now.secrets, ...before.secrets])].slice(0, MOST_SECRETS), unnamed: Math.max(now.unnamed, before.unnamed), done: before.done,
  };
}

export type Step = { id: string; kind: "tailscale" | "trust" | "agent" | "app" | "more" | "variables"; name: string; about: string; icon?: string | null; url?: string | null };
/** The rows, in the order of the mockup. */
export function stepsOf({ name: _, tailscale, links, agents, apps, more: others, secrets, unnamed }: CutOff, namesOf: (names: string[]) => string): Step[] {
  const steps: Step[] = [];
  if (tailscale) steps.push({ id: "tailscale", kind: "tailscale", name: "Remove it from Tailscale", about: "Ends its connections" });
  steps.push({ id: "trust", kind: "trust", name: "Stop trusting it", about: `Removes its key${links === 0 ? "" : links === 1 ? " and 1 link" : ` and ${links} links`}` });
  for (const agent of agents) steps.push({ id: `agent ${agent.id}`, kind: "agent", name: `${agent.name} sign-in`, about: "Was used there. End it in your account", icon: agent.icon ?? null });
  for (const app of apps) {
    const named = app.accounts.filter((account) => account !== "");
    steps.push({ id: `app ${app.id}`, kind: "app", name: `${app.name} access`, about: `${named.length === 0 ? "Was connected there" : `Was connected there as ${namesOf(named)}`}. End it in your account`, url: app.url });
  }
  if (others > 0) steps.push({ id: "more", kind: "more", name: `${others} more agents and apps`, about: "There are too many for this list. Look for them in your accounts" });
  const more = unnamed === 0 ? "" : `${unnamed} ${secrets.length > 0 ? "more " : ""}without a name here`;
  const known = [secrets.length > 0 && namesOf(secrets), more].filter(Boolean).join(", and ");
  if (known) steps.push({ id: "variables", kind: "variables", name: "Replace its secrets", about: `It still knows ${known}` });
  return steps;
}
/** Whether it is still in the group. Undefined: this computer isn't in that group any more, so it can't know it. */
export type Trusted = boolean | undefined;
export const isTrusted = ({ id, me }: Pick<CutOff, "id" | "me">, shared: Pick<Shared, "me" | "machines"> | undefined): Trusted => {
  // Nobody has said it yet. Then it is not done.
  if (!shared) return true;
  return shared.me === me ? shared.machines.some((one) => one.id === id) : undefined;
};
export const isDone = ({ id }: Step, { done }: CutOff, trusted: Trusted): boolean => (id === "trust" && trusted !== undefined ? !trusted : done.includes(id));
export const stepsLeft = (steps: readonly Step[], list: CutOff, trusted: Trusted): number => steps.filter((step) => !isDone(step, list, trusted)).length;

/**
 * The schedule for another server. `lost`: somebody else can have changed it there, so it brings no rights: no commands
 * without asking, no edits without asking, and no apps, because some of their tools can run without asking.
 */
export function movedSchedule({ name, setup, when, zone, missed, commands, minutes, dayRuns, dayMinutes, ends }: Schedule, lost: boolean): Schedule {
  const { text, permission, apps, ...rest } = setup;
  return { name, setup: { ...rest, text, server: null, apps: lost ? [] : apps, permission: lost ? "ask" : permission }, when, zone, missed, commands: lost ? [] : commands, minutes, dayRuns, dayMinutes, ends };
}

/** Why no other server can have it, whatever is there. */
export const staysWords = ({ when }: Pick<Schedule, "when">): string | undefined =>
  when.kind === "news" ? "It looks at GitHub or GitLab with an account of its own computer. Make a new one where your accounts are" : undefined;

/** What is missing for one schedule on each server. Undefined: not asked yet. */
export type Fits = ReadonlyMap<string, Fit | undefined>;
/** `folder` and `agent`: what that server takes for it. Null: it has none. */
export type Fit = { missing: string[]; folder: string | null; agent: string | null };
/** A server that is always on is better than the computer that someone closes. */
export function firstFit(servers: readonly Pick<Server, "key">[], fits: Fits): string | null {
  const good = servers.filter(({ key }) => fits.get(key)?.missing.length === 0);
  return (good.find(({ key }) => key !== "") ?? good[0])?.key ?? null;
}

/** The task without its empty lines: the first line, and how many more there are. */
export function taskWords(text: string): { first: string; more: string } {
  const lines = text.split("\n").filter((line) => line.trim() !== "");
  return { first: lines[0]?.trim() ?? "It has no task", more: lines.length > 1 ? `and ${many(lines.length - 1, "more line")}` : "" };
}

/** Whether losing this computer would lose settings. Undefined: nobody knows it yet. */
export function onlyHere(shared: Pick<Shared, "machines" | "items"> | undefined, backup: Pick<BackupState, "has" | "fileAt" | "repository"> | undefined): boolean {
  if (shared?.machines.length !== 1 || !backup || backup.fileAt !== null || backup.repository) return false;
  return backup.has.variables > 0 || (shared.items ?? []).some(({ item, content }) => /^(?:setting|setup)\/./.test(item) && content !== null);
}

const isText = (value: unknown): value is string => typeof value === "string";
const isObject = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null && !Array.isArray(value);
const isCount = (value: unknown): value is number => Number.isInteger(value) && (value as number) >= 0;
const texts = (value: unknown): value is string[] => Array.isArray(value) && value.every(isText);
const isApp = (value: unknown): value is KnownApp => isObject(value) && isText(value.id) && isText(value.name) && (value.url === null || isText(value.url)) && texts(value.accounts);
const isAgent = (value: unknown): value is CutOff["agents"][number] => isObject(value) && isText(value.id) && isText(value.name) && (value.icon === null || value.icon === undefined || isText(value.icon));
const isSecret = (value: unknown): value is KnownSecret => isObject(value) && isText(value.id) && isText(value.name);
const readAll = <T,>(value: unknown, is: (one: unknown) => one is T): T[] => (Array.isArray(value) ? value.filter(is) : []);
const readApps = (value: unknown): KnownApp[] => readAll(value, isApp);

/** What was saved. `schedules`: the same check as for an answer of a server, and it throws when one makes no sense. */
type Schedules = (value: unknown) => Scheduled[];
function readSaved(value: unknown, schedules: Schedules): Scheduled[] {
  try {
    return schedules(value);
  } catch {
    return [];
  }
}
function parsed(saved: string | null): unknown {
  try {
    return JSON.parse(saved ?? "null");
  } catch {
    return null;
  }
}
/** One without sense in it is nothing known. */
export function readKnown(saved: string | null, schedules: Schedules): LastKnown | undefined {
  const one = parsed(saved);
  if (!isObject(one)) return undefined;
  return { schedules: readSaved(one.schedules, schedules), leftOut: isCount(one.leftOut) ? one.leftOut : 0, apps: readApps(one.apps), more: isCount(one.more) ? one.more : 0, secrets: readAll(one.secrets, isSecret) };
}
/** One without a key is no list. Of everything else, what makes no sense is left out. */
export function readCutOff(saved: string | null, schedules: Schedules): CutOff | undefined {
  const one = parsed(saved);
  if (!isObject(one) || !isText(one.id) || one.id === "") return undefined;
  const lost = isObject(one.lost) ? one.lost : {};
  return {
    id: one.id, me: isText(one.me) ? one.me : "", name: isText(one.name) ? one.name : "A computer", at: isCount(one.at) ? one.at : 0, tailscale: one.tailscale === true, links: isCount(one.links) ? one.links : 0,
    agents: readAll(one.agents, isAgent), apps: readApps(one.apps), more: isCount(one.more) ? one.more : 0, secrets: texts(one.secrets) ? one.secrets : [], unnamed: isCount(one.unnamed) ? one.unnamed : 0,
    schedules: readSaved(one.schedules, schedules), leftOut: isCount(one.leftOut) ? one.leftOut : 0, lost: { sessions: isCount(lost.sessions) ? lost.sessions : 0, files: isCount(lost.files) ? lost.files : 0 }, done: texts(one.done) ? one.done : [],
  };
}
