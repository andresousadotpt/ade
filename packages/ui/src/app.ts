import type { ComponentType } from "react";
import { installBench } from "./bench.ts";
import { client, entry, list, showSession, updateList } from "./core.ts";
import { commandFor } from "./keys.ts";
import { setMetrics } from "./metrics.ts";
import { nextWaiting } from "./session-list.ts";
import { rememberTool, toolOf, type Tool } from "./tools.ts";

// The desktop app: its screens, and when they open.

entry.endpoint = () => window.ade!.connection();
entry.signIn = (agent, sessionId) => openSignIn(agent, sessionId);

/** A sign-in dialog. The session is the one that waits for it, if there is one. */
export type SignInScreen = { agent: string; sessionId: string | undefined };
export type Screen = {
  signIn: SignInScreen | undefined;
  /** The agent of the last sign-in from the form that succeeded. */
  signedIn: string | undefined;
  sessionId: string | undefined;
  creating: boolean;
  /** The list of sessions is on screen. */
  list: boolean;
  /** What is open beside the chat of this session. */
  tool: Tool | undefined;
  phones: boolean;
  /** Of all sessions. Those of other sessions are hidden and keep running. */
  terminals: Shell[];
  /** The terminal in front, by session. */
  front: Record<string, number>;
};
export type Shell = { id: number; sessionId: string; flood: boolean };
/** For each session, and for the connection. */
const MAX_TERMINALS = { session: 4, all: 16 };
const LAST_SESSION = "ade:last-session";

// Which screens are open. Changes wait for the next frame, like everything else.

let screen: Screen = { signIn: undefined, signedIn: undefined, sessionId: undefined, creating: false, list: true, tool: undefined, phones: false, terminals: [], front: {} };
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

export function openSession(sessionId: string): void {
  showSession(sessionId);
  localStorage.setItem(LAST_SESSION, sessionId);
  const tool = isNarrow() && nextScreen.list ? undefined : toolOf(sessionId);
  change({ sessionId, creating: false, tool });
  // Nothing waits for the panel. It appears when it is here.
  if (tool) withPanels(() => change({}));
}

/** The program's keys. They do nothing while a dialog is open. */
function keyDown(event: KeyboardEvent): void {
  if (event.isComposing || event.repeat || document.querySelector("dialog[open]")) return;
  const typing = (event.target as Element | null)?.closest?.("input, textarea, select, [contenteditable], .pty") != null;
  const command = commandFor(event, isMac, typing);
  if (!command) return;
  event.preventDefault();
  if (command === "new") return newSessionForm();
  if (command === "next") {
    const next = nextWaiting(client.sessions(), nextScreen.creating ? undefined : nextScreen.sessionId);
    if (next !== undefined) openSession(next);
    return;
  }
  toggleTool(command);
}

export const isMac = navigator.userAgent.includes("Mac");
export const computer = isMac ? "This Mac" : "This computer";

/** A small window has no room for the list, the chat and a tool together. */
const isNarrow = () => innerWidth < 1_000;
/** The list went away for a tool, so it comes back after it. */
let madeRoom = false;

/** From the form, this goes back to the chat. */
export function toggleList(): void {
  if (nextScreen.creating && nextScreen.sessionId !== undefined) change({ creating: false, list: true });
  else if (nextScreen.list) change({ list: false });
  else change({ list: true, tool: isNarrow() ? undefined : nextScreen.tool });
  madeRoom = false;
}

export const newSessionForm = (): void => change({ creating: true });
export const closeNewSession = (): void => change({ creating: false });

/**
 * Panels are not needed for the first screen, so they load when the page has nothing to do.
 * React's lazy() is no help: it holds a panel back for 300 ms when it appears for the first time.
 */
export const panels: { Diff?: ComponentType<{ sessionId: string }>; Terminals?: ComponentType<{ sessionId: string | undefined; shown: boolean }>; SignIn?: ComponentType<{ agent: string; sessionId: string | undefined }>; Phones?: ComponentType } = {};
let loading: Promise<void> | undefined;
export function loadPanels(): Promise<void> {
  loading ??= Promise.all([import("./diff.tsx"), import("./terminals.tsx"), import("./sign-in.tsx"), import("./phones.tsx")]).then(([diff, terminals, signIn, phones]) => {
    panels.Diff = diff.default;
    panels.Terminals = terminals.default;
    panels.SignIn = signIn.default;
    panels.Phones = phones.default;
  });
  return loading;
}
/** Runs `open` at once when the panels are here, and otherwise as soon as they are. */
function withPanels(open: () => void): void {
  if (panels.Diff) open();
  else void loadPanels().then(open);
}

function showTool(tool: Tool | undefined): void {
  const { sessionId } = nextScreen;
  if (sessionId === undefined || nextScreen.creating) return;
  rememberTool(sessionId, tool);
  if (tool && nextScreen.list && isNarrow()) madeRoom = true;
  else if (!tool && madeRoom) madeRoom = false;
  else return change({ tool });
  change({ tool, list: !madeRoom });
}
/** A click on the open tool closes it. An empty terminal panel would be no use, so it starts with a shell. */
export const toggleTool = (tool: Tool): void => withPanels(() => {
  const open = nextScreen.tool !== tool;
  showTool(open ? tool : undefined);
  if (open && tool === "terminal" && !nextScreen.terminals.some((t) => t.sessionId === nextScreen.sessionId)) addTerminal(false);
});

export const openPhones = (): void => withPanels(() => change({ phones: true }));
export const closePhones = (): void => change({ phones: false });

/** For the speed test: a terminal that prints without end. */
export const openFlood = (): void => withPanels(() => {
  showTool("terminal");
  addTerminal(true);
});
export const isFull = ({ terminals, sessionId }: Screen): boolean =>
  terminals.length >= MAX_TERMINALS.all || terminals.filter((t) => t.sessionId === sessionId).length >= MAX_TERMINALS.session;

export function addTerminal(flood: boolean): void {
  const { sessionId, terminals, front } = nextScreen;
  if (sessionId === undefined || isFull(nextScreen)) return;
  const id = client.terminals.nextId();
  change({ terminals: [...terminals, { id, sessionId, flood }], front: { ...front, [sessionId]: id } });
}
export const pickTerminal = (sessionId: string, id: number): void => change({ front: { ...nextScreen.front, [sessionId]: id } });
export function closeTerminal({ id, sessionId }: Shell): void {
  const terminals = nextScreen.terminals.filter((t) => t.id !== id);
  const left = terminals.filter((t) => t.sessionId === sessionId);
  const { [sessionId]: front, ...others } = nextScreen.front;
  if (left.length === 0) {
    change({ terminals, front: others });
    showTool(undefined);
  } else change({ terminals, front: front === id ? { ...others, [sessionId]: left.at(-1)!.id } : nextScreen.front });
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
  updateList(changed);
});

/** A scroll bar beside the chat takes part of the space at its right, so that the chat and the composer stay in line. */
function measureScrollBar(): void {
  const box = document.createElement("div");
  box.style.cssText = "position:absolute;visibility:hidden;width:100px;overflow-y:scroll";
  document.body.append(box);
  const bar = box.offsetWidth - box.clientWidth;
  box.remove();
  document.documentElement.style.setProperty("--bar", `${bar}px`);
  setMetrics({ gutter: 48 - bar });
}

export function start(): void {
  measureScrollBar();
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") client.wake();
    else void client.save();
  });
  window.addEventListener("keydown", keyDown);
  window.addEventListener("pagehide", () => void client.save());
  window.addEventListener("online", () => client.wake());
  // A server that comes back may have another list.
  client.subscribeConnected(() => {
    if (client.isConnected()) void client.loadAgents();
  });
  const last = localStorage.getItem(LAST_SESSION);
  if (last) openSession(last);
  client.start();
  installBench(client, list);
}
