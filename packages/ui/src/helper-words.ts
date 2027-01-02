import { type CommandRow, type Server, type Session } from "@ade/client";
import { duration } from "./folds.ts";
import { showHidden } from "./hidden-characters.ts";
import type { IconName } from "./icons.tsx";
import { counts } from "./session-list.ts";
import { list } from "./variables.ts";

// What the app says about agents that work for another agent. docs/helpers.md is the contract.

const shown = (text: string) => showHidden(text).text;
/** A session of a server, as the whole app calls it. */
export const idOn = (key: string, session: string): string => (key === "" ? session : `${key}~${session}`);

/** The session that this one works for. It can be on another server, and the app may not know it. */
export function askerOf({ asker, link }: Session, servers: readonly Server[]): string | undefined {
  if (asker) return asker;
  const there = link?.helper === true ? servers.find(({ id }) => id === link.machine) : undefined;
  return there && idOn(there.key, link!.session);
}

/** More than a helper of a helper can't be, but what another server says is not checked here. */
const DEEP = 4;
/**
 * The sessions without the helpers of those that are there. The one at the top says what its helpers need, and how many
 * of them work.
 */
export function foldHelpers(sessions: Session[], servers: readonly Server[]): { sessions: Session[]; working: ReadonlyMap<string, number>; top: (id: string) => string } {
  const askers = new Map<string, string>();
  for (const session of sessions) {
    const asker = session.asker || session.link ? askerOf(session, servers) : undefined;
    if (asker !== undefined) askers.set(session.id, asker);
  }
  if (askers.size === 0) return { sessions, working: new Map(), top: (id) => id };
  const byId = new Map(sessions.map((session) => [session.id, session]));
  const top = (id: string) => {
    let found = id;
    for (let deep = 0; deep < DEEP; deep++) {
      const asker = askers.get(found);
      if (asker === undefined || !byId.has(asker)) return found;
      found = asker;
    }
    // A circle is no answer.
    return id;
  };
  const working = new Map<string, number>();
  const waits = new Map<string, Session>();
  const own = sessions.filter((session) => {
    const above = top(session.id);
    if (above === session.id) return true;
    if (session.status !== "done") working.set(above, (working.get(above) ?? 0) + 1);
    const first = waits.get(above);
    if (session.status === "needs_you" && (!first || session.statusAt < first.statusAt)) waits.set(above, session);
    return false;
  });
  const merged = own.map((session) => {
    const first = waits.get(session.id);
    if (!first || session.settled) return session;
    // Its own server wakes it for a helper there, and can't know of one on another server.
    const awake = session.snoozed && first.statusAt > session.snoozed.since ? { ...session, snoozed: null } : session;
    return session.status !== "needs_you" ? { ...awake, status: first.status, waiting: first.waiting, statusAt: first.statusAt } : awake;
  });
  return { sessions: merged, working, top };
}

/** The helpers of this session that the app knows, and that are not done. */
export const workingFor = (id: string, sessions: readonly Session[], servers: readonly Server[]): Session[] =>
  sessions.filter((session) => session.status !== "done" && (session.asker || session.link) && askerOf(session, servers) === id)
    // First what needs the user, and then the oldest.
    .sort((a, b) => Number(b.status === "needs_you") - Number(a.status === "needs_you") || a.statusAt - b.statusAt);

/** How a task of a helper goes. */
export function helperStatus({ state, helper, server, problem, ms }: CommandRow): { words: string; icon: IconName; tone: "needs_you" | "running" | "done" | "over" } {
  if (state === "running" || state === "waiting") {
    if (helper?.waits || server?.stage === "waits") return { words: "Needs you", icon: "alert", tone: "needs_you" };
    const words = server?.stage === "sends" ? "Sending the code" : (server ? server.stage === "runs" : helper?.session != null) ? "Running" : "Getting ready";
    return { words, icon: "running", tone: "running" };
  }
  if (state === "refused") return { words: "Not allowed", icon: "close", tone: "over" };
  if (problem !== undefined) return { words: "Could not go on", icon: "alert", tone: "needs_you" };
  if (state === "cancelled") return { words: "Stopped", icon: "minus", tone: "over" };
  return { words: ms !== null && ms >= 1_000 ? `Done in ${duration(ms)}` : "Done", icon: "check", tone: "done" };
}

export type HelperLine = { icon: IconName; tone: "" | "warn"; words: string; side?: string };
const names = (all: readonly string[], more: number) => (more > 0 ? `${all.map(shown).join(", ")} and ${more} more` : list(all.map(shown)));
const SECRETS = "They look like secrets";
/** You see what would come into your folder before you bring it in. */
const SHOWN_NAMES = 8;

/** What there is to say below the title, in the order of time. */
export function helperLines({ code, helper, problem, state }: CommandRow): HelperLine[] {
  const lines: HelperLine[] = [];
  if (code && code.leftOut.length > 0) lines.push({ icon: "lock", tone: "", words: `Began without ${names(code.leftOut, code.more)}`, side: SECRETS });
  if (state === "running" || !helper) return lines;
  const { work } = helper;
  if (problem !== undefined) lines.push({ icon: "alert", tone: "warn", words: shown(problem) });
  if (helper.withheld) lines.push({ icon: "shield", tone: "warn", words: "It has text that other people wrote. So its answer and its work did not go to the agent here" });
  if (work && work.leftOut.length > 0) lines.push({ icon: "lock", tone: "", words: `Stayed in its copy: ${names(work.leftOut, work.more)}`, side: SECRETS });
  if (work && work.files > 0) {
    const few = work.names.slice(0, SHOWN_NAMES);
    const count = work.files === 1 ? "1 file changed" : `${work.files.toLocaleString("en")} files changed`;
    lines.push({ icon: "changes", tone: "", words: few.length > 0 ? `${count}: ${names(few, work.files - few.length)}` : count, side: counts(work) });
  }
  return lines;
}

/** Whose task the agent of a session got. */
export function taskFrom(session: Session | undefined, asker: Session | undefined): string {
  if (session?.link) return `Task from an agent on ${shown(session.link.name)}`;
  return asker ? `Task from the agent of “${shown(asker.title)}”` : "Task from another agent";
}

