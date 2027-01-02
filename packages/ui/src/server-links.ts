import type { Access, AllowedCommand, Level, LinkProject, Links, Server, WaitingAccess } from "@ade/client";
import { showHidden } from "./hidden-characters.ts";
import { list } from "./variables.ts";

// What agents of one server may do on another one, and where the map draws it. `docs/links.md` is the contract.

export const RULES: { level: Level; name: string; short: string; about: string }[] = [
  { level: "read", name: "Read only", short: "Read only", about: "Read projects and sessions. Can't start or change anything." },
  { level: "ask", name: "Ask before acting", short: "Asks you first", about: "You approve commands and file changes." },
  { level: "edit", name: "Edit files without asking", short: "Edits files", about: "Commands still need your approval." },
  { level: "auto", name: "Automatic", short: "Automatic", about: "You approve each new command once. The same one then runs again without asking." },
  { level: "full", name: "Full access", short: "Full access", about: "Commands and edits run without asking you." },
];
const ORDER: readonly string[] = ["none", ...RULES.map(({ level }) => level)];
export const ruleName = (level: Level): string => RULES.find((rule) => rule.level === level)?.name ?? "Nothing";
export const ruleShort = (level: Level): string => RULES.find((rule) => rule.level === level)?.short ?? "Nothing";
export const NOTHING: Access = { level: "none", projects: null };

const isProject = (one: unknown): one is LinkProject => typeof one === "object" && one !== null && typeof (one as LinkProject).id === "string" && typeof (one as LinkProject).name === "string";
/** As the server that is opened up reads it: what is not understood gives nothing. */
export function readAccess(content: unknown): Access {
  const { level, projects } = (content ?? {}) as Partial<Access>;
  if (typeof level !== "string" || !ORDER.includes(level) || level === "none") return NOTHING;
  if (projects === null) return { level, projects };
  return Array.isArray(projects) && projects.length > 0 && projects.every(isProject) ? { level, projects } : NOTHING;
}

/** Whether the first one allows more than the second one. */
export function isMore(a: Access, b: Access): boolean {
  if (a.level === "none") return false;
  const projects = b.projects === null || (a.projects !== null && a.projects.every(({ id }) => b.projects!.some((other) => other.id === id)));
  return ORDER.indexOf(a.level) > ORDER.indexOf(b.level) || !projects;
}
export const isSame = (a: Access, b: Access): boolean => !isMore(a, b) && !isMore(b, a);

/** All of them by name: nobody can say yes to a number. */
export function projectWords({ projects }: Pick<Access, "projects">): string {
  if (projects === null) return "All projects";
  const names = projects.map(({ name }) => showHidden(name).text);
  return `${list(names)} only`;
}

/** What the agents could do after a yes, in one sentence. */
export function couldWords({ level, projects }: Access, from: string, to: string): string {
  const end = projects === null ? "" : ", in these projects";
  switch (level) {
    case "none": return `Agents on ${from} could do nothing on ${to}.`;
    case "read": return `Agents on ${from} could read projects and sessions on ${to}${end}.`;
    case "ask": return `Agents on ${from} could work on ${to}${end}. You approve commands and file changes.`;
    case "edit": return `Agents on ${from} could change files on ${to} without asking you${end}.`;
    case "auto": return `Agents on ${from} could run a command on ${to} again without asking you, after one yes${end}. That is as good as a login there.`;
    case "full": return `Agents on ${from} could run commands on ${to} without asking you${end}. That is as good as a login there.`;
  }
}

/** What a server says about the links that lead to it. */
export type LinkLook = { links: Links; waiting: WaitingAccess[] };
export type MapLink = {
  /** Both are ids of computers. */
  from: string;
  to: string;
  /** What counts, as far as this app knows. */
  access: Access;
  /** More waits for a yes on the server that is opened up. */
  wants?: WaitingAccess;
  /** The server itself said so. Otherwise it is what the group has written down. */
  sure: boolean;
  lastUsed: number | null;
  commands: AllowedCommand[];
};

/** All links between these servers. A server that answers knows best what leads to it. */
export function linksOf(servers: readonly Pick<Server, "id">[], items: readonly { item: string; content: unknown }[] | undefined, looks: ReadonlyMap<string, LinkLook>): MapLink[] {
  const ids = new Set(servers.map(({ id }) => id));
  const links: MapLink[] = [];
  /** By both servers: what the group has written down. */
  const written = new Map<string, Access>();
  for (const { item, content } of items ?? []) {
    const [, to, from] = /^access\/([^/]+)\/([^/]+)$/.exec(item) ?? [];
    if (to && from) written.set(linkKey({ from, to }), readAccess(content));
  }
  // The news of a server can be faster than the copy of the settings on this one.
  for (const [to, { links, waiting }] of looks) for (const { from } of [...links.links, ...waiting]) if (!written.has(linkKey({ from, to }))) written.set(linkKey({ from, to }), NOTHING);
  for (const [key, content] of written) {
    const [from, to] = key.split(" ") as [string, string];
    if (to === from || !ids.has(to) || !ids.has(from)) continue;
    const look = looks.get(to);
    const own = look?.links.links.find((link) => link.from === from);
    const access = look ? (own ? { level: own.level, projects: own.projects } : NOTHING) : content;
    const wants = look?.waiting.find((waiting) => waiting.from === from);
    if (access.level === "none" && !wants) continue;
    links.push({ from, to, access, ...(wants ? { wants } : {}), sure: look !== undefined, lastUsed: own?.lastUsed ?? null, commands: own?.commands ?? [] });
  }
  return links.sort((a, b) => a.from.localeCompare(b.from) || a.to.localeCompare(b.to));
}
export const linkKey = ({ from, to }: Pick<MapLink, "from" | "to">): string => `${from} ${to}`;
/** On the line, and in the list. */
export const linkWords = ({ access, wants }: Pick<MapLink, "access" | "wants">): string => (wants && access.level === "none" ? "Waits for a yes" : ruleShort(access.level));
export const countLinks = (count: number): string => (count === 0 ? "" : count === 1 ? "1 link" : `${count} links`);

// The map

export const CARD = { x: 408, width: 232, height: 92, pitch: 160, top: 36 };
export const APP = { x: 24, width: 156, height: 60 };
const LABEL = { first: 74, lane: 116, half: 54 };
type Point = { x: number; y: number };
export const middle = (row: number): number => CARD.top + row * CARD.pitch + CARD.height / 2;
export type Arc = { path: string; label: Point };

/** The place of a curve at `t`, from 0 to 1. */
const at = (t: number, [a, b, c, d]: readonly [Point, Point, Point, Point]): Point => {
  const part = (pick: (p: Point) => number) => (1 - t) ** 3 * pick(a) + 3 * (1 - t) ** 2 * t * pick(b) + 3 * (1 - t) * t ** 2 * pick(c) + t ** 3 * pick(d);
  return { x: part((p) => p.x), y: part((p) => p.y) };
};
const curve = ([a, b, c, d]: readonly [Point, Point, Point, Point]) => `M${a.x} ${a.y}C${b.x} ${b.y} ${c.x} ${c.y} ${d.x} ${d.y}`;

/** From the app to the server in this row of `count`. */
export function wayArc(row: number, count: number): Arc {
  const from = { x: APP.x + APP.width, y: appMiddle(count) };
  const to = { x: CARD.x, y: middle(row) };
  const points = [from, { x: from.x + 120, y: from.y }, { x: to.x - 120, y: to.y }, to] as const;
  return { path: curve(points), label: at(0.6, points) };
}
export const appMiddle = (count: number): number => (middle(0) + middle(Math.max(1, count) - 1)) / 2;

/** Lines that share a part of the way get lanes of their own, so that no name covers another one. */
export function linkArcs(links: readonly { from: number; to: number }[]): { arcs: Arc[]; width: number } {
  const lanes: [number, number][][] = [];
  const order = links.map((_, i) => i).sort((a, b) => Math.abs(links[a]!.from - links[a]!.to) - Math.abs(links[b]!.from - links[b]!.to) || a - b);
  const laneOf = new Map<number, number>();
  for (const i of order) {
    const [low, high] = [Math.min(links[i]!.from, links[i]!.to), Math.max(links[i]!.from, links[i]!.to)];
    let lane = lanes.findIndex((taken) => taken.every(([a, b]) => high <= a || low >= b));
    if (lane < 0) lane = lanes.push([]) - 1;
    lanes[lane]!.push([low, high]);
    laneOf.set(i, lane);
  }
  const right = CARD.x + CARD.width;
  const arcs = links.map(({ from, to }, i) => {
    const lane = laneOf.get(i)!;
    const off = Math.min(40, 20 + lane * 8) * (to > from ? 1 : -1);
    const out = (LABEL.first + lane * LABEL.lane) / 0.75;
    const a = { x: right, y: middle(from) + off };
    const d = { x: right + 4, y: middle(to) - off };
    const points = [a, { x: right + out, y: a.y }, { x: right + out, y: d.y }, d] as const;
    return { path: curve(points), label: at(0.5, points) };
  });
  return { arcs, width: right + LABEL.first + Math.max(1, lanes.length) * LABEL.lane - LABEL.lane + LABEL.half + 8 };
}
export const mapHeight = (count: number): number => CARD.top * 2 + (Math.max(1, count) - 1) * CARD.pitch + CARD.height;
/** The row of the card at this place of the map. */
export function rowAt({ x, y }: Point, count: number): number | undefined {
  const row = Math.floor((y - CARD.top) / CARD.pitch);
  const inside = x >= CARD.x && x <= CARD.x + CARD.width + 16 && row >= 0 && row < count && y <= CARD.top + row * CARD.pitch + CARD.height;
  return inside ? row : undefined;
}
