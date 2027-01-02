import { NotLetIn, SignedOut } from "@ade/client";
import { installBench } from "../src/bench.ts";
import { client, entry, forgetSession, list, showSession, updateList } from "../src/core.ts";
import { forgetAttachments } from "../src/attachments.ts";
import { forgetForm } from "../src/drafts.ts";
import { forgetKept } from "../src/kept.ts";
import { forgetColours } from "../src/project-colours.ts";
import { setMetrics } from "../src/metrics.ts";
import { forgetPictures } from "../src/pictures.ts";
import { forgetDismissed } from "../src/use-problems.ts";
import { closeAll, forgetPush, mayOffer, renewPush } from "./notifications.ts";
import { startWorker, whileHidden, whileVisible } from "./worker.ts";

// The phone app: connecting, the list, one session, and what happens when the phone sleeps.

export type Screen = {
  step: "starting" | "home-screen" | "code" | "notify" | "app";
  /** The server does not know this phone any more. */
  removed: boolean;
  sessionId: string | undefined;
  /** The changes of that session lie over its chat. */
  changes: boolean;
  /** The form for a new session lies over the list. */
  creating: boolean;
  menu: boolean;
  /** Offer to add ADE to the Home Screen. */
  offer: boolean;
  /** The browser can do that with one button. */
  canInstall: boolean;
};

/** The name of this phone. It also says that this phone was connected, so that saved rows can show at once. */
const NAME = "ade:phone";
const NO_OFFER = "ade:no-offer";
const TIMEOUT = 8_000;
/** A page that stays hidden for this long gives its connection back. */
const HIDDEN_FOR = 30_000;
const KEYBOARD = 120;
/** --widest in phone.css, in rem. */
const WIDEST = 42;

/** The first part of the computer's Tailscale name. */
export const computer = location.hostname.split(".")[0]!;
export const unreachable = `Can't reach ${computer}. Tailscale may be off.`;
export const phoneName = (): string => localStorage.getItem(NAME) ?? "";

const standalone = matchMedia("(display-mode: standalone)").matches || (navigator as { standalone?: boolean }).standalone === true;
/** Only iPhones and iPads have this property. */
const appleTab = (navigator as { standalone?: boolean }).standalone === false;

// Screens. Changes wait for the next frame, like everything else.

let screen: Screen = { step: "starting", removed: false, sessionId: undefined, changes: false, creating: false, menu: false, offer: false, canInstall: false };
let nextScreen = screen;
const listeners = new Set<() => void>();
export const getScreen = (): Screen => screen;
export const subscribeScreen = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
export function change(part: Partial<Screen>): void {
  nextScreen = { ...nextScreen, ...part };
  client.requestFrame();
}

client.onFrame((changed) => {
  if (screen !== nextScreen) {
    screen = nextScreen;
    for (const listener of listeners) listener();
  }
  if (screen.sessionId !== undefined) updateList(changed);
});

// Connecting

/** Without `again`, this asks nothing, so that the connection starts at once. */
async function endpoint(again: boolean) {
  if (again) {
    // A page can't see why a WebSocket was refused.
    const { status } = await fetch("/me", { cache: "no-store", signal: AbortSignal.timeout(TIMEOUT) });
    if (status === 401) throw new SignedOut();
    if (status !== 200) throw new Error("not now");
  }
  return { url: location.origin };
}

/** The way to another server of the group, which goes through this one. */
async function other(machine: string, again: boolean) {
  const url = `${location.origin}/far/${encodeURIComponent(machine)}`;
  if (again) {
    const { status } = await fetch(`${url}?again=true`, { cache: "no-store", signal: AbortSignal.timeout(TIMEOUT) });
    if (status === 403 || status === 404) throw new NotLetIn();
    if (status !== 200) throw new Error("not now");
  }
  return { url };
}

const askForCode = (removed: boolean) => change({ step: appleTab && !removed ? "home-screen" : "code", removed, sessionId: undefined, changes: false, creating: false, menu: false });

/** Gives words for the user when it did not work. */
export async function connect(code: string, name: string): Promise<string | undefined> {
  let response: Response;
  try {
    response = await fetch("/pair", {
      method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ code, name }), signal: AbortSignal.timeout(TIMEOUT),
    });
  } catch {
    return unreachable;
  }
  if (!response.ok) {
    const { error } = (await response.json().catch(() => ({}))) as { error?: string };
    return typeof error === "string" && error !== "" ? error : "That didn't work. Try again, or make a new code on your computer";
  }
  welcome(name);
  return undefined;
}

function welcome(name: string): void {
  localStorage.setItem(NAME, name);
  change({ step: mayOffer() ? "notify" : "app", removed: false, offer: !standalone && !appleTab && localStorage.getItem(NO_OFFER) === null });
  client.restart();
}

let leaving = false;
async function signedOut(): Promise<void> {
  const removed = !leaving;
  awaited = undefined;
  forgetKept();
  forgetAttachments();
  forgetPictures();
  forgetDismissed();
  forgetForm();
  forgetSession();
  void forgetPush();
  localStorage.removeItem(NAME);
  history.replaceState(null, "");
  askForCode(removed);
  await client.forget();
  // The list can have asked for one until now.
  forgetColours();
}

/** Gives words for the user when it did not work. Then nothing was changed. */
export async function disconnect(): Promise<string | undefined> {
  leaving = true;
  try {
    const { ok, status } = await fetch("/leave", { method: "POST", signal: AbortSignal.timeout(TIMEOUT) });
    if (!ok && status !== 401) throw new Error();
    await signedOut();
    return undefined;
  } catch {
    return `${unreachable} This phone is still connected. You can also remove it on the computer.`;
  } finally {
    leaving = false;
  }
}

// Moving between the list and a session. The system's back gesture works, because each session is a step in the history.

type Place = { session?: string; changes?: boolean; creating?: boolean };
const placeIn = (state: unknown): Place => {
  const { session, changes, creating } = (state ?? {}) as Record<keyof Place, unknown>;
  return typeof session === "string" ? { session, changes: changes === true } : { creating: creating === true };
};

const go = (place: Place): void => {
  history.pushState(place, "");
  enter(place);
};
export const openSession = (session: string): void => go({ session });
export const openChanges = (): void => { if (nextScreen.sessionId !== undefined && !nextScreen.changes) go({ session: nextScreen.sessionId, changes: true }); };
export const openForm = (): void => go({ creating: true });
export const goBack = (): void => history.back();
/** Back from the new session leads to the list, and not to the form. */
export function started(session: string): void {
  history.replaceState({ session } satisfies Place, "");
  enter({ session });
}

function enter({ session, changes = false, creating = false }: Place): void {
  // The user went somewhere else meanwhile.
  awaited = undefined;
  if (session !== undefined && session !== nextScreen.sessionId) showSession(session);
  change({ sessionId: session, changes, creating, menu: false });
}

/** A session that a notification is about, and that is not in the list yet. */
let awaited: { session: string; until: number } | undefined;
/** From a notification, or from any link. So it opens only what is in the list, maybe a moment later. */
function openFromOutside(session: string): void {
  if (nextScreen.step !== "app" || session === nextScreen.sessionId) return;
  awaited = { session, until: Date.now() + 30_000 };
  openAwaited();
}
function openAwaited(): void {
  if (awaited && Date.now() > awaited.until) awaited = undefined;
  if (awaited && client.sessions().some(({ id }) => id === awaited!.session)) openSession(awaited.session);
}
function decoded(text: string): string | undefined {
  try {
    return decodeURIComponent(text);
  } catch {
    return undefined;
  }
}

// The Home Screen

type InstallEvent = Event & { prompt: () => Promise<unknown> };
let installEvent: InstallEvent | undefined;
export function install(): void {
  void installEvent?.prompt();
  installEvent = undefined;
  closeOffer();
  change({ canInstall: false });
}
export function closeOffer(): void {
  localStorage.setItem(NO_OFFER, "1");
  change({ offer: false });
}

// The page

/** The part of the page that the keyboard leaves free. iPhones move the page instead of making it smaller. */
function fit(): void {
  const { height, offsetTop } = visualViewport!;
  const root = document.documentElement;
  const tallest = window.innerWidth === fitted.width ? Math.max(fitted.height, height) : height;
  fitted = { width: window.innerWidth, height: tallest };
  root.style.setProperty("--height", `${height}px`);
  root.style.setProperty("--top", `${offsetTop}px`);
  // Another app can take half of the screen, too. Only a field has a keyboard.
  root.classList.toggle("keyboard", tallest - height > KEYBOARD && document.activeElement?.matches("input, textarea") === true);
  // The sizes in phone.css follow the text size that the user chose on the phone.
  const scale = Number.parseFloat(getComputedStyle(root).fontSize) / 14;
  const widest = WIDEST * 14 * scale - 32;
  setMetrics({
    scale, widest, gutter: 32, tool: 44, pageHead: 48, apart: true,
    perLine: Math.max(10, Math.floor((Math.min(window.innerWidth - 32, widest) - 54) / (7.4 * scale))),
  });
}
let fitted = { width: 0, height: 0 };

export function start(): void {
  entry.phone = true;
  entry.endpoint = endpoint;
  entry.other = other;
  entry.seeChanges = openChanges;
  entry.openSession = openSession;
  entry.signedOut = () => void signedOut();
  list.waits = true;
  fit();
  for (const type of ["resize", "scroll"]) visualViewport!.addEventListener(type, fit);
  for (const type of ["focusin", "focusout"]) document.addEventListener(type, () => requestAnimationFrame(fit));

  let hidden: ReturnType<typeof setTimeout> | undefined;
  const active = () => nextScreen.step === "app" || nextScreen.step === "notify";
  const wake = () => {
    clearTimeout(hidden);
    // The text size can be another one now.
    fit();
    whileVisible();
    // What they say is on the screen now.
    closeAll();
    client.home.watch(true);
    // Nothing was drawn while it was hidden.
    client.requestFrame();
    if (active()) client.restart();
  };
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") return wake();
    clearTimeout(hidden);
    client.home.watch(false);
    if (!active()) return;
    void client.save();
    hidden = setTimeout(() => {
      client.stop();
      whileHidden();
    }, HIDDEN_FOR);
  });
  window.addEventListener("pageshow", (event) => { if (event.persisted) wake(); });
  for (const type of ["online", "offline"]) window.addEventListener(type, () => { if (active() && document.visibilityState === "visible") client.restart(); });
  window.addEventListener("pagehide", () => { if (active()) void client.save(); });
  window.addEventListener("popstate", ({ state }) => { if (active()) enter(placeIn(state)); });
  window.addEventListener("beforeinstallprompt", (event) => {
    event.preventDefault();
    installEvent = event as InstallEvent;
    change({ canInstall: true });
  });
  installBench(client, list);
  client.home.watch(document.visibilityState === "visible");
  startWorker(openFromOutside);
  client.subscribeConnected(renewPush);
  client.subscribeSessions(openAwaited);
  // From a notification, while the app was closed.
  const hash = /^#open=(.+)$/.exec(location.hash)?.[1];
  const wanted = hash && decoded(hash);
  if (hash !== undefined) history.replaceState(null, "", "/");

  if (phoneName()) {
    enter(placeIn(history.state));
    change({ step: "app" });
    if (wanted) openFromOutside(wanted);
    client.start();
    return;
  }
  history.replaceState(null, "");
  // The name can be lost while the cookie is still good.
  fetch("/me", { cache: "no-store", signal: AbortSignal.timeout(TIMEOUT) })
    .then(async (response) => (response.ok ? ((await response.json()) as { name: string }).name : undefined))
    .then((name) => (name === undefined ? askForCode(false) : welcome(name || "Phone")), () => askForCode(false));
}
