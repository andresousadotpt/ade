import type { AgentWay, MarketAgent, MarketApp, MarketProblem, ToolPlace } from "@ade/client";
import { space } from "./settings-pages.ts";
import type { Entry } from "./tool-entry.ts";
import { commandText, type Tone } from "./tool-words.ts";

// What the app says about the lists of the marketplace. See docs/marketplace.md.

/** The groups of the chosen apps, in their order. */
export const CATEGORIES: readonly (readonly [id: string, name: string])[] = [
  ["coding", "Coding"], ["data", "Data"], ["monitoring", "Monitoring"], ["productivity", "Productivity"],
  ["documents", "Documents"], ["design", "Design"], ["research", "Research"], ["business", "Business"],
];
export const categoryName = (id: string): string => CATEGORIES.find(([one]) => one === id)?.[1] ?? "Other";

/** "linear.app/privacy" */
export function webText(url: string): string {
  const to = URL.parse(url);
  return to ? `${to.host.replace(/^www\./, "")}${to.pathname.replace(/\/$/, "")}` : url;
}

/** Where an app is, without the version of its package: the same app stays the same after an update. */
export function placeKey(place: ToolPlace): string {
  if ("url" in place) return URL.parse(place.url)?.href.replace(/\/$/, "") ?? place.url;
  const args = place.args.map((arg) => arg.replace(/^(@?[^@=\s]+)(?:@|==)\d[^\s]*$/, "$1"));
  return JSON.stringify([place.command, ...args]);
}

/** Which of these places is one of this app. */
export const isSameApp = (app: MarketApp, place: ToolPlace): boolean => {
  const key = placeKey(place);
  return app.ways.some((way) => placeKey(way.place) === key);
};

/**
 * Finds what the lists know about a connected app. A chosen one comes first. Everybody can write the address or the
 * package of somebody else in an entry. So another address only counts at the domain of its publisher, and another
 * package only when nobody else names it.
 */
export function entryFinder(apps: MarketApp[]): (place: ToolPlace) => MarketApp | undefined {
  const all = new Map<string, MarketApp | null>();
  for (const app of apps) {
    if (app.looksLike !== null || app.hidden) continue;
    for (const { place } of app.ways) {
      if (!app.pick && "url" in place && app.elsewhere !== null) continue;
      const key = placeKey(place);
      const before = all.get(key);
      if (before === undefined || (app.pick && !before?.pick)) all.set(key, app);
      else if (!app.pick && !before?.pick && before?.publisher !== app.publisher) all.set(key, null);
    }
  }
  return (place) => all.get(placeKey(place)) ?? undefined;
}

/** What the dialog for connecting needs of it. */
export const entriesOf = (app: MarketApp): Entry[] => app.ways.map(({ place, fields }) => ({
  name: app.name, place,
  fields: fields.map(({ name, about, required, value, before, after }) => ({ name, value: value ?? undefined, before, after, about, optional: !required })),
}));

const lower = (text: string) => text.toLocaleLowerCase();
/** Every word of the search has to be somewhere. */
export function searchMarket<T>(all: T[], query: string, texts: (one: T) => string[]): T[] {
  const words = lower(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return all;
  return all.filter((one) => {
    const text = lower(texts(one).join("\n"));
    return words.every((word) => text.includes(word));
  });
}
export const appTexts = ({ id, name, about, publisher }: MarketApp): string[] => [id, name, about, publisher];

/** What the user has to know before they trust it. */
export function appWarnings({ looksLike, publisher, elsewhere, hidden, pick }: MarketApp): string[] {
  return [
    ...(looksLike === null ? [] : [`Not from ${looksLike}. It has the same name, but ${publisher} made it.`]),
    ...(hidden ? ["Its texts have hidden characters. They are shown by their codes."] : []),
    ...(elsewhere === null || pick ? [] : [`From ${publisher}, and its address is at ${elsewhere}. That is often the host of an app, and it gets everything that an agent sends.`]),
  ];
}
export function agentWarnings({ looksLike, hidden, gone }: MarketAgent): string[] {
  return [
    ...(looksLike === null ? [] : [`This is not ${looksLike}. It only has the same name.`]),
    ...(hidden ? ["Its texts have hidden characters. They are shown by their codes."] : []),
    ...(gone ? ["The registry doesn't have this agent any more. Look why before you go on with it."] : []),
  ];
}

const PROBLEMS: Record<MarketProblem, string> = {
  unreachable: "The registry gives no answer.", busy: "The registry is busy.", strange: "ADE can't read the answer of the registry.", fewer: "The registry sent far less than before, so ADE doesn't use it.",
};
/** How old a list is. `when`: such as "2 h ago". */
export const listWords = ({ readAt, problem }: { readAt: number | null; problem: MarketProblem | null }, when: (at: number) => string): string =>
  `${problem ? `${PROBLEMS[problem]} ` : ""}This is the list ${readAt === null ? "that came with ADE" : `from ${when(readAt)}`}.`;

// Agents

export const NEEDS = { node: "Node.js not found", uv: "uv not found" } as const;
/** "@acme/cli 1.2.3 of npm", or the address of the download. */
export const sourceText = (way: AgentWay): string => (way.kind === "program" ? way.url : `${way.package} ${way.version} of ${way.kind === "npm" ? "npm" : "PyPI"}`);
/** What runs in the end. */
export function wayCommand(way: AgentWay): string {
  if (way.kind === "program") return commandText(way.command, way.args);
  return way.kind === "npm" ? commandText(way.package, way.args) : commandText("uvx", [`${way.package}==${way.version}`, ...way.args]);
}
/** Who compares the download, and with what. */
export function hashText(way: AgentWay, name: string): { words: string; sure: boolean } {
  if (way.kind !== "program") {
    return { sure: true, words: way.kind === "npm" ? "npm compares it with the hash of its own list. It gets other packages that this one needs, and ADE tells it to run no scripts of them." : "uv gets it at the first start, with other packages that it needs, and compares them with the hashes of its own list." };
  }
  if (way.sha256 === null) return { words: `The registry has no hash for ${name}. So ADE can't know whether the download is the right file.`, sure: false };
  return { words: "ADE compares the download with the hash of the registry, and installs nothing else.", sure: true };
}

/** One state for the row of an agent. */
export function agentState(agent: MarketAgent): { words: string; tone: Tone | "running" | "error" } | undefined {
  const { job, failed, installed, ofFile, needs, way, update } = agent;
  if (job) {
    const { stage, done, total } = job;
    const words = {
      waits: "Waits for another one", downloads: total === null ? "Downloading" : `Downloading, ${space(done)} of ${space(total)}`, unpacks: "Unpacking", npm: "npm installs it", removes: "Removing",
    }[stage];
    return { words, tone: "running" };
  }
  if (ofFile) return { words: "From agents.json", tone: "allowed" };
  if (failed) return { words: failed.code === "hash" ? "Wrong hash" : "Did not work", tone: "error" };
  if (installed) return update ? { words: `${agent.version} is available`, tone: "info" } : { words: "Installed", tone: "allowed" };
  if (way === null) return { words: "Not for this system", tone: "info" };
  return needs ? { words: NEEDS[needs], tone: "error" } : undefined;
}
export const hasAgent = ({ installed, ofFile, job }: MarketAgent): boolean => installed !== null || ofFile || (job !== null && job.stage !== "removes");
export const agentNeedsUser = ({ failed, update, installed, gone }: MarketAgent): boolean => failed !== null || (installed !== null && (update || gone));

/**
 * What an open dialog shows: the entry as it was when the user opened it, and what this server did since then.
 * `changed`: an installation would take something else now.
 */
export function openedAgent(seen: MarketAgent, newest: MarketAgent | undefined): { agent: MarketAgent; changed: boolean } {
  if (!newest) return { agent: { ...seen, job: null }, changed: true };
  const { job, failed, installed, ofFile, needs, update } = newest;
  const changed = newest.print !== seen.print;
  // An update is one of the newest entry, which the user has not seen.
  return { agent: { ...seen, job, failed, installed, ofFile, ...(changed ? {} : { needs, update }) }, changed };
}
