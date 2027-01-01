import { useSyncExternalStore } from "react";
import { client, frameStore } from "./core.ts";
import { dismiss, isDismissed, nextEnd, problemsOf, readDismissed, withoutGone, type Found, type Way } from "./problems.ts";

// The problems that the user should see now.

const DISMISSED = "ade:dismissed";
/** A timer can't wait for longer. */
const LONGEST = 2_147_483_647;

const store = frameStore();
let dismissed = readDismissed(localStorage.getItem(DISMISSED));
let shown: Found[] = [];
let print = "[]";
let timer: ReturnType<typeof setTimeout> | undefined;

/** The same list as before while nothing in it is different. */
function look(): void {
  const now = Date.now();
  clearTimeout(timer);
  const end = nextEnd(dismissed, now);
  if (end !== undefined) timer = setTimeout(look, Math.min(end - now, LONGEST));
  const next = problemsOf(client.servers(), (key) => client.problems(key)).filter((one) => !isDismissed(dismissed, one, now));
  const printed = JSON.stringify(next.map(({ server, problem }) => [server.key, server.name, problem]));
  if (printed === print) return;
  print = printed;
  shown = next;
  store.changed();
}

client.subscribeProblems(look);
client.subscribeServers(() => {
  const kept = withoutGone(dismissed, (key) => client.server(key) !== undefined);
  if (Object.keys(kept).length < Object.keys(dismissed).length) {
    dismissed = kept;
    save();
  }
  look();
});
// Timers stand still while a computer sleeps.
document.addEventListener("visibilitychange", look);

export const useProblems = (): Found[] => useSyncExternalStore(store.subscribe, () => shown);

function save(): void {
  try {
    localStorage.setItem(DISMISSED, JSON.stringify(dismissed));
  } catch {
    // On a full disk. It counts until the app is closed.
  }
}

export function dismissProblem(one: Found, way: Way): void {
  dismissed = dismiss(dismissed, one, way, Date.now());
  save();
  look();
}
/** For a phone that is not connected any more. */
export function forgetDismissed(): void {
  dismissed = {};
  localStorage.removeItem(DISMISSED);
  look();
}
