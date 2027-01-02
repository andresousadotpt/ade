import type { ModelRun, Session } from "@ade/client";
import { isSnoozed, needsUser } from "./session-list.ts";

// Sessions that got the same task at the same time. docs/several-models.md is the contract.

/** A server runs so many agents at a time. */
export const MOST_MODELS = 4;

/** `first`: the most urgent one, which says where the entry stands in the list. */
export type Group = { id: string; title: string; first: Session; members: Session[] };

const byPlace = (a: Session, b: Session) => (a.several?.at ?? 0) - (b.several?.at ?? 0);
/** All that got this task, in the order of the form. */
export const membersOf = (sessions: readonly Session[], group: string | undefined): Session[] =>
  (group === undefined ? [] : sessions.filter(({ several }) => several?.id === group).sort(byPlace));

const urgency = (session: Session): number => (isSnoozed(session) ? 3 : needsUser(session) ? 0 : session.status === "running" || session.limit?.waits ? 1 : 2);

/** The sessions with one for each group, and the groups by that one. What is settled is not in a group any more, and one alone is none. */
export function foldSeveral(sessions: Session[]): { sessions: Session[]; groups: ReadonlyMap<string, Group> } {
  const all = new Map<string, Session[]>();
  for (const session of sessions) {
    if (!session.several || session.settled) continue;
    const members = all.get(session.several.id);
    if (members) members.push(session);
    else all.set(session.several.id, [session]);
  }
  const groups = new Map<string, Group>();
  const hidden = new Set<string>();
  for (const [id, members] of all) {
    if (members.length < 2) continue;
    // Of two that are as urgent, the one that the list would show first.
    const first = members.reduce((best, one) => (urgency(one) < urgency(best) || (urgency(one) === urgency(best) && one.statusAt > best.statusAt) ? one : best));
    for (const one of members) if (one !== first) hidden.add(one.id);
    groups.set(first.id, { id, title: first.several!.title, first, members: members.sort(byPlace) });
  }
  return groups.size === 0 ? { sessions, groups } : { sessions: sessions.filter(({ id }) => !hidden.has(id)), groups };
}

/** How each is called: by its model, or by its agent until that says which one it uses. Two with the same name get a number that no other name has already. */
export function modelNames(members: readonly Session[], agentName: (session: Session) => string): string[] {
  const names = members.map((session) => session.model ?? agentName(session));
  const taken = new Set(names);
  return names.map((name) => {
    if (names.filter((other) => other === name).length === 1) return name;
    let number = 1;
    while (taken.has(`${name} (${number})`)) number++;
    taken.add(`${name} (${number})`);
    return `${name} (${number})`;
  });
}

/** The same work: `a` and `b` name everything that the agent uses. */
export const sameRun = (a: ModelRun, b: ModelRun) => a.agent === b.agent && Object.keys(a.options).length === Object.keys(b.options).length && Object.entries(a.options).every(([id, value]) => b.options[id] === value);
/** With one more, unless it is there already. */
export const withRun = (runs: readonly ModelRun[], run: ModelRun): ModelRun[] => (runs.length >= MOST_MODELS || runs.some((other) => sameRun(other, run)) ? [...runs] : [...runs, run]);

/** Those that have to stop before they can be settled. */
export const stillBusy = (others: readonly Session[]): Session[] => others.filter(({ settled, status }) => !settled && status !== "done");
/** "A", "A and B" or "A, B and C". */
export const listed = (names: readonly string[]): string => (names.length < 2 ? (names[0] ?? "") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`);
