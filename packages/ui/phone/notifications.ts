import { client } from "../src/core.ts";
import { whenReady } from "./worker.ts";

// Notifications of this phone. The server sends them, and `sw.js` shows them.

/**
 * `no`: this browser has none. `home-screen`: an iPhone has them only in the app on the Home Screen. `blocked`: the user
 * said no to the browser, and only the browser can change that.
 */
export type Notices = "no" | "home-screen" | "blocked" | "off" | "on";

/** The user wants them on this phone. */
const WANTED = "ade:notices";
/** The user saw the question once. */
const ASKED = "ade:notices-asked";

const appleTab = (navigator as { standalone?: boolean }).standalone === false;
const isPossible = () => "serviceWorker" in navigator && "PushManager" in window && "Notification" in window;

export function notices(): Notices {
  if (!isPossible()) return appleTab ? "home-screen" : "no";
  if (Notification.permission === "denied") return "blocked";
  return Notification.permission === "granted" && localStorage.getItem(WANTED) === "1" ? "on" : "off";
}

/** Ask after the first code, and only then. */
export const mayOffer = (): boolean => notices() === "off" && localStorage.getItem(ASKED) === null;
export const offered = (): void => localStorage.setItem(ASKED, "1");

const bytes = (text: string): Uint8Array<ArrayBuffer> => Uint8Array.from(atob(text.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));
const same = (a: ArrayBuffer | null, b: Uint8Array): boolean => a !== null && a.byteLength === b.byteLength && new Uint8Array(a).every((one, i) => one === b[i]);

/** Gives the server the address of this browser. */
async function subscribe(): Promise<void> {
  const [{ key, on }, worker] = await Promise.all([client.home.push(), whenReady()]);
  if (!worker) throw new Error("This browser has no notifications");
  const wanted = bytes(key);
  let now = await worker.pushManager.getSubscription();
  // It was made for another key of the server, so nothing would arrive.
  if (now && !same(now.options.applicationServerKey, wanted)) {
    await now.unsubscribe();
    now = null;
  }
  const was = now?.endpoint;
  now ??= await worker.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: wanted });
  if (!on || now.endpoint !== was) await client.home.setPush(now.toJSON());
}

/** Gives words for the user when it did not work. It must come from a touch, or the browser doesn't ask. */
export async function turnOn(): Promise<string | undefined> {
  try {
    const answer = await Notification.requestPermission();
    if (answer !== "granted") return answer === "denied" ? "Your browser blocks notifications of ADE. You can change that in its settings" : "Notifications stay off";
    await subscribe();
    localStorage.setItem(WANTED, "1");
    return undefined;
  } catch (error) {
    console.warn("notifications", error);
    return "That didn't work. Check your connection, and try again";
  }
}

export async function turnOff(): Promise<string | undefined> {
  try {
    // First the server, which then deletes the address.
    await client.home.removePush();
    await forgetPush();
    return undefined;
  } catch {
    return "That didn't work. Check your connection, and try again";
  }
}

/** The server doesn't know this phone any more, or the user wants none. */
export async function forgetPush(): Promise<void> {
  if (localStorage.getItem(WANTED) === null) return;
  localStorage.removeItem(WANTED);
  closeAll();
  const worker = await whenReady();
  await (await worker?.pushManager.getSubscription())?.unsubscribe();
}

/** Takes the notifications of ADE off the screen. */
export function closeAll(): void {
  void whenReady().then(async (worker) => {
    for (const one of (await worker?.getNotifications()) ?? []) one.close();
  }).catch(() => {});
}

let renewed = false;
/** Once after each start: a browser can have changed the address, and the server can have a new key. */
export function renewPush(): void {
  if (renewed || !client.home.connected || notices() !== "on") return;
  renewed = true;
  subscribe().catch((error: unknown) => console.warn("notifications", error));
}
