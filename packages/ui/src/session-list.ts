import { serverOf, type Session } from "@ade/client";
import type { IconName } from "./icons.tsx";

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

export function statusOf({ status, waiting, statusAt, schedule }: Session, now: number): { words: string; icon: IconName } {
  if (status === "done" && schedule?.waits) return { words: `Needs you ${age(statusAt, now)}`.trim(), icon: ICONS.needs_you };
  const icon = status === "needs_you" && waiting === "value" ? "key" : ICONS[status];
  if (status === "done") return { words: "Done", icon };
  return { words: `${status === "running" ? "Running" : waiting ? WAITING[waiting] : "Needs you"} ${age(statusAt, now)}`.trim(), icon };
}

/** Without accents and capitals, so that "sessao" finds "Sessão". */
export const plain = (text: string) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

export type Groups = Record<"needs_you" | "done" | "working" | "settled", Session[]>;

/** What the list is limited to. Sessions of any kind fit when nothing is chosen for it. */
export type Filter = { /** By its key. */ server?: string; project?: string; agent?: string; state?: keyof Groups };
export const STATES: Record<keyof Groups, string> = { needs_you: "Needs you", done: "Done", working: "Working", settled: "Settled" };

const groupOf = (session: Session): keyof Groups => (session.settled ? "settled" : session.status === "running" ? "working" : needsUser(session) ? "needs_you" : "done");

/** The order of the list: first what needs the user. In each group, what changed last is first. */
export function groupSessions(sessions: Session[], query = "", { server, project, agent, state }: Filter = {}): Groups {
  const groups: Groups = { needs_you: [], done: [], working: [], settled: [] };
  const words = plain(query).split(/\s+/).filter(Boolean);
  for (const session of sessions) {
    const group = groupOf(session);
    if ((server !== undefined && server !== serverOf(session.id)) || (project ?? session.project) !== session.project || (agent ?? session.agent) !== session.agent || (state ?? group) !== group) continue;
    const text = words.length > 0 ? plain(`${session.title} ${session.project}`) : "";
    if (!words.every((word) => text.includes(word))) continue;
    groups[group].push(session);
  }
  for (const group of Object.values(groups)) group.sort((a, b) => b.statusAt - a.statusAt);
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

/** Two letters and one of six colours for a project. The same name always looks the same. */
export function badge(project: string): { letters: string; colour: number } {
  let sum = 0;
  for (const letter of project) sum = (sum * 31 + letter.codePointAt(0)!) % 65_521;
  return { letters: [...project.replace(/[^\p{L}\p{N}]/gu, "")].slice(0, 2).join("").toUpperCase() || "?", colour: sum % 6 };
}
