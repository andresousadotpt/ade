import type { Server, Session } from "@ade/client";
import { foldHelpers } from "./helper-words.ts";
import { showHidden } from "./hidden-characters.ts";

// What the tools beside the chat say, without the page. docs/beside-the-chat.md is the contract.

/** The names of the terminals of a session: what runs in front, or "Shell". Those with the same name get their place, too. */
export function tabNames(commands: readonly (string | null)[]): string[] {
  const names = commands.map((command) => (command === null ? "Shell" : showHidden(command).text));
  return names.map((name, i) => (names.filter((other) => other === name).length > 1 ? `${name} ${i + 1}` : name));
}

/** Everyone who works on the same thing as this session. The one at the top is first, and then what needs the user. */
export function familyOf(id: string, sessions: readonly Session[], servers: readonly Server[]): Session[] {
  const { top } = foldHelpers([...sessions], servers);
  const first = top(id);
  const rank = (session: Session) => (session.id === first ? 0 : session.status === "needs_you" ? 1 : session.status === "running" ? 2 : 3);
  return sessions.filter((session) => session.id === first || top(session.id) === first).sort((a, b) => rank(a) - rank(b) || b.statusAt - a.statusAt);
}

/** A sign on a tool that is closed: somebody waits for the user, or something goes on. `words` go into its name. */
export type Dot = { tone: "needs_you" | "info"; words: string };
export function agentsDot(id: string, family: readonly Session[]): Dot | undefined {
  const others = family.filter((session) => session.id !== id);
  if (others.some(({ status }) => status === "needs_you")) return { tone: "needs_you", words: "an agent needs you" };
  return others.some(({ status }) => status === "running") ? { tone: "info", words: "an agent works" } : undefined;
}
