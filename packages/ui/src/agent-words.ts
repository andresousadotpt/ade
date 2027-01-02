import type { Agent, Server } from "@ade/client";
import type { Row } from "./page.tsx";
import { span } from "./server-words.ts";

// What the app says about an agent before it runs. Nobody can know then whether it is signed in, so this is how its
// last use went, and when.

const MINUTE = 60_000;
const ago = (at: number, now: number) => (now - at < MINUTE ? "just now" : `${span(at, now)} ago`);

export type LastWords = { state: NonNullable<Row["state"]> | undefined; about: string; /** A sign-in is the next step, or nothing is known. */ signIn: boolean };
export function lastWords({ last }: Pick<Agent, "last">, now: number): LastWords {
  // An older server never says it.
  if (last === undefined) return { state: undefined, about: "Sign in starts the agent and asks it how", signIn: true };
  if (last === null) return { state: undefined, about: "Not used here yet", signIn: true };
  const at = ago(last.at, now);
  switch (last.how) {
    case "answered": return { state: { words: "Ready", tone: "allowed" }, about: `Answered ${at}`, signIn: false };
    case "signed_in": return { state: { words: "Ready", tone: "allowed" }, about: `Was signed in ${at}`, signIn: false };
    case "signed_out": return { state: { words: "Sign-in needed", tone: "needs_you" }, about: `Was signed out ${at}`, signIn: true };
    case "failed": return { state: { words: "Didn't start", tone: "error" }, about: `Tried ${at}`, signIn: true };
  }
}

/** "hetzner-1 and mac-mini" */
const listed = (names: string[]) => (names.length < 3 ? names.join(" and ") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`);
/** "Also on hetzner-1." Empty when no other server has it. */
export const alsoOn = (names: string[]): string => (names.length === 0 ? "" : `Also on ${listed(names)}`);
export const onlyThere = (names: string[]): string => `On ${listed(names)}, not here`;

/** The other servers that have this agent, as far as this app knows now. */
export const serversWith = <T extends Pick<Server, "key">>(id: string, here: string, servers: readonly T[], agentsOf: (key: string) => readonly Agent[] | undefined): T[] =>
  servers.filter(({ key }) => key !== here && agentsOf(key)?.some((agent) => agent.id === id) === true);
/** Agents that other servers have and this one has not, by their names. */
export function missingAgents(here: readonly Agent[], others: readonly (readonly Agent[])[]): Agent[] {
  const known = new Set(here.map(({ id }) => id));
  const all = others.flat().filter(({ id }) => !known.has(id) && known.add(id));
  return all.sort((a, b) => a.name.localeCompare(b.name));
}
