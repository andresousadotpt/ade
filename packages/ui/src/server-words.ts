import type { About, Server, Row, ServerState, Session, Shared, Tailnet } from "@ade/client";
import { showHidden } from "./hidden-characters.ts";
import { age } from "./session-list.ts";
import { space } from "./settings-pages.ts";

// What the app says about a server and its state.

const MINUTE = 60_000;
/** Somebody else chose it. */
export const serverName = (server: Pick<Server, "name"> | undefined): string => showHidden(server?.name ?? "").text;

/** In the place of "Running" or "Needs you" for a session, while its server is away. Undefined while that is still true. */
export function awayStatus(server: Server | undefined, now: number): string | undefined {
  if (!server || server.state === "ready" || server.state === "connecting") return undefined;
  if (server.state === "reconnecting") return "Reconnecting";
  if (server.state === "refused") return "No access";
  return server.lastSeen === null ? "Offline" : `Last seen ${age(server.lastSeen, now) || "now"}`;
}

/** The computers of the group that run no agents. They have a copy of the settings, and maybe variables from before. */
export const clientsOf = (servers: readonly Server[], shared: Shared | undefined): Server[] =>
  (shared?.machines ?? []).filter((machine) => machine.client === true && !servers.some(({ id }) => id === machine.id))
    .map((machine): Server => ({ key: machine.id, id: machine.id, name: machine.name, state: "offline", lastSeen: machine.lastSeen, machine }));
export const isClient = ({ machine }: Server): boolean => machine?.client === true;
export const ONLY_CONTROLS = "It only controls other computers";

/** Why a message can't go to this server now. */
export function awayWords(server: Server | undefined): string {
  if (server?.state === "offline") return `${serverName(server)} is offline`;
  if (server?.state === "refused") return `${serverName(server)} doesn't let this app in`;
  return server?.state === "connecting" ? "Connecting" : "Reconnecting";
}

export const STATES: Record<ServerState, { words: string; tone: "allowed" | "info" | "needs_you" }> = {
  ready: { words: "Ready", tone: "allowed" },
  connecting: { words: "Connecting", tone: "info" },
  reconnecting: { words: "Reconnecting", tone: "needs_you" },
  offline: { words: "Offline", tone: "info" },
  refused: { words: "No access", tone: "needs_you" },
};

/** "under 1 min", "2 min", "3 hours", "4 days". */
export function span(from: number, now: number): string {
  const minutes = Math.max(0, Math.floor((now - from) / MINUTE));
  if (minutes < 1) return "under 1 min";
  if (minutes < 60) return `${minutes} min`;
  const [count, unit] = minutes < 2_880 ? [Math.floor(minutes / 60), "hour"] : [Math.floor(minutes / 1_440), "day"];
  return `${count} ${unit}${count === 1 ? "" : "s"}`;
}
export const seenWords = (lastSeen: number | null, now: number): string => (lastSeen === null ? "Never reached" : now - lastSeen < MINUTE ? "Last seen now" : `Last seen ${span(lastSeen, now)} ago`);

/** How far the copy of the shared settings on a server is, as this computer knows it. */
export function copyWords({ key, machine }: Server): { words: string; tone: "allowed" | "info" | "needs_you" } {
  const missing = key === "" ? 0 : (machine?.missing ?? undefined);
  if (missing === undefined) return { words: "Not known yet", tone: "info" };
  return missing === 0 ? { words: "Up to date", tone: "allowed" } : { words: `${missing} ${missing === 1 ? "change" : "changes"} behind`, tone: "needs_you" };
}
export function behindWords(servers: Server[]): string {
  const behind = servers.filter((server) => copyWords(server).tone === "needs_you").length;
  return behind === 0 ? "" : `${behind} behind`;
}

export type Counts = { running: number; waiting: number };
export function countSessions(sessions: readonly Session[]): Counts {
  const open = sessions.filter(({ settled }) => !settled);
  return { running: open.filter(({ status }) => status === "running").length, waiting: open.filter(({ status, snoozed }) => status === "needs_you" && !snoozed).length };
}
/** "2 running, 1 waiting for you". While the server is away, it is what was true at the end. */
export function countWords({ running, waiting }: Counts, away: boolean): string {
  const was = (count: number, words: string) => count > 0 && `${count} ${away ? (count === 1 ? "was " : "were ") : ""}${words}`;
  return [was(running, "running"), was(waiting, "waiting for you")].filter(Boolean).join(", ") || "Nothing runs";
}

const percent = (part: number) => `${Math.round(Math.min(1, Math.max(0, part)) * 100)}%`;
/** Memory is counted in units of 1,024, as it is sold. */
const GIB = 1_073_741_824;
const gib = (bytes: number) => (bytes / GIB < 9.95 ? (bytes / GIB).toFixed(1) : String(Math.round(bytes / GIB)));
export const memoryWords = ({ memory: { used, total } }: About): string => `${gib(used)} of ${gib(total)} GB`;
export const cpuWords = ({ cpu }: About): string => percent(cpu.used);

/** The second line of a server in a menu. */
export function menuWords({ state, lastSeen }: Server, sessions: readonly Session[], about: About | undefined, now: number): string {
  if (state === "offline") return seenWords(lastSeen, now);
  if (state === "reconnecting") return lastSeen === null ? "Link lost" : `Link lost ${span(lastSeen, now)} ago`;
  if (state === "refused") return "It doesn't let this app in";
  if (state === "connecting") return "";
  const open = sessions.filter(({ settled }) => !settled).length;
  const count = open === 0 ? "No open sessions" : open === 1 ? "1 session" : `${open} sessions`;
  return about ? `${count}, ${gib(Math.max(0, about.memory.total - about.memory.used))} GB memory free` : count;
}

/** What one agent uses, with what it started. */
export const usedWords = (bytes: number): string => `${bytes / GIB < 0.95 ? `${Math.max(1, Math.round(bytes / 1_048_576))} MB` : `${gib(bytes)} GB`} memory`;

const MOST_LETTERS = 90;
/** One line of what an agent sent, with a mark when something is missing. */
function oneLine(text: string): string {
  const [line = "", ...more] = showHidden(text.trim()).text.split(/\r?\n/);
  return line.length > MOST_LETTERS ? `${line.slice(0, MOST_LETTERS).trimEnd()}…` : more.length > 0 ? `${line} …` : line;
}
/** The first of what waits in a session, and how many more there are. */
export function allWants(rows: readonly Row[] | undefined): string | undefined {
  const first = wantWords(rows?.[0]);
  return first !== undefined && rows!.length > 1 ? `${first}, and ${rows!.length - 1} more` : first;
}
/** After the name of an agent: "wants to run pnpm db:migrate". Another server sent it, so nothing is sure to be there. */
export function wantWords(row: Row | undefined): string | undefined {
  if (row?.type === "question") return typeof row.message === "string" && row.message.trim() ? `asks: ${oneLine(row.message)}` : undefined;
  if (row?.type !== "ask" || typeof row.title !== "string") return undefined;
  const { title, detail } = row;
  if (title === "Run a command" && typeof detail === "string" && detail.trim()) return `wants to run ${oneLine(detail)}`;
  if (title.startsWith("Change ")) return `wants to change ${oneLine(title.slice("Change ".length))}`;
  return title.trim() ? `wants your approval: ${oneLine(title)}` : undefined;
}

/** The row of facts on the page of a server. */
export function facts(about: About | undefined, ms: number | undefined, now: number, direct?: boolean): [name: string, value: string][] {
  const later = "…";
  return [
    ["Connection", ms === undefined ? later : pathWords(direct, ms)],
    ["System", about?.system ?? later],
    ["CPU", about ? `${cpuWords(about)} of ${about.cpu.cores} ${about.cpu.cores === 1 ? "core" : "cores"}` : later],
    ["Memory", about ? memoryWords(about) : later],
    ["Disk", about ? `${space(about.disk.free)} free` : later],
    ["ADE server", about ? `${about.version}, up ${span(about.upSince, now)}` : later],
  ];
}

/** Why this is no address for other computers. The server has the same rules. */
export function addressProblem(text: string): string | undefined {
  const [, name = "", port = ""] = /^http:\/\/([A-Za-z0-9.-]{1,253}):([1-9]\d{0,4})$/.exec(text) ?? [];
  return name !== "" && Number(port) <= 65_535 ? undefined : "An address looks like http://mac-mini:41830";
}
const hostOf = (address: string): string => /^http:\/\/([^:/]+)/.exec(address)?.[1]?.toLowerCase() ?? "";
/** Its name or number says it. A short name could be anything. */
export function viaTailscale(address: string | undefined): boolean {
  const host = hostOf(address ?? "");
  const [first, second] = /^\d+(?:\.\d+){3}$/.test(host) ? host.split(".").map(Number) : [];
  return host.endsWith(".ts.net") || (first === 100 && second! >= 64 && second! <= 127);
}
/** The address that is in use. A server says its own ones, and only one of them answered. Undefined when nobody knows which. */
export function usedAddress({ address, machine }: Pick<Server, "address" | "machine">): string | undefined {
  return address ?? (machine?.addresses.length === 1 ? machine.addresses[0] : undefined);
}
/** "hetzner-1, via Tailscale", or the address. The whole one is on the page of the server. */
export function wayWords(server: Pick<Server, "address" | "machine">): string {
  const address = usedAddress(server);
  if (address === undefined || !viaTailscale(address)) return addressWords(address ?? server.machine?.addresses[0]);
  const host = hostOf(address);
  return `${host.endsWith(".ts.net") ? host.slice(0, host.indexOf(".")) : host}, via Tailscale`;
}
/** This computer in the user's own Tailscale network, as Tailscale on this one says. */
export const inTailnet = (address: string | undefined, tailnet: Tailnet | undefined): Tailnet["machines"][number] | undefined =>
  (viaTailscale(address) ? tailnet?.machines.find((one) => one.address.toLowerCase() === hostOf(address!)) : undefined);
/** Whether the way to it has no relay. Undefined when Tailscale doesn't say it. */
export const isDirect = (server: Server, tailnet: Tailnet | undefined): boolean | undefined => inTailnet(usedAddress(server), tailnet)?.direct ?? undefined;
/** As a shell needs it. */
const quoted = (word: string): string => (/^[\w@.:+/%=,-]+$/.test(word) ? word : `'${word}'`);
/** A port of that computer on this one, with the user's own ssh. Undefined when ADE doesn't know where ssh should go. */
export function forwardCommand(server: Server, port: number): string | undefined {
  const own = server.machine?.host?.trim().replace(/^ssh\s+/, "");
  const host = hostOf(usedAddress(server) ?? server.machine?.addresses[0] ?? "");
  // With an address of this computer, something else carries the way there.
  const fits = own ? /^[\w@.:+/%=,~[\] -]+$/.test(own) : host !== "" && !host.startsWith("-") && host !== "localhost" && !host.startsWith("127.");
  return fits ? `ssh -N -L ${port}:127.0.0.1:${port} ${(own || host).split(/\s+/).map(quoted).join(" ")}` : undefined;
}
const msWords = (ms: number): string => (ms < 1 ? "under 1 ms" : `${Math.round(ms)} ms`);
/** "Direct, 38 ms". */
export function pathWords(direct: boolean | undefined, ms: number): string {
  const words = `${direct === undefined ? "" : direct ? "direct, " : "through a relay, "}${msWords(ms)}`;
  return words.charAt(0).toUpperCase() + words.slice(1);
}
export const addressWords = (address: string | undefined): string => (address === undefined ? "No address yet" : showHidden(address.replace(/^http:\/\//, "")).text);

/**
 * The start of its public key. Any computer of the group can change a name, and can add one that begins the same. But
 * nobody has the other half of a key that was made up, so nobody can come in with it.
 */
export const keyWords = (id: string): string => id.slice(0, 16).replace(/(.{4})(?=.)/g, "$1 ");

/** `at` is the port in its address. What the user can run to let the other computers of a Tailscale network reach this one. */
export const carryCommand = (port: number, at = port): string => `tailscale serve --bg --tcp=${at} tcp://127.0.0.1:${port}`;

/** "12:05" until this moment, or undefined when it is over. */
export function timeLeft(until: number, now: number): string | undefined {
  const seconds = Math.ceil((until - now) / 1_000);
  return seconds > 0 ? `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}` : undefined;
}
