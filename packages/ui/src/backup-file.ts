import type { Environment, NewVariable, Variable } from "@ade/client";
import { fromBase64, json, openFile, unseal, type Keys } from "./kit.ts";
import { keyWords } from "./server-words.ts";
import { MOST_SAVED, nameProblem, valueProblem } from "./variables.ts";

// What is in a backup, and what of it goes to this computer. docs/backup.md is the contract.

type Saved = { id: string; name: string; kind: Variable["kind"]; /** The folder on the computer that had it. */ project: string | null; environment: Environment | null; value: string };
/** `server` is the id of its server, and undefined for the computer that made the backup. */
export type Found = Saved & { server: string | undefined };
export type Backup = {
  /** The key and the name of the computer that made it, and when. Only the key is sure. */
  computer: string;
  name: string;
  at: number;
  /** The content is JSON, as text. Nothing here reads it, because one that is nested very deeply would stop all others. */
  settings: { item: string; content: string }[];
  servers: { id: string; name: string; addresses: string[] }[];
  variables: Found[];
  /** Variables that ADE can't read, or doesn't take. */
  unread: number;
};

const text = (value: unknown): value is string => typeof value === "string";
const list = (value: unknown, of: (one: any) => boolean): boolean => Array.isArray(value) && value.every((one) => typeof one === "object" && one !== null && of(one));
const isVariable = (one: any): one is Saved =>
  text(one?.id) && text(one.name) && nameProblem(one.name) === undefined && (one.kind === "plain" || one.kind === "secret") && (one.project === null || (text(one.project) && folderProblem(one.project) === undefined))
  && (one.environment === null || one.environment === "development" || one.environment === "staging") && text(one.value) && valueProblem(one.value) === undefined;

const found = ({ id, name, kind, project, environment, value }: Saved, server: string | undefined): Found => ({ id, name, kind, project, environment, value, server });

/** Throws an error whose message can be shown. */
export async function openBackup(keys: Keys, file: Uint8Array): Promise<Backup> {
  const body = (await openFile(keys, file)) as any;
  const isRight = text(body.computer) && text(body.name) && Number.isFinite(body.at) && list(body.settings, ({ item, content }) => text(item) && text(content)) && list(body.servers, ({ id, name, addresses }) => text(id) && text(name) && Array.isArray(addresses) && addresses.every(text))
    && Array.isArray(body.variables) && list(body.boxes, ({ server, sealed }) => text(server) && text(sealed));
  if (!isRight) throw new Error("There is something in this backup that ADE can't read");
  const boxes = await openBoxes(keys, body.boxes);
  const own = (body.variables as unknown[]).filter(isVariable).map((one): Found => found(one, undefined));
  return { computer: body.computer, name: body.name, at: body.at, settings: body.settings, servers: body.servers, variables: [...own, ...boxes.flatMap((one) => one ?? [])], unread: body.variables.length - own.length + boxes.filter((one) => !one).length };
}

/** So many at once. Each one needs some work. */
const AT_ONCE = 16;
async function openBoxes(keys: Keys, boxes: { server: string; sealed: string }[]): Promise<(Found | undefined)[]> {
  const opened: (Found | undefined)[] = [];
  for (let i = 0; i < boxes.length; i += AT_ONCE) opened.push(...(await Promise.all(boxes.slice(i, i + AT_ONCE).map((box) => openBox(keys, box)))));
  return opened;
}

/** Another server wrote it, so one that is wrong takes nothing else with it. */
async function openBox(keys: Keys, { server, sealed }: { server: string; sealed: string }): Promise<Found | undefined> {
  const opened = await bytesOf(sealed).then((bytes) => bytes && unseal(keys, bytes));
  const end = opened?.indexOf("\n") ?? -1;
  if (opened === undefined || end < 0) return undefined;
  const one: unknown = { ...json(opened.slice(0, end)), value: opened.slice(end + 1) };
  return isVariable(one) ? found(one, server) : undefined;
}
export async function bytesOf(base64: string): Promise<Uint8Array | undefined> {
  try {
    return fromBase64(base64);
  } catch {
    return undefined;
  }
}

export type Folder = { /** Where it was. */ path: string; /** Who had it there. */ servers: (string | undefined)[] };

/** The servers whose part goes to this computer, too. Somebody else can have got into one of them, so none of them does without the user. */
export type From = ReadonlySet<string>;
const isTaken = (server: string | undefined, from: From): boolean => server === undefined || from.has(server);

/** Every project in what is taken. */
export function foldersOf({ variables }: Backup, from: From = new Set()): Folder[] {
  const folders = new Map<string, Folder>();
  for (const { server, project } of variables) {
    if (project === null || !isTaken(server, from)) continue;
    const folder = folders.get(project) ?? { path: project, servers: [] };
    if (!folder.servers.includes(server)) folder.servers.push(server);
    folders.set(project, folder);
  }
  return [...folders.values()];
}

/** One of the values for a place, and who had it in which folder. */
export type Choice = { key: string; project: string | null; servers: string[]; /** Undefined for a secret. */ value: string | undefined };
/** Other servers have different values for it, and this computer had none. */
export type Clash = { place: string; name: string; project: string | null; environment: Environment | null; choices: Choice[]; /** The key of the one that the user took. */ picked: string | undefined };
export type Plan = { variables: NewVariable[]; clashes: Clash[]; /** Names whose first value on the computer that made the backup won over another one. */ beaten: string[] };

const isSecret = (same: Found[]): boolean => same.some(({ kind }) => kind === "secret");

/**
 * One variable for each place. The value of the computer that made the backup wins. Between different values of other
 * servers the user decides: `picks` has the key of a choice for each place. When one of them had it as a secret, it is one.
 */
export function planOf({ variables }: Backup, here: ReadonlyMap<string, string>, from: From = new Set(), picks: ReadonlyMap<string, string> = new Map()): Plan {
  const places = new Map<string, { project: string | null; all: Found[] }>();
  // A server can say the same thing several times, so only the place in the list tells two of them apart.
  const keys = new Map(variables.map((one, i) => [one, `${i}`]));
  for (const one of variables) {
    if (!isTaken(one.server, from)) continue;
    const project = one.project === null ? null : (here.get(one.project) ?? one.project);
    const place = JSON.stringify([one.name, project, one.environment]);
    const all = places.get(place) ?? { project, all: [] };
    all.all.push(one);
    places.set(place, all);
  }
  const plan: Plan = { variables: [], clashes: [], beaten: [] };
  for (const [place, { project, all }] of places) {
    const values = Map.groupBy(all, ({ value }) => value);
    let first = all.find(({ server }) => server === undefined);
    // Of this computer, only the same value can be a secret elsewhere. Between others, a hacked one could say a secret with a space at its end.
    const secret = isSecret(first ? values.get(first.value)! : all);
    if (first && values.size > 1) plan.beaten.push(first.name);
    if (!first && values.size > 1) {
      const picked = picks.get(place);
      first = all.find((one) => keys.get(one) === picked);
      const choices = [...values.values()].map((same): Choice => ({ key: keys.get(same[0]!)!, project: same[0]!.project, servers: [...new Set(same.map(({ server }) => server!))], value: secret ? undefined : same[0]!.value }));
      const { name, environment } = all[0]!;
      plan.clashes.push({ place, name, project, environment, choices, picked: choices.find((_, i) => [...values.values()][i]!.includes(first!))?.key });
    } else first ??= all[0]!;
    if (first) plan.variables.push({ name: first.name, kind: secret ? "secret" : "plain", value: first.value, project, environment: first.environment });
  }
  return plan;
}

/** In bytes. The server takes no longer one. */
const LONGEST_FOLDER = 4_096;
/** Why this can't be the folder of a project. */
export const folderProblem = (path: string): string | undefined => {
  if (!path.startsWith("/") || path.includes("\0")) return "A folder begins with /";
  return new TextEncoder().encode(path).length > LONGEST_FOLDER ? "The name of this folder is too long" : undefined;
};
/** Without the / at its end. */
export const cleanFolder = (path: string): string => path.trim().replace(/(?<=.)\/+$/, "");

/** How many variables each server had. */
export function countByServer({ variables }: Backup): Map<string | undefined, number> {
  const counts = new Map<string | undefined, number>();
  for (const { server } of variables) counts.set(server, (counts.get(server) ?? 0) + 1);
  return counts;
}
/** What each server is called. It chose that itself, so two equal ones get the start of their keys. */
export function namesOf({ name, servers }: Backup): (server: string | undefined) => string {
  const names = new Map(servers.map((one) => [one.id, one.name]));
  const isSame = (one: string) => [name, ...names.values()].filter((other) => other === one).length > 1;
  return (server) => {
    if (server === undefined) return name;
    const known = names.get(server);
    return known === undefined || isSame(known) ? `${known ?? "A server"} (${keyWords(server)})` : known;
  };
}
export const tooMany = ({ variables }: Plan): string | undefined => (variables.length > MOST_SAVED ? `This backup has ${variables.length} variables, and this computer has room for ${MOST_SAVED}` : undefined);
