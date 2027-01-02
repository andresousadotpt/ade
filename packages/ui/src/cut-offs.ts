import { readSchedules, type Scheduled } from "@ade/client";
import { useSyncExternalStore } from "react";
import { client } from "./core.ts";
import { appsOf, NOTHING_KNOWN, readCutOffs, readKnown, secretsOf, type CutOff, type LastKnown } from "./cut-off-words.ts";

// Keeps what each other server said last, because nobody can ask one that is lost, and the lists of what to cut off.
// docs/removing.md is the contract.

const KNOWN = "ade:last-known";
const LISTS = "ade:cut-offs";
const schedulesIn = (value: unknown): Scheduled[] => readSchedules({ checkedAt: null, now: 0, schedules: value }).schedules;

/** A hacked server could fill the room of all settings of this app. */
const MOST_OF_ONE = 200_000;
const MOST = 1_000_000;

/** Without room, the app knows it until it closes. */
function keep(key: string, value: unknown): void {
  try {
    if (JSON.stringify(value).length > MOST) throw new Error("This is too much to keep");
    if (Array.isArray(value) ? value.length === 0 : Object.keys(value as object).length === 0) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify(value));
  } catch (error) {
    console.warn(key, error);
  }
}

// What each server said

let known = readKnown(localStorage.getItem(KNOWN), schedulesIn);
export const lastKnown = (key: string): LastKnown => known.get(key) ?? NOTHING_KNOWN;
function learn(key: string, part: Partial<LastKnown>): void {
  const before = lastKnown(key);
  const next = { ...before, ...part };
  // A run changes it again and again, and nobody needs to know here how the last one went.
  const text = JSON.stringify(next);
  if (text === JSON.stringify(before)) return;
  if (text.length > MOST_OF_ONE) return console.warn(KNOWN, "This server says too much to keep");
  known = new Map(known).set(key, next);
  keep(KNOWN, Object.fromEntries(known));
}
const still = (one: Scheduled): Scheduled => ({ ...one, last: null, working: false, next: null, week: { runs: 0, quiet: 0, ms: 0 } });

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
      const schedules = () => void from.schedules().then(({ schedules }) => take({ schedules: schedules.map(still) }), () => {});
      const apps = () => void from.toolApps().then(({ apps }) => take({ apps: appsOf(apps) }), () => {});
      const secrets = () => void from.variables().then(({ variables }) => take({ secrets: secretsOf(variables) }), () => {});
      for (const read of [schedules, apps, secrets]) read();
      const ends = [from.onShared(schedules), from.onTools(apps), from.onVariables(secrets)];
      stops.set(key, () => ends.forEach((end) => end()));
    }
    const gone = [...known.keys()].filter((key) => client.server(key) === undefined);
    if (gone.length === 0) return;
    known = new Map([...known].filter(([key]) => !gone.includes(key)));
    keep(KNOWN, Object.fromEntries(known));
  };
  look();
  client.subscribeServers(look);
}

// The lists

let lists = readCutOffs(localStorage.getItem(LISTS), schedulesIn);
const listeners = new Set<() => void>();
function saveLists(next: CutOff[]): void {
  lists = next;
  keep(LISTS, lists);
  for (const listener of listeners) listener();
}
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
export const useCutOffs = (): readonly CutOff[] => useSyncExternalStore(subscribe, () => lists);
export const cutOffOf = (id: string): CutOff | undefined => lists.find((one) => one.id === id);
export const putCutOff = (list: CutOff): void => saveLists([...lists.filter(({ id }) => id !== list.id), list]);
export const changeCutOff = (id: string, part: Partial<CutOff>): void => saveLists(lists.map((one) => (one.id === id ? { ...one, ...part } : one)));
export const endCutOff = (id: string): void => saveLists(lists.filter((one) => one.id !== id));
