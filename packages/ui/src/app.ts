import { AdeClient, IndexedDbCache, type PromptResult } from "@ade/client";
import type { ComponentType } from "react";
import { flushSync } from "react-dom";
import { countRows, markPainted, probe } from "./bench.ts";
import { ChatList } from "./chat-list.ts";

/** A sign-in dialog. The session is the one that waits for it, if there is one. */
export type SignInScreen = { agent: string; sessionId: string | undefined };
export type Screen = {
  signIn: SignInScreen | undefined;
  /** The agent of the last sign-in from the form that succeeded. */
  signedIn: string | undefined;
  sessionId: string | undefined;
  creating: boolean;
  diff: boolean;
  terminals: { id: number; flood: boolean }[];
};
export const MAX_TERMINALS = 4;
const LAST_SESSION = "ade:last-session";

export const client = new AdeClient({
  endpoint: () => window.ade.connection(),
  cache: new IndexedDbCache(),
  visible: () => document.visibilityState === "visible",
  batch(update) {
    // One synchronous React update for the whole frame, then the positions that follow from it.
    flushSync(update);
    list.layout();
    markRows();
  },
});

export const list = new ChatList(
  (view, start, end) => client.need(view, start, end),
  () => client.requestFrame(),
);

// Which screens are open. Changes wait for the next frame, like everything else.

let screen: Screen = { signIn: undefined, signedIn: undefined, sessionId: undefined, creating: false, diff: false, terminals: [] };
let nextScreen = screen;
const screenListeners = new Set<() => void>();
export const getScreen = (): Screen => screen;
export const subscribeScreen = (listener: () => void) => {
  screenListeners.add(listener);
  return () => void screenListeners.delete(listener);
};
function change(part: Partial<Screen>): void {
  nextScreen = { ...nextScreen, ...part };
  client.requestFrame();
}

/** A session was opened and its rows are not on screen yet. */
let opening = false;
/** Loads of the open session that were marked as painted. */
let markedLoads = 0;

export function openSession(sessionId: string): void {
  const view = client.open(sessionId);
  opening = true;
  markedLoads = view.loads;
  list.show(view);
  localStorage.setItem(LAST_SESSION, sessionId);
  change({ sessionId, creating: false });
}

export const newSessionForm = (): void => change({ creating: true });
export const closeNewSession = (): void => change({ creating: false });

function markRows(): void {
  const { view } = list.range;
  if (!view?.state.loaded || view.id !== screen.sessionId) return;
  const loadedNow = view.loads !== markedLoads;
  if (!opening && !loadedNow) return;
  // A session that was still in memory counts as cached: the server was not asked.
  const source = loadedNow ? view.source : "cache";
  opening = false;
  markedLoads = view.loads;
  markPainted("ade:rows-painted", { sessionId: view.id, source });
}

/**
 * Panels are not needed for the first screen, so they load when the page has nothing to do.
 * React's lazy() is no help: it holds a panel back for 300 ms when it appears for the first time.
 */
export const panels: { Diff?: ComponentType; Terminal?: ComponentType<{ id: number; flood: boolean }>; SignIn?: ComponentType<{ agent: string; sessionId: string | undefined }> } = {};
let loading: Promise<void> | undefined;
export function loadPanels(): Promise<void> {
  loading ??= Promise.all([import("./diff.tsx"), import("./terminal.tsx"), import("./sign-in.tsx")]).then(([diff, terminal, signIn]) => {
    panels.Diff = diff.default;
    panels.Terminal = terminal.default;
    panels.SignIn = signIn.default;
  });
  return loading;
}
/** Runs `open` at once when the panels are here, and otherwise as soon as they are. */
function withPanels(open: () => void): void {
  if (panels.Diff) open();
  else void loadPanels().then(open);
}

export const toggleDiff = (): void => withPanels(() => change({ diff: !nextScreen.diff }));

export const openTerminal = (flood = false): void => withPanels(() => addTerminal(flood));
function addTerminal(flood: boolean): void {
  if (nextScreen.terminals.length >= MAX_TERMINALS) return;
  change({ terminals: [...nextScreen.terminals, { id: client.terminals.nextId(), flood }] });
}
export function closeTerminal(id: number): void {
  change({ terminals: nextScreen.terminals.filter((t) => t.id !== id) });
}

export const agentName = (id: string): string => client.agents()?.find((agent) => agent.id === id)?.name ?? id;

/** Only for a click of the user: this starts the agent on the server. */
export const openSignIn = (agent: string, sessionId?: string): void => withPanels(() => {
  if (nextScreen.signIn) return;
  client.signIns.open(agent);
  change({ signIn: { agent, sessionId }, signedIn: undefined });
});
export function closeSignIn(): void {
  const { signIn } = nextScreen;
  if (signIn) client.signIns.close(signIn.agent);
  change({ signIn: undefined });
}
/** The agent can be used. The session where the user asked for it can go on. */
export function finishSignIn(): void {
  const { signIn } = nextScreen;
  if (!signIn) return;
  if (signIn.sessionId === undefined) change({ signedIn: signIn.agent });
  else if (client.retry(signIn.sessionId)) list.scrollToEnd();
  closeSignIn();
}

export function sendPrompt(sessionId: string, text: string): Promise<PromptResult> {
  const result = client.prompt(sessionId, text);
  if (client.isSending(sessionId)) list.scrollToEnd();
  return result;
}

client.onFrame((changed) => {
  const first = client.sessions()[0];
  if (!nextScreen.sessionId && !nextScreen.creating) {
    if (first) openSession(first.id);
    else if (client.connected) newSessionForm();
  }
  if (screen !== nextScreen) {
    screen = nextScreen;
    for (const listener of screenListeners) listener();
  }
  list.update(changed.sessionId === screen.sessionId ? changed.rows : []);
});

export function start(): void {
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") client.wake();
    else void client.save();
  });
  window.addEventListener("pagehide", () => void client.save());
  window.addEventListener("online", () => client.wake());
  // A server that comes back may have another list.
  client.subscribeConnected(() => {
    if (client.isConnected()) void client.loadAgents();
  });
  const last = localStorage.getItem(LAST_SESSION);
  if (last) openSession(last);
  client.start();

  if (!probe) return;
  window.__adeBench = {
    stats: () => ({
      rowsInDom: countRows(),
      maxRowsInDom: Math.max(probe!.maxRowsInDom, countRows()),
      gaps: client.ledger.gaps,
      duplicates: client.ledger.duplicates,
      lastSeq: client.lastSeqs(),
      maxCommitsPerFrame: probe!.maxCommitsPerFrame,
      otherRowRenders: probe!.otherRowRenders,
      connected: client.connected,
      reconnects: client.reconnects,
    }),
    resetStats: () => {
      probe!.reset();
      client.resetCounters();
    },
    scrollToIndex: (index) => list.scrollToIndex(index),
  };
}
