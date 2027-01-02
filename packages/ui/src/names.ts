import type { Named, NamedAgent, Names, Server } from "@ade/client";
import { showHidden } from "./hidden-characters.ts";
import { serverName, STATES } from "./server-words.ts";

// Models, agents and servers in the list for `@`, and what the user chose from it. docs/chat.md is the contract.

/** What the message says about it, without its words. */
export type Target = Omit<Named, "text">;
/** `away`: nobody can reach its server now. It can still be chosen. */
export type NameItem = { kind: "name"; name: string; /** What stands in the field, when it says more than the name. */ words?: string; more: string; target: Target; away: boolean };
/** What an `@` in a field stands for. */
export type Chosen = { path: string } | { target: Target };

/** Shorter words would find too many models. */
const MODELS_FROM = 2;
const MOST = 30;

const shown = (text: string) => showHidden(text).text.trim();

/** The agents first, then the servers, and then the models of each agent. `here` is the server of the session. */
export function nameItems(names: Names | undefined, here: Server | undefined, servers: readonly Server[]): NameItem[] {
  if (!names) return [];
  const agents: NameItem[] = [];
  const places: NameItem[] = [];
  const models: NameItem[] = [];
  const add = (all: readonly NamedAgent[], where: string, server: string | undefined, away: boolean) => {
    const at = server === undefined ? {} : { server };
    // Two servers can have the same agent, and the message has to say which one.
    const words = (name: string) => (server === undefined ? {} : { words: `${name} on ${where}` });
    for (const agent of all) {
      const name = shown(agent.name) || shown(agent.id);
      agents.push({ kind: "name", name, ...words(name), more: `Agent on ${where}`, target: { agent: agent.id, ...at }, away });
      for (const model of agent.models) models.push({ kind: "name", name: shown(model.name) || shown(model.value), ...words(shown(model.name) || shown(model.value)), more: `${name} on ${where}`, target: { agent: agent.id, model: model.value, ...at }, away });
    }
  };
  const [own, ...others] = names.servers;
  const ownName = serverName(here);
  // With only one server, there is nothing to choose.
  if (own && others.length > 0 && ownName !== "") places.push({ kind: "name", name: ownName, more: `Server, ${here!.state}`, target: {}, away: false });
  add(names.agents, ownName, undefined, false);
  const titles = new Set([ownName]);
  for (const { machine, name, agents } of others) {
    // The app may not know a server that the server of the session knows.
    const known = servers.find(({ id }) => id === machine);
    const found = names.there.get(machine);
    const away = known ? known.state !== "ready" : found === null;
    const called = serverName(known) || shown(name);
    // Another one may not look like this one.
    const title = titles.has(called) ? `${called} (${machine.slice(0, 6)})` : called;
    titles.add(title);
    places.push({ kind: "name", name: title, more: ["Server", known ? STATES[known.state].words.toLowerCase() : away ? "no answer" : "", agents ? "" : "read only"].filter(Boolean).join(", "), target: { server: machine }, away });
    add(found ?? [], title, machine, away);
  }
  return [...agents, ...places, ...models].filter(({ name }) => name !== "");
}

/** Those with a word that starts with the query. The ones that start with it themselves are first. */
export function matchNames(items: readonly NameItem[], query: string): NameItem[] {
  const wanted = query.toLowerCase();
  if (wanted === "") return [];
  const first: NameItem[] = [];
  const later: NameItem[] = [];
  for (const item of items) {
    if (item.target.model !== undefined && wanted.length < MODELS_FROM) continue;
    const name = item.name.toLowerCase();
    // A word of the field has no spaces.
    if (name.startsWith(wanted) || name.replaceAll(" ", "").startsWith(wanted)) first.push(item);
    else if (name.split(/[\s\-_/.:()]+/).some((word) => word.startsWith(wanted))) later.push(item);
  }
  return [...first, ...later].slice(0, MOST);
}

const sameTarget = (a: Target, b: Target) => a.agent === b.agent && a.model === b.model && a.server === b.server;
export const sameChosen = (a: Chosen, b: Chosen): boolean => ("path" in a ? "path" in b && a.path === b.path : "target" in b && sameTarget(a.target, b.target));
