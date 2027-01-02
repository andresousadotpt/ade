import { serverOf, type Session } from "@ade/client";
import type { IconName } from "./icons.tsx";
import { untilWords } from "./limit-words.ts";
import { colourOf } from "./project-colours.ts";

// What the lists of sessions show, for the desktop and the phone.

const MINUTE = 60_000;

/** "2m", "3h" or "4d". Empty in the first minute, and when nobody knows. */
export function age(since: number, now: number): string {
  const minutes = since > 0 ? Math.floor((now - since) / MINUTE) : 0;
  if (minutes < 1) return "";
  if (minutes < 60) return `${minutes}m`;
  return minutes < 1_440 ? `${Math.floor(minutes / 60)}h` : `${Math.floor(minutes / 1_440)}d`;
}

const WAITING = { approval: "Approve", question: "Answer", value: "Needs value", command: "Approve", proposal: "Look at it" } as const;
const ICONS: Record<Session["status"], IconName> = { needs_you: "alert", running: "running", done: "check" };

/** It waits for the user, or its schedule ended the run because of that. */
export const needsUser = ({ status, schedule }: Session): boolean => status === "needs_you" || (status === "done" && schedule?.waits === true);

/**
 * Only when nothing goes on, and nothing waits for the agent. `ended`: its turn is over, and a value or a command may still
 * be open. Settling then ends it, which a phone may not do.
 */
export const canSettle = ({ settled, live, status, waiting }: Session, hasMessages: boolean, ended: boolean, phone = false): boolean =>
  settled || (live && !hasMessages && (status === "done" || ((waiting === "value" || waiting === "command" || waiting === "proposal") && ended && !phone)));

/** The user wants to see it later. */
export const isSnoozed = ({ snoozed, settled }: Session): boolean => !settled && snoozed != null;

/** The server has to know how, and the list shows no helper. */
export const canSnooze = ({ snoozed, settled, asker, live }: Session): boolean => snoozed !== undefined && !settled && !asker && live;

export function statusOf(session: Session, now: number): { words: string; icon: IconName } {
  const { status, waiting, statusAt, schedule, limit, snoozed } = session;
  if (isSnoozed(session)) return { words: `Until ${untilWords(snoozed!.until, now)}`, icon: "clock" };
  if (status === "done" && schedule?.waits) return { words: `Needs you ${age(statusAt, now)}`.trim(), icon: ICONS.needs_you };
  const icon = status === "needs_you" && waiting === "value" ? "key" : ICONS[status];
  if (status === "done" && limit) return { words: limit.waits && limit.until !== null ? `Until ${untilWords(limit.until, now)}` : "Limit reached", icon: "clock" };
  if (status === "done") return { words: "Done", icon };
  return { words: `${status === "running" ? "Running" : waiting ? WAITING[waiting] : "Needs you"} ${age(statusAt, now)}`.trim(), icon };
}

/** Without accents and capitals, so that "sessao" finds "Sessão". */
export const plain = (text: string) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

export type Groups = Record<"needs_you" | "done" | "working" | "snoozed" | "settled", Session[]>;

/** What the list is limited to. Sessions of any kind fit when nothing is chosen for it. */
export type Filter = { /** By its key. */ server?: string; project?: string; agent?: string; state?: keyof Groups };
export const STATES: Record<keyof Groups, string> = { needs_you: "Needs you", done: "Done", working: "Working", snoozed: "Snoozed", settled: "Settled" };

const groupOf = (session: Session): keyof Groups => (session.settled ? "settled" : isSnoozed(session) ? "snoozed" : session.status === "running" || session.limit?.waits ? "working" : needsUser(session) ? "needs_you" : "done");

/** The order of the list: first what needs the user. In each group, what changed last is first, and what comes back first. */
export function groupSessions(sessions: Session[], query = "", { server, project, agent, state }: Filter = {}): Groups {
  const groups: Groups = { needs_you: [], done: [], working: [], snoozed: [], settled: [] };
  const words = plain(query).split(/\s+/).filter(Boolean);
  for (const session of sessions) {
    const group = groupOf(session);
    if ((server !== undefined && server !== serverOf(session.id)) || (project ?? session.project) !== session.project || (agent ?? session.agent) !== session.agent || (state ?? group) !== group) continue;
    const text = words.length > 0 ? plain(`${session.title} ${session.project} ${session.branch ?? ""}`) : "";
    if (!words.every((word) => text.includes(word))) continue;
    groups[group].push(session);
  }
  for (const group of Object.values(groups)) group.sort((a, b) => b.statusAt - a.statusAt);
  groups.snoozed.sort((a, b) => a.snoozed!.until - b.snoozed!.until);
  return groups;
}

/** The next session that waits for the user, after the one that is open. */
export function nextWaiting(sessions: Session[], openId: string | undefined): string | undefined {
  const waiting = groupSessions(sessions).needs_you;
  return waiting[(waiting.findIndex((s) => s.id === openId) + 1) % waiting.length]?.id;
}

/** "+9 −3", without what is zero. */
export const counts = ({ added, removed }: { added: number; removed: number }): string =>
  [added > 0 && `+${added}`, removed > 0 && `−${removed}`].filter(Boolean).join(" ");

/** Two letters and a colour for a project. */
export const badge = (project: string): { letters: string; colour: number } =>
  ({ letters: [...project.replace(/[^\p{L}\p{N}]/gu, "")].slice(0, 2).join("").toUpperCase() || "?", colour: colourOf(project) });
