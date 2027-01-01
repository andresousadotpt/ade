import { hasAttachments } from "../src/attachments.ts";
import { hasUnsent } from "../src/kept.ts";
import { newSession } from "../src/drafts.ts";

// The service worker: the saved files of the app, and its notifications. `sw.js` is the other side.

const worker = (): ServiceWorkerContainer | undefined => navigator.serviceWorker as ServiceWorkerContainer | undefined;
let registered: ServiceWorkerRegistration | undefined;

/** `open` gets the session of a notification that was touched. */
export function startWorker(open: (sessionId: string) => void): void {
  const container = worker();
  // Without HTTPS there is none, and the app works as before.
  if (!container) return;
  container.addEventListener("message", ({ data }) => {
    if (typeof data?.open === "string") open(data.open);
  });
  container.startMessages();
  let had = container.controller !== null;
  container.addEventListener("controllerchange", () => {
    // The first one brings nothing new.
    if (had) newer = true;
    had = true;
    useNewer();
  });
  container.register("/sw.js").then((registration) => { registered = registration; }, (error: unknown) => console.warn("service worker", error));
}

/** The files of a new version are in place, and this page still runs the old ones. */
let newer = false;
function useNewer(): void {
  if (newer && document.visibilityState === "hidden" && isIdle()) location.reload();
}
/** What was typed must not go away. */
const isIdle = (): boolean => !hasUnsent() && !hasAttachments() && newSession.text.trim() === "" && ![...document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>("textarea, input[type=text]")].some(({ value }) => value !== "");

/** Nobody looks at the app. A new version can take the place of this one now. */
export function whileHidden(): void {
  if (isIdle()) registered?.waiting?.postMessage("take-over");
  useNewer();
}

/** Someone looks at the app again. */
export function whileVisible(): void {
  void registered?.update().catch(() => {});
}

/** The registration, once it can show notifications. */
export const whenReady = async (): Promise<ServiceWorkerRegistration | undefined> => worker()?.ready;
