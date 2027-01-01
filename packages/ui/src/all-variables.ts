import type { Environment, Server, Shared, Variable, Variables } from "@ade/client";
import { showHidden } from "./hidden-characters.ts";
import { newId } from "./seal.ts";
import { awayWords, clientsOf, isClient, ONLY_CONTROLS, serverName } from "./server-words.ts";
import { allProjects, list, projectNames } from "./variables.ts";

// The variables of all servers as one list. Nothing here keeps a value.

/** What each server said, by its key in the app. */
export type Answers = ReadonlyMap<string, Variables>;

/** A project that the user can choose. The same one has another folder on each server. */
export type Choice = { key: string; name: string; /** The key of the project, by the server. */ at: ReadonlyMap<string, string> };

/** `claimed`: only this server itself says that it has the variable, and it can't be told whether that is true. `since`: how old its value is. */
export type Holder = { server: Server; variable: Variable; broken: boolean; claimed: boolean; since: number };

/** One variable. Its id is the same on all servers. */
export type Spread = {
  /** For the lists here. A server that says another name for an id gets a row of its own. */
  key: string;
  id: string;
  name: string;
  kind: Variable["kind"];
  environment: Environment | null;
  /** The name of the project. Null: all projects. */
  project: string | null;
  /** Null: a secret, or not the same on all servers. */
  value: string | null;
  differs: boolean;
  usedAt: number | null;
  /** The servers that say that they have it. */
  on: Holder[];
  /** Servers that it was sealed for, and that don't say that they have it: they are off, or couldn't take it. Also computers that run no agents and have it from before. */
  sealedFor: { server: Server; at: number; claimed: boolean; since: number }[];
};

/** With one server, the path tells two projects with one name apart. With several, the name says that it is the same project. */
export function choicesOf(servers: readonly Server[], answers: Answers): Choice[] {
  const all = new Map<string, { name: string; at: Map<string, string> }>();
  for (const { key } of servers) {
    const answer = answers.get(key);
    if (!answer) continue;
    const projects = allProjects(answer.projects, answer.variables);
    for (const [project, name] of projectNames(projects)) {
      const id = servers.length === 1 ? project : name;
      const choice = all.get(id) ?? { name, at: new Map() };
      choice.at.set(key, project);
      all.set(id, choice);
    }
  }
  return [...all].map(([key, choice]) => ({ key, ...choice }));
}

/** As the first server with it says: this computer, or one that was given it. The others could name another project. */
export const choiceOf = (choices: Choice[], { on: [first] }: Pick<Spread, "on">): Choice | undefined => choices.find(({ at }) => first?.variable.project && at.get(first.server.key) === first.variable.project.key);

/** Every variable once, in the order of their names. */
export function spread(servers: readonly Server[], answers: Answers, shared: Shared | undefined): Spread[] {
  const boxes = new Map<string, NonNullable<Shared["variables"]>>();
  for (const box of shared?.variables ?? []) boxes.set(box.id, [...(boxes.get(box.id) ?? []), box]);
  const holders = servers.flatMap((server) => (answers.get(server.key)?.variables ?? []).map((variable): Holder => {
    const own = boxes.get(variable.id)?.find(({ machine }) => machine === server.id);
    // What this computer says about itself is right. Another one with no box that counts only answers that it has this.
    const isHome = server.key === "";
    const claimed = !isHome && own?.claimed !== false;
    const since = isHome ? (variable.valueAt ?? 0) : own ? (own.since ?? own.at) : 0;
    return { server, variable, broken: answers.get(server.key)!.broken.includes(variable.id), claimed, since };
  }));
  const all = new Map<string, Spread>();
  // Those that only claim to have one come last, so they don't say what it is.
  for (const holder of holders.sort((a, b) => Number(a.claimed) - Number(b.claimed))) {
    const { variable } = holder;
    const { id, kind, environment, value, usedAt } = variable;
    const [name, project] = [showHidden(variable.name).text, variable.project && showHidden(variable.project.name).text];
    const key = JSON.stringify([id, name, environment, project]);
    const known = all.get(key);
    if (!known) all.set(key, { key, id, name, kind, environment, project, value, usedAt, differs: false, on: [holder], sealedFor: [] });
    else {
      known.on.push(holder);
      known.differs ||= known.value !== variable.value;
      if (known.differs) known.value = null;
      known.usedAt = Math.max(known.usedAt ?? 0, variable.usedAt ?? 0) || null;
      // One of them shows nothing, so nothing is shown.
      if (kind === "secret") known.kind = "secret";
    }
  }
  const first = new Map<string, Spread>();
  for (const one of all.values()) if (!first.has(one.id)) first.set(one.id, one);
  const everyone = [...servers, ...clientsOf(servers, shared)];
  for (const { id, machine, at, since, claimed } of everyone.length > 1 ? [...boxes.values()].flat() : []) {
    const server = everyone.find((one) => one.id === machine);
    if (server && !holders.some((one) => one.variable.id === id && one.server === server)) first.get(id)?.sealedFor.push({ server, at, claimed: claimed === true, since: since ?? at });
  }
  return [...all.values()].sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
}

/** A server takes a moment for what was just sealed for it. */
const SOON = 10_000;
/** Connected, and it still doesn't say that it has it. */
export const missingOn = ({ sealedFor }: Spread, now: number): Server[] => sealedFor.filter(({ server, at, claimed }) => server.state === "ready" && !claimed && now - at > SOON).map(({ server }) => server);

/** The computers that have it and run no agents. They can get no new value, and it can be taken away from them. */
export const clientsWith = ({ sealedFor }: Pick<Spread, "sealedFor">): Server[] => sealedFor.map(({ server }) => server).filter(isClient);

/** Those of them that lose it only when they let this app in. This computer takes what it says itself. */
export const unsureWith = (servers: readonly Server[], shared: Shared | undefined): Server[] => servers.filter((server) => isClient(server) && server.id !== shared?.me);

/** "on every server", "on hetzner-1 and mac-mini". */
export function onWords({ on, sealedFor }: Spread, servers: readonly Server[]): string {
  const names = servers.filter((server) => [...on, ...sealedFor].some((one) => one.server.key === server.key)).map(serverName);
  const clients = clientsWith({ sealedFor }).map(serverName);
  return `on ${list([...(names.length === servers.length && servers.length > 2 ? ["every server"] : names), ...clients])}`;
}

/** Servers that are away, and how many variables are only there. Nobody else can say their names. */
export function onlyAway(servers: readonly Server[], all: Spread[], shared: Shared | undefined): { server: Server; count: number }[] {
  const named = new Set(all.map(({ id }) => id));
  return [...servers, ...clientsOf(servers, shared)].filter(({ state }) => state !== "ready")
    .map((server) => ({ server, count: (shared?.variables ?? []).filter(({ id, machine }) => machine === server.id && !named.has(id)).length }))
    // What a computer without agents has is never in the list, so it is only worth a line when there is something.
    .filter(({ server, count }) => count > 0 || !isClient(server));
}

/** Why this server can't get a variable for this project. */
export function whyNot(server: Server, answer: Variables | undefined, recipient: string | null | undefined, choice: Choice | null): string | undefined {
  if (isClient(server)) return ONLY_CONTROLS;
  if (server.state === "refused") return awayWords(server);
  if (!recipient) return server.state === "ready" ? "Update ADE there first" : `${awayWords(server)}, and it has no key for variables yet`;
  if (choice === null || choice.at.has(server.key)) return undefined;
  if (!answer) return `${awayWords(server)}. Until it is back, it can only get variables for all projects`;
  const twice = answer.projects.filter(({ name }) => name === choice.name).length > 1;
  return twice ? `Two projects there are called ${choice.name}` : `${choice.name} is not there. Start a session in it first`;
}

/** The id for a value at this place. Another one when a server has something else under the one that is there. */
export function idFor(all: Spread[], there: ReadonlyMap<string, Variable>, name: string, project: string | null, environment: Environment | null): string {
  const ids = new Set([...there.values()].map(({ id }) => id));
  const [id] = ids;
  return ids.size === 1 && !all.some((one) => one.id === id && (one.name !== name || one.project !== project || one.environment !== environment)) ? id! : newId();
}

/** What is at this place already, by the server. */
export function thereAlready(all: Spread[], name: string, choice: Choice | null, environment: Environment | null, servers: readonly string[]): Map<string, Variable> {
  const there = new Map<string, Variable>();
  for (const { on } of all) {
    for (const { server, variable } of on) {
      const same = variable.name === name && variable.environment === environment && (variable.project?.key ?? null) === (choice === null ? null : choice.at.get(server.key));
      if (same && servers.includes(server.key)) there.set(server.key, variable);
    }
  }
  return there;
}

/** Every name that this app has heard, by the id of the variable. */
export type Names = ReadonlyMap<string, Pick<Variable, "name" | "kind">>;

export type Lost = {
  id: string;
  name: string;
  /** The secrets that were there and that another server has, and whether each of those has a newer value. */
  secrets: { variable: Spread; replaced: boolean }[];
  /** Names of secrets that nobody has now. */
  gone: string[];
  /** How many others were there, without a name. */
  unnamed: number;
  /** Everything that ends with "Hide". */
  ids: string[];
};
/** Servers that were removed, and what they still know. Plain variables are left out, because every agent could read them. */
export function lostServers(all: Spread[], shared: Shared | undefined, names: Names): Lost[] {
  return (shared?.removed ?? []).map(({ id, name, at }) => {
    const ids = (shared!.variables ?? []).filter(({ machine }) => machine === id).map((box) => box.id);
    const known = all.filter((variable) => ids.includes(variable.id));
    const others = ids.filter((one) => !known.some((variable) => variable.id === one));
    // A server that got the old value later doesn't make it a new one.
    // One that runs no agents can't get a new value, and nothing there uses the old one.
    const isReplaced = ({ on, sealedFor }: Spread) => on.every(({ since }) => since > at) && sealedFor.every(({ server, since }) => since > at || isClient(server));
    return {
      id, name, ids,
      secrets: known.filter(({ kind }) => kind === "secret").map((variable) => ({ variable, replaced: isReplaced(variable) })),
      gone: others.flatMap((one) => { const heard = names.get(one); return heard?.kind === "secret" ? [heard.name] : []; }).sort(),
      unnamed: others.filter((one) => !names.has(one)).length,
    };
  }).filter(({ secrets, gone, unnamed }) => secrets.length + gone.length + unnamed > 0);
}
