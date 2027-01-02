import { attachmentsOf, detach, moveAttachments } from "./attachments.ts";
import { toField, toSend } from "./chosen.ts";
import { fill, putBefore, textOf } from "./composer-text.ts";
import { frameStore } from "./core.ts";
import { chosen, chosenIn } from "./kept.ts";

// What the user put away from a message box, to send something else first. In memory only, like all text that is not sent.

/** `place`: where its images wait. */
export type Aside = { place: string; message: ReturnType<typeof toSend> };
const NONE: readonly Aside[] = [];

const all = new Map<string, readonly Aside[]>();
const store = frameStore();
export const subscribeAsides = store.subscribe;
/** The last one comes back first. */
export const asidesOf = (sessionId: string): readonly Aside[] => all.get(sessionId) ?? NONE;
function set(sessionId: string, next: readonly Aside[]): void {
  if (next.length === 0) all.delete(sessionId);
  else all.set(sessionId, next);
  store.changed();
}

let count = 0;
/** False when nothing is in the box. */
export function putAside(sessionId: string): boolean {
  const text = textOf(sessionId);
  if (text.trim() === "" && attachmentsOf(sessionId).all.length === 0) return false;
  const place = `aside:${++count}`;
  moveAttachments(sessionId, place);
  set(sessionId, [...asidesOf(sessionId), { place, message: toSend(text, chosenIn(sessionId)) }]);
  chosen.delete(sessionId);
  fill(sessionId, "", 0);
  return true;
}

/** What is in the box by now stays, below it. */
export function bringBack(sessionId: string): void {
  const last = asidesOf(sessionId).at(-1);
  if (!last) return;
  set(sessionId, asidesOf(sessionId).slice(0, -1));
  moveAttachments(last.place, sessionId);
  const { text, chosen: all } = toField(last.message, chosenIn(sessionId));
  chosen.set(sessionId, all);
  putBefore(sessionId, text);
}

export function dropAside(sessionId: string, aside: Aside): void {
  detach(aside.place, attachmentsOf(aside.place).all.map(({ key }) => key));
  set(sessionId, asidesOf(sessionId).filter((one) => one !== aside));
}
