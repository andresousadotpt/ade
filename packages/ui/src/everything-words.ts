import type { Said, Session } from "@ade/client";
import { list } from "./variables.ts";
import { plain } from "./session-list.ts";

// What the field for everything finds, and in which order. docs/find.md is the contract.

export type Group = "sessions" | "commands" | "projects" | "servers" | "pages" | "settings" | "said";
/** `about` stands beside the name. `words`: what else it is found by. */
export type Thing = { id: string; group: Group; name: string; about: string; words?: string };
export type Found<T extends Thing> = { group: Group; things: T[] };

export const TITLES: Record<Group, string> = { sessions: "Sessions", commands: "Commands", projects: "Projects", servers: "Servers", pages: "Pages", settings: "Settings", said: "Said in sessions" };
const ORDER: Group[] = ["sessions", "commands", "projects", "servers", "pages", "settings"];
/** Lines of a group. Another letter brings the others. */
const MOST = 6;
/** Before something is typed. */
export const LAST_SESSIONS = 6;
/** Fewer letters are in everything that somebody said. */
export const LEAST_LETTERS = 3;

const LETTER = /[\p{L}\p{N}]/u;
/** Whether a word of the text starts with this. */
function begins(text: string, word: string): boolean {
  for (let at = text.indexOf(word); at >= 0; at = text.indexOf(word, at + 1)) if (at === 0 || !LETTER.test(text[at - 1]!)) return true;
  return false;
}

/** How well something fits, or -1. The name counts more than what stands beside it. */
function rank({ name, about, words = "" }: Thing, query: string, parts: string[]): number {
  const text = plain(name);
  if (text.startsWith(query)) return 3;
  const all = `${text} ${plain(`${about} ${words}`)}`;
  if (!parts.every((part) => all.includes(part))) return -1;
  return parts.every((part) => begins(text, part)) ? 2 : parts.every((part) => text.includes(part)) ? 1 : 0;
}

/** The groups with what fits, the one with the best line first. In each, what fits equally well stays in its order. */
export function findThings<T extends Thing>(things: readonly T[], typed: string): Found<T>[] {
  const parts = plain(typed).split(/\s+/).filter(Boolean);
  if (parts.length === 0) return [];
  const query = parts.join(" ");
  const ranked = things.map((thing) => ({ thing, rank: rank(thing, query, parts) })).filter(({ rank }) => rank >= 0);
  return ORDER.map((group) => ({ group, ranked: ranked.filter(({ thing }) => thing.group === group).sort((a, b) => b.rank - a.rank) }))
    .filter(({ ranked }) => ranked.length > 0)
    .sort((a, b) => b.ranked[0]!.rank - a.ranked[0]!.rank)
    .map(({ group, ranked }) => ({ group, things: ranked.slice(0, MOST).map(({ thing }) => thing) }));
}

/** The sessions of before, the last one first. */
export const lastSessions = (sessions: readonly Session[], openId: string | undefined): Session[] =>
  sessions.filter(({ id, settled, snoozed }) => id !== openId && !settled && !snoozed).sort((a, b) => b.statusAt - a.statusAt).slice(0, LAST_SESSIONS);

/** What was said on all servers, in the sessions that the app knows. Each server sends its newest first. */
export function joinSaid(finds: readonly Said[], sessions: ReadonlyMap<string, Session>): (Said & { of: Session })[] {
  const known = finds.flatMap((said) => {
    const of = sessions.get(said.session);
    return of ? [{ ...said, of }] : [];
  });
  return known.sort((a, b) => b.of.updatedAt - a.of.updatedAt).slice(0, MOST);
}

/** What the servers could not do. Names of servers. */
export type Missing = { away: string[]; old: string[]; failed: string[]; /** They stopped before their oldest session. */ cut: string[] };
export const NOTHING_MISSING: Missing = { away: [], old: [], failed: [], cut: [] };

/** The line under the results. */
export function noteWords(found: boolean, searching: boolean, { away, old, failed, cut }: Missing): string {
  const only = (servers: string[], why: string) => (servers.length === 0 ? "" : `${list(servers)} ${servers.length === 1 ? "is" : "are"} ${why}, so only the names of ${servers.length === 1 ? "its" : "their"} sessions were looked at`);
  const notes = [
    only(away, "away"),
    only(old, "too old to look at what was said"),
    failed.length > 0 && `${list(failed)} did not answer`,
    cut.length > 0 && `The oldest sessions of ${list(cut)} were not looked at`,
  ].filter((note) => note !== "" && note !== false);
  if (!found) notes.unshift(searching ? "Searching" : "Nothing found");
  return notes.join(". ");
}
