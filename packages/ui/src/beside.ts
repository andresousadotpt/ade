import type { Processes, Row, Server, Session } from "@ade/client";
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

/** Why a session can't have a side chat. */
export function noSideChat({ side, link }: Session, agent: { name: string; asks?: boolean } | undefined): string | undefined {
  if (link) return "Agents of another server use this session, so it has no side chat.";
  if (side === undefined) return "The server of this session has an older version of ADE. Update it to ask here.";
  if (agent?.asks === false) return `${agent.name} decides by itself when to ask. So ADE can't make sure that it only reads, and there is no side chat.`;
  return undefined;
}

/** The last question of a side chat with its answer, as a quote. Nothing while there is no answer. */
export function quoteOf(rows: readonly (Row | undefined)[]): string | undefined {
  const asked = rows.findLastIndex((row) => row?.type === "user");
  const said = rows.slice(asked + 1).findLast((row) => row?.type === "text" && row.text.trim() !== "");
  const question = rows[asked];
  if (question?.type !== "user" || said?.type !== "text" || !said.done) return undefined;
  return `From the side chat:\n\n${asQuote(`**${question.text.trim().replace(/\s*\n\s*/g, " ")}**`)}\n>\n${asQuote(said.text)}`;
}
/** The field for messages shows nothing that is hidden, and it makes a new line of each kind of line end. */
export const asQuote = (text: string): string => showHidden(text.replace(/\r\n?/g, "\n")).text.trim().split("\n").map((line) => `> ${line}`.trimEnd()).join("\n");

type Port = Processes["ports"][number];
/** Where programs listen that a page can be at: those that the agent of this session started, and the others. */
export function placesIn(ports: readonly Port[], sessionId: string): { own: Port[]; others: Port[] } {
  const ofSession = ({ session }: Port) => session === sessionId;
  const open = ports.filter(({ own }) => !own);
  // A program can listen in two ways on one port. What the agent started counts first.
  const each = [...open.filter(ofSession), ...open.filter((port) => !ofSession(port))].filter(({ port }, i, all) => all.findIndex((other) => other.port === port) === i);
  return { own: each.filter(ofSession), others: each.filter((port) => !ofSession(port)) };
}
