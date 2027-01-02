import { Fleet, IndexedDbCache, serverOf, type Endpoint, type KnownServer, type PromptOptions, type PromptResult, type Row, type Server, type SessionView } from "@ade/client";
import { useSyncExternalStore, type ReactNode } from "react";
import { flushSync } from "react-dom";
import { markPainted } from "./bench.ts";
import { ChatList } from "./chat-list.ts";
import { runsHere, subscribeSetup } from "./role.ts";

// What the desktop app and the phone app share: one client, and the chat of the session that is open.

export type Entry = {
  endpoint: (again: boolean) => Promise<Endpoint>;
  /** Another server of the group. */
  other: (machine: string, again: boolean) => Promise<Endpoint>;
  signedOut?: () => void;
  /** Opens the sign-in dialog. A phone has none. */
  signIn?: (agent: string, sessionId: string) => void;
  /** Shows the changes of the session. */
  seeChanges?: () => void;
  /** Opens the page with more agents. */
  addAgent?: () => void;
  /** Only where one can answer there, too. */
  openSession?: (sessionId: string) => void;
  /** Shows a schedule of the server with this key. A phone has no page for them. */
  openSchedule?: (server: string, id: string) => void;
  /** Opens the form with the choices of this session, to save them. */
  saveSetup?: (sessionId: string) => void;
  /** Opens the dialog that makes a pull request of the session. A phone has none. */
  openRequest?: (request: { sessionId: string; proposal?: string }) => void;
  /** The line in the menu of a session about its pull request, and the one above the composer. A phone has none. */
  watchItem?: (sessionId: string, close: () => void) => ReactNode;
  watchStrip?: (sessionId: string) => ReactNode;
  /** The button beside an own message that goes back to it. A phone has none. */
  editFrom?: (view: SessionView, row: Extract<Row, { type: "user" }>) => ReactNode;
  /** The button for the commands of the project of a session. */
  commands?: (sessionId: string) => ReactNode;
  /** Shows a file of the session. The path is relative to its folder. */
  openFile?: (sessionId: string, path: string, line?: number) => void;
  /** The logo of a connected app, by the account on the server of the session. A phone shows none. */
  toolLogo?: (sessionId: string, account: string, name: string) => ReactNode;
  /** The layout for a thumb, and a list that waits with its corrections while a finger scrolls. */
  phone: boolean;
};

/** The app fills this in before it starts the client. */
export const entry: Entry = { endpoint: () => Promise.reject(new Error("not set up")), other: () => Promise.reject(new Error("not set up")), phone: false };

/** The computer that the agents work on. */
const computerName = (): string => (window.ade ? (navigator.userAgent.includes("Mac") ? "This Mac" : "This computer") : location.hostname.split(".")[0]!);

const SERVERS = "ade:servers";
function knownServers(): KnownServer[] {
  try {
    const all: unknown = JSON.parse(localStorage.getItem(SERVERS) ?? "[]");
    return Array.isArray(all) ? all.filter((one: KnownServer) => typeof one?.id === "string" && typeof one.name === "string") : [];
  } catch {
    return [];
  }
}

export const client = new Fleet({
  endpoint: (again) => entry.endpoint(again),
  homeName: computerName(),
  homeRuns: runsHere(),
  phone: !window.ade,
  other: (machine, again) => entry.other(machine, again),
  dropped: (machine) => void window.ade?.leaveServer(machine),
  otherCache: (key) => new IndexedDbCache(`ade-cache-${key}`),
  known: { get: knownServers, set: (servers) => localStorage.setItem(SERVERS, JSON.stringify(servers)) },
  onSignedOut: () => entry.signedOut?.(),
  cache: new IndexedDbCache(),
  visible: () => document.visibilityState === "visible",
  batch(update) {
    // One synchronous React update for the whole frame, then the positions that follow from it.
    flushSync(update);
    list.layout();
    markRows();
  },
});

subscribeSetup(() => client.setHomeRuns(runsHere()));

export const list = new ChatList(
  (view, start, end, runs) => client.need(view, start, end, runs),
  () => client.requestFrame(),
);

/** The session in the chat. */
let shown: string | undefined;
/** It was opened and its rows are not on screen yet. */
let opening = false;
/** Loads of it that were marked as painted. */
let markedLoads = 0;

export function showSession(sessionId: string): void {
  const view = client.open(sessionId);
  shown = sessionId;
  opening = true;
  markedLoads = view.loads;
  list.show(view);
}

/** Call this in each frame that shows the chat, after the rest of the screen was told about its changes. */
export function updateList(changed: { sessionId: string; rows: number[] }): void {
  list.update(changed.sessionId === shown ? changed.rows : []);
}

export function forgetSession(): void {
  shown = undefined;
  list.show(undefined);
  list.update([]);
}

function markRows(): void {
  const { view } = list.range;
  if (!view?.state.loaded || view.id !== shown) return;
  const loadedNow = view.loads !== markedLoads;
  if (!opening && !loadedNow) return;
  // A session that was still in memory counts as cached: the server was not asked.
  const source = loadedNow ? view.source : "cache";
  opening = false;
  markedLoads = view.loads;
  markPainted("ade:rows-painted", { sessionId: view.id, source });
}

/** With `waits`, the agent still works, so the message is not in the chat yet and nothing there moves. */
export function sendPrompt(sessionId: string, text: string, options: PromptOptions = {}, waits = false): Promise<PromptResult> {
  const result = client.prompt(sessionId, text, options);
  if (!waits && client.isSending(sessionId)) {
    list.foldWatched();
    list.scrollToEnd();
  }
  return result;
}

/** After this long away from the window, someone comes back to a session and doesn't read on. */
const AWAY = 60_000;
let hiddenAt = Number.POSITIVE_INFINITY;
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState !== "visible") hiddenAt = Date.now();
  else if (Date.now() - hiddenAt > AWAY) list.cameBack();
});

/** For parts of the screen that don't come from the client. They change with the rest of a frame, so that React draws once. */
export function frameStore(): { subscribe: (listener: () => void) => () => void; changed: () => void } {
  const listeners = new Set<() => void>();
  let news = false;
  client.onFrame(() => {
    if (!news) return;
    news = false;
    for (const listener of listeners) listener();
  });
  return {
    subscribe: (listener) => {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    changed: () => {
      news = true;
      client.requestFrame();
    },
  };
}

// Servers. The id of a session says which one it belongs to. Without one, it is the server of this computer.

const keyIn = (sessionId: string | undefined) => (sessionId === undefined ? "" : serverOf(sessionId));
export const serverByKey = (key: string): Server | undefined => client.servers().find((server) => server.key === key);
/** Changes with the agents of any server. */
let agentsVersion = 0;
client.subscribeAgents(() => void agentsVersion++);
export const useAgentsVersion = (): number => useSyncExternalStore(client.subscribeAgents, () => agentsVersion);
export const useServers = (): Server[] => useSyncExternalStore(client.subscribeServers, client.servers);
/** This computer, also when it is no server. */
export const useSelf = (): Server => useSyncExternalStore(client.subscribeServers, client.self);
/** The server of a session, with its name and its state. */
export const useServer = (sessionId?: string): Server | undefined => useSyncExternalStore(client.subscribeServers, () => serverByKey(keyIn(sessionId)));
/** Undefined for a session that this server does not have. */
export const useSession = (id: string | undefined) => useSyncExternalStore(client.subscribeSessions, () => client.session(id));
export const useConnected = (sessionId?: string): boolean => useSyncExternalStore(client.subscribeConnected, () => client.isConnected(sessionId));

/** The name of an agent on one server, or on any when that one doesn't know it. */
export function agentName(id: string, server = ""): string {
  const all = [server, ...client.servers().map(({ key }) => key)];
  for (const key of all) {
    const agent = client.server(key)?.agents()?.find((agent) => agent.id === id);
    if (agent) return agent.name;
  }
  return id;
}
