import type { Problem, Server } from "@ade/client";
import { serverName } from "./server-words.ts";
import { space } from "./settings-pages.ts";

// What is wrong with the servers, and what the user does not want to see now. See docs/problems.md.

/** A problem, and the server that has it. */
export type Found = { server: Server; problem: Problem };
export type Way = "clears" | "hour" | "tomorrow";
/** What was dismissed, by server, problem and level. */
export type Dismissed = Readonly<Record<string, { /** Which time it was wrong. */ since: number; /** Null: until it clears. */ until: number | null }>>;

const HOUR = 3_600_000;
const LEVELS: readonly Problem["level"][] = ["warning", "urgent"];
const rank = ({ level }: Problem): number => LEVELS.indexOf(level);
const keyOf = (server: string, id: string, level: string): string => JSON.stringify([server, id, level]);

function untilOf(way: Way, now: number): number | null {
  if (way === "clears") return null;
  if (way === "hour") return now + HOUR;
  const day = new Date(now);
  return new Date(day.getFullYear(), day.getMonth(), day.getDate() + 1).getTime();
}

const isOver = ({ until }: Dismissed[string], now: number): boolean => until !== null && until <= now;

/** Whoever dismissed the stronger level does not want the weaker one either, when it gets better. */
export const isDismissed = (all: Dismissed, { server, problem }: Found, now: number): boolean =>
  LEVELS.slice(rank(problem)).some((level) => {
    const one = all[keyOf(server.key, problem.id, level)];
    return one !== undefined && one.since === problem.since && !isOver(one, now);
  });

/** What is over, or was about an earlier time, goes away with it. */
export function dismiss(all: Dismissed, { server, problem }: Found, way: Way, now: number): Dismissed {
  const before = new Set(LEVELS.map((level) => keyOf(server.key, problem.id, level)));
  const kept = Object.entries(all).filter(([key, one]) => !isOver(one, now) && (!before.has(key) || one.since === problem.since));
  return { ...Object.fromEntries(kept), [keyOf(server.key, problem.id, problem.level)]: { since: problem.since, until: untilOf(way, now) } };
}

/** When something that was dismissed comes back by itself. */
export function nextEnd(all: Dismissed, now: number): number | undefined {
  const ends = Object.values(all).flatMap(({ until }) => (until !== null && until > now ? [until] : []));
  return ends.length === 0 ? undefined : Math.min(...ends);
}

/** What was saved can be from another version, or changed by hand. */
export function readDismissed(text: string | null): Dismissed {
  try {
    const all: unknown = JSON.parse(text ?? "{}");
    if (typeof all !== "object" || all === null) return {};
    const isOne = (one: unknown): one is Dismissed[string] => {
      const { since, until } = (one ?? {}) as Record<string, unknown>;
      return typeof since === "number" && (until === null || typeof until === "number");
    };
    return Object.fromEntries(Object.entries(all).filter((entry): entry is [string, Dismissed[string]] => isOne(entry[1])));
  } catch {
    return {};
  }
}

/** Nothing stays of a server that is not in the app any more. */
export const withoutGone = (all: Dismissed, isThere: (server: string) => boolean): Dismissed =>
  Object.fromEntries(Object.entries(all).filter(([key]) => {
    try {
      return isThere((JSON.parse(key) as string[])[0]!);
    } catch {
      return false;
    }
  }));

/** A server that is away for a moment keeps its problems. Of one that is away for longer, nobody knows. */
const isKnown = ({ state }: Server): boolean => state === "ready" || state === "reconnecting";

/** The worst first, and the least space first. */
export function problemsOf(servers: readonly Server[], of: (server: string) => readonly Problem[]): Found[] {
  const all = servers.filter(isKnown).flatMap((server) => of(server.key).map((problem) => ({ server, problem })));
  return all.sort((a, b) => rank(b.problem) - rank(a.problem) || a.problem.free - b.problem.free);
}

export const holdsCopies = ({ problem }: Found): boolean => problem.holds.includes("copies");

/** "3.2 GB left. Agents fail once it is full." With two disks, it says which one. */
export function problemWords({ server, problem }: Found): { title: string; about: string } {
  const name = serverName(server) || "This server";
  const urgent = problem.level === "urgent";
  const on = problem.holds.length > 1 ? "" : holdsCopies({ server, problem }) ? " on the disk with the separate copies" : " on the disk with the sessions";
  return {
    title: urgent ? `${name} has almost no disk space left` : `${name} is almost out of disk space`,
    about: `${space(problem.free)} left${on}. ${urgent ? "Agents can fail at any moment." : "Agents fail once it is full."}`,
  };
}

/** For the sign, which has no words on screen. */
export function signWords(found: readonly Found[]): string {
  if (found.length === 1) return problemWords(found[0]!).title;
  const servers = new Set(found.map(({ server }) => server.key)).size;
  return servers > 1 ? `${servers} servers have a problem` : `${serverName(found[0]?.server)} has ${found.length} problems`;
}
