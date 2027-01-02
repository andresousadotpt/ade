import { readSchedules, type Scheduled } from "@ade/client";
import { useSyncExternalStore } from "react";
import { client } from "./core.ts";
import { appsOf, keptSchedules, moreApps, NOTHING_KNOWN, readCutOff, readKnown, secretsOf, type CutOff, type LastKnown } from "./cut-off-words.ts";
import { publicAddresses } from "./tool-logo.tsx";

// Keeps what each other server said last, because nobody can ask one that is lost, and the lists of what to cut off.
// docs/removing.md is the contract.

/** Each server and each list has a place of its own, so what one of them says can't stop the others from being saved. */
const KNOWN = "ade:last-known/";
const LIST = "ade:cut-off/";
const schedulesIn = (value: unknown): Scheduled[] => readSchedules({ checkedAt: null, now: 0, schedules: value }).schedules;

/** For all servers together. Somebody can make up as many as they like. */
const MOST_KNOWN = 1_500_000;

/** Without room, the app knows it until it closes. */
function keep(key: string, text: string): boolean {
  try {
    if (localStorage.getItem(key) !== text) localStorage.setItem(key, text);
    return true;
  } catch (error) {
    console.warn(key, error);
    return false;
  }
}
function saved<T>(begins: string, read: (text: string | null) => T | undefined): Map<string, T> {
  const all = new Map<string, T>();
  const keys = Array.from({ length: localStorage.length }, (_, i) => localStorage.key(i)).filter((key) => key?.startsWith(begins)) as string[];
  for (const key of keys) {
    const one = read(localStorage.getItem(key));
    if (one) all.set(key.slice(begins.length), one);
    else localStorage.removeItem(key);
  }
  return all;
}

// What each server said

const known = saved(KNOWN, (text) => readKnown(text, schedulesIn));
/** Undefined: it never said anything to this app. */
export const knownOf = (key: string): LastKnown | undefined => known.get(key);
export const lastKnown = (key: string): LastKnown => knownOf(key) ?? NOTHING_KNOWN;
/** The smallest first. One that says a lot, or a hundred that somebody made up, then leave no room only for themselves. */
function saveKnown(): void {
  const all = [...known].map(([key, one]) => ({ key, text: JSON.stringify(one) })).sort((a, b) => a.text.length - b.text.length);
  let room = MOST_KNOWN;
  for (const { key, text } of all) {
    room -= text.length;
    if (room < 0 || !keep(KNOWN + key, text)) localStorage.removeItem(KNOWN + key);
  }
}
function learn(key: string, part: Partial<LastKnown>): void {
  const before = known.get(key);
  const next = { ...NOTHING_KNOWN, ...before, ...part };
  if (before && JSON.stringify(next) === JSON.stringify(before)) return;
  known.set(key, next);
  saveKnown();
}

export function startKnowing(): void {
  const stops = new Map<string, () => void>();
  const look = () => {
    const servers = client.servers().filter(({ key }) => key !== "");
    for (const [key, stop] of stops) {
      if (servers.some((server) => server.key === key && server.state === "ready")) continue;
      stop();
      stops.delete(key);
    }
    for (const { key, state } of servers) {
      if (state !== "ready" || stops.has(key)) continue;
      const from = client.at(key);
      // An older server has none of this. What came from a server that is gone by now is not for anybody.
      const take = (part: Partial<LastKnown>) => { if (client.server(key) === from) learn(key, part); };
      const schedules = () => void from.schedules().then(({ schedules }) => take(keptSchedules(schedules)), () => {});
      const apps = () => void from.toolApps().then(async ({ apps }) => {
        const isPublic = apps.length === 0 ? undefined : await publicAddresses().catch(() => undefined);
        take({ apps: appsOf(apps, isPublic), more: moreApps(apps) });
      }).catch(() => {});
      const secrets = () => void from.variables().then(({ variables }) => take({ secrets: secretsOf(variables) }), () => {});
      for (const read of [schedules, apps, secrets]) read();
      const ends = [from.onShared(schedules), from.onTools(apps), from.onVariables(secrets)];
      stops.set(key, () => ends.forEach((end) => end()));
    }
    for (const key of known.keys()) {
      if (client.server(key) !== undefined) continue;
      known.delete(key);
      localStorage.removeItem(KNOWN + key);
    }
  };
  look();
  client.subscribeServers(look);
}

// The lists

/** `isSaved`: it is there after the app starts again. */
type Kept = CutOff & { isSaved: boolean };
let lists: readonly Kept[] = [...saved(LIST, (text) => readCutOff(text, schedulesIn)).values()].map((one) => ({ ...one, isSaved: true })).sort((a, b) => a.at - b.at);
const listeners = new Set<() => void>();
function put(next: readonly Kept[]): void {
  lists = next;
  for (const listener of listeners) listener();
}
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
export const useCutOffs = (): readonly Kept[] => useSyncExternalStore(subscribe, () => lists);
export const cutOffOf = (id: string): CutOff | undefined => lists.find((one) => one.id === id);
export function putCutOff(list: CutOff): void {
  const isSaved = keep(LIST + list.id, JSON.stringify({ ...list, isSaved: undefined }));
  const next = { ...list, isSaved };
  put(cutOffOf(list.id) ? lists.map((one) => (one.id === list.id ? next : one)) : [...lists, next]);
}
export function changeCutOff(id: string, part: Partial<CutOff>): void {
  const before = cutOffOf(id);
  if (before) putCutOff({ ...before, ...part });
}
export function endCutOff(id: string): void {
  localStorage.removeItem(LIST + id);
  put(lists.filter((one) => one.id !== id));
}
