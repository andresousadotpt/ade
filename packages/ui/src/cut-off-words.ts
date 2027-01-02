import type { Agent, BackupState, Schedule, Scheduled, Server, Session, Shared, ToolApp, Variable } from "@ade/client";

// What is left to do when a computer is lost, and how a schedule goes to another one. docs/removing.md is the contract.
// All of it comes from a server that can be hacked, so nothing here trusts what it said.

/** What another server said the last time. No values and no tokens. */
export type LastKnown = { schedules: Scheduled[]; apps: KnownApp[]; secrets: KnownSecret[] };
export type KnownSecret = { id: string; name: string };
/** `url`: where it is, without anything after a question mark, because that can be a key. Null for a program. */
export type KnownApp = { id: string; name: string; url: string | null; accounts: string[] };
export const NOTHING_KNOWN: LastKnown = { schedules: [], apps: [], secrets: [] };

/** One list. It stays until the user is done with it. */
export type CutOff = {
  /** The public key of the computer. */
  id: string;
  name: string;
  at: number;
  tailscale: boolean;
  links: number;
  agents: Pick<Agent, "id" | "name" | "icon">[];
  apps: KnownApp[];
  /** Names of secrets that it knew. More have no name here. */
  secrets: string[];
  unnamed: number;
  /** Those that ran there, until the user moves them or leaves them. */
  schedules: Scheduled[];
  lost: { sessions: number; files: number };
  /** The steps that the user has done. */
  done: string[];
};

/** Nobody can read more of it in a list. */
const MOST = 30;

/** The names of the accounts, as somebody has to look for them there. */
export const appsOf = (apps: readonly ToolApp[]): KnownApp[] => apps.slice(0, MOST).map(({ id, name, place, accounts }) => ({ id, name, url: "url" in place ? place.url.split(/[?#]/)[0]! : null, accounts: accounts.filter(({ how }) => how !== "none").map((account) => account.name ?? "") })).filter(({ accounts }) => accounts.length > 0);

export const secretsOf = (variables: readonly Variable[]): KnownSecret[] => variables.filter(({ kind }) => kind === "secret").map(({ id, name }) => ({ id, name }));

/** Only those with times to come. One that is paused stays where it is. */
export const activeOf = (schedules: readonly Scheduled[] | undefined): Scheduled[] => (schedules ?? []).filter(({ paused }) => paused === null);

/** Sessions with files that changed, when the app last heard of them. Nobody knows here what was pushed. */
export function changedIn(sessions: readonly Session[]): CutOff["lost"] {
  const changed = sessions.filter(({ changes }) => changes !== null && changes.files > 0);
  return { sessions: changed.length, files: changed.reduce((sum, { changes }) => sum + changes!.files, 0) };
}

/** An agent that was never used there has no sign-in. An older server doesn't say it. */
export const usedAgents = (agents: readonly Agent[] | undefined): CutOff["agents"] =>
  (agents ?? []).filter(({ last }) => last !== null && last?.how !== "signed_out" && last?.how !== "failed").slice(0, MOST).map(({ id, name, icon }) => ({ id, name, icon: icon ?? null }));

export type Step = { id: string; kind: "tailscale" | "trust" | "agent" | "app" | "variables"; name: string; about: string; icon?: string | null; url?: string | null };
/** The rows, in the order of the mockup. */
export function stepsOf({ name: _, tailscale, links, agents, apps, secrets, unnamed }: CutOff, namesOf: (names: string[]) => string): Step[] {
  const steps: Step[] = [];
  if (tailscale) steps.push({ id: "tailscale", kind: "tailscale", name: "Remove it from Tailscale", about: "Ends its connections" });
  steps.push({ id: "trust", kind: "trust", name: "Stop trusting it", about: `Removes its key${links === 0 ? "" : links === 1 ? " and 1 link" : ` and ${links} links`}` });
  for (const agent of agents) steps.push({ id: `agent ${agent.id}`, kind: "agent", name: `${agent.name} sign-in`, about: "Was used there. End it in your account", icon: agent.icon ?? null });
  for (const app of apps) {
    const named = app.accounts.filter((account) => account !== "");
    steps.push({ id: `app ${app.id}`, kind: "app", name: `${app.name} access`, about: `${named.length === 0 ? "Was connected there" : `Was connected there as ${namesOf(named)}`}. End it in your account`, url: app.url });
  }
  const more = unnamed === 0 ? "" : `${unnamed} ${secrets.length > 0 ? "more " : ""}without a name here`;
  const known = [secrets.length > 0 && namesOf(secrets), more].filter(Boolean).join(", and ");
  if (known) steps.push({ id: "variables", kind: "variables", name: "Replace its secrets", about: `It still knows ${known}` });
  return steps;
}
/** `trusted`: it is still in the group. */
export const isDone = ({ id }: Step, { done }: CutOff, trusted: boolean): boolean => (id === "trust" ? !trusted : done.includes(id));
export const stepsLeft = (steps: readonly Step[], list: CutOff, trusted: boolean): number => steps.filter((step) => !isDone(step, list, trusted)).length;

/**
 * The schedule for another server. `lost`: somebody else can have changed it there, so it brings no rights: no commands
 * without asking, and no edits without asking.
 */
export function movedSchedule({ name, setup, when, zone, missed, commands, minutes, dayRuns, dayMinutes, ends }: Schedule, lost: boolean): Schedule {
  const { text, permission, ...rest } = setup;
  return { name, setup: { ...rest, text, server: null, permission: lost ? "ask" : permission }, when, zone, missed, commands: lost ? [] : commands, minutes, dayRuns, dayMinutes, ends };
}

/** What is missing for one schedule on each server. Undefined: not asked yet. */
export type Fits = ReadonlyMap<string, string[] | undefined>;
/** A server that is always on is better than the computer that someone closes. */
export function firstFit(servers: readonly Pick<Server, "key">[], fits: Fits): string | null {
  const good = servers.filter(({ key }) => fits.get(key)?.length === 0);
  return (good.find(({ key }) => key !== "") ?? good[0])?.key ?? null;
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
export function readKnown(saved: string | null, schedules: Schedules): Map<string, LastKnown> {
  const all = parsed(saved);
  return new Map(isObject(all) ? Object.entries(all).filter(([, one]) => isObject(one)).map(([key, one]) => [key, { schedules: readSaved((one as Record<string, unknown>).schedules, schedules), apps: readApps((one as Record<string, unknown>).apps), secrets: readAll((one as Record<string, unknown>).secrets, isSecret) }]) : []);
}
/** One without a key is no list. Of everything else, what makes no sense is left out. */
export function readCutOffs(saved: string | null, schedules: Schedules): CutOff[] {
  const all = parsed(saved);
  if (!Array.isArray(all)) return [];
  return all.filter((one): one is Record<string, unknown> => isObject(one) && isText(one.id) && one.id !== "").map((one) => {
    const lost = isObject(one.lost) ? one.lost : {};
    return {
      id: one.id as string, name: isText(one.name) ? one.name : "A computer", at: isCount(one.at) ? one.at : 0, tailscale: one.tailscale === true, links: isCount(one.links) ? one.links : 0,
      agents: readAll(one.agents, isAgent), apps: readApps(one.apps), secrets: texts(one.secrets) ? one.secrets : [], unnamed: isCount(one.unnamed) ? one.unnamed : 0,
      schedules: readSaved(one.schedules, schedules), lost: { sessions: isCount(lost.sessions) ? lost.sessions : 0, files: isCount(lost.files) ? lost.files : 0 }, done: texts(one.done) ? one.done : [],
    };
  });
}
