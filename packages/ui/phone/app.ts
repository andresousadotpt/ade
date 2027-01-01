import { SignedOut } from "@ade/client";
import { installBench } from "../src/bench.ts";
import { client, entry, forgetSession, list, showSession, updateList } from "../src/core.ts";
import { forgetAttachments } from "../src/attachments.ts";
import { forgetKept } from "../src/kept.ts";
import { setMetrics } from "../src/metrics.ts";
import { forgetPictures } from "../src/pictures.ts";

// The phone app: connecting, the list, one session, and what happens when the phone sleeps.

export type Screen = {
  step: "starting" | "home-screen" | "code" | "app";
  /** The server does not know this phone any more. */
  removed: boolean;
  sessionId: string | undefined;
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

let screen: Screen = { step: "starting", removed: false, sessionId: undefined, menu: false, offer: false, canInstall: false };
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

const askForCode = (removed: boolean) => change({ step: appleTab && !removed ? "home-screen" : "code", removed, sessionId: undefined, menu: false });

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
  enter(name);
  return undefined;
}

function enter(name: string): void {
  localStorage.setItem(NAME, name);
  change({ step: "app", removed: false, offer: !standalone && !appleTab && localStorage.getItem(NO_OFFER) === null });
  client.restart();
}

let leaving = false;
async function signedOut(): Promise<void> {
  const removed = !leaving;
  forgetKept();
  forgetAttachments();
  forgetPictures();
  forgetSession();
  localStorage.removeItem(NAME);
  history.replaceState(null, "");
  askForCode(removed);
  await client.forget();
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

const sessionIn = (state: unknown): string | undefined => {
  const id = (state as { session?: unknown } | null)?.session;
  return typeof id === "string" ? id : undefined;
};

export function openSession(sessionId: string): void {
  history.pushState({ session: sessionId }, "");
  enterSession(sessionId);
}
export const goBack = (): void => history.back();

function enterSession(sessionId: string | undefined): void {
  if (sessionId !== undefined) showSession(sessionId);
  change({ sessionId, menu: false });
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
  root.classList.toggle("keyboard", tallest - height > KEYBOARD);
  // The sizes in phone.css follow the text size that the user chose on the phone.
  const scale = Number.parseFloat(getComputedStyle(root).fontSize) / 14;
  const widest = WIDEST * 14 * scale - 32;
  setMetrics({
    scale, widest, gutter: 32, tool: 44, option: Math.max(24, 58 - 22 * scale), stacked: true,
    perLine: Math.max(10, Math.floor((Math.min(window.innerWidth - 32, widest) - 54) / (7.4 * scale))),
  });
}
let fitted = { width: 0, height: 0 };

export function start(): void {
  entry.phone = true;
  entry.endpoint = endpoint;
  entry.signedOut = () => void signedOut();
  list.waits = true;
  fit();
  for (const type of ["resize", "scroll"]) visualViewport!.addEventListener(type, fit);

  let hidden: ReturnType<typeof setTimeout> | undefined;
  const active = () => nextScreen.step === "app";
  const wake = () => {
    clearTimeout(hidden);
    // The text size can be another one now.
    fit();
    // Nothing was drawn while it was hidden.
    client.requestFrame();
    if (active()) client.restart();
  };
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") return wake();
    clearTimeout(hidden);
    if (!active()) return;
    void client.save();
    hidden = setTimeout(() => client.stop(), HIDDEN_FOR);
  });
  window.addEventListener("pageshow", (event) => { if (event.persisted) wake(); });
  for (const type of ["online", "offline"]) window.addEventListener(type, () => { if (active() && document.visibilityState === "visible") client.restart(); });
  window.addEventListener("pagehide", () => { if (active()) void client.save(); });
  window.addEventListener("popstate", ({ state }) => { if (active()) enterSession(sessionIn(state)); });
  window.addEventListener("beforeinstallprompt", (event) => {
    event.preventDefault();
    installEvent = event as InstallEvent;
    change({ canInstall: true });
  });
  client.subscribeConnected(() => {
    if (client.isConnected()) void client.loadAgents();
  });
  installBench(client, list);

  if (phoneName()) {
    enterSession(sessionIn(history.state));
    change({ step: "app" });
    client.start();
    return;
  }
  history.replaceState(null, "");
  // The name can be lost while the cookie is still good.
  fetch("/me", { cache: "no-store", signal: AbortSignal.timeout(TIMEOUT) })
    .then(async (response) => (response.ok ? ((await response.json()) as { name: string }).name : undefined))
    .then((name) => (name === undefined ? askForCode(false) : enter(name || "Phone")), () => askForCode(false));
}
