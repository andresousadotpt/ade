import { serverOf, type FoundSecrets } from "@ade/client";
import { frameStore } from "./core.ts";
import { keysIn, withNames, type FoundKey } from "./key-rules.ts";

// Asks before a message with a key in it goes out. The values stay in the memory of this page.

export type KeyQuestion = {
  found: FoundKey[];
  /** Where the message goes. The server finds the project of it. */
  place: FoundSecrets["in"];
  /** The server that it goes to, by its key. */
  server: string;
  /** The name of that project. */
  project: string;
  /** Sends the message, with these names in the place of their values. */
  send: (names: ReadonlyMap<string, string>) => void;
  back: () => void;
};

let open: KeyQuestion | undefined;
const store = frameStore();
export const subscribeKeyQuestion = store.subscribe;
export const getKeyQuestion = (): KeyQuestion | undefined => open;
const AS_IT_IS: ReadonlyMap<string, string> = new Map();
export { AS_IT_IS };

/**
 * Calls `send` at once when no key is found, and otherwise when the user decided. `clean` changes each text of the
 * message as the user decided. `back` is for a user who wants to change the message first.
 */
export function checkKeys(texts: readonly string[], place: { session: string } | { folder: string; server: string }, project: string, send: (clean: (text: string) => string) => void, back: () => void = () => {}): void {
  // One dialog at a time. Nothing is sent by a second Enter.
  if (open) return;
  const found = keysIn(texts);
  if (found.length === 0) return send((text) => text);
  const end = (then: () => void) => {
    if (open !== question) return;
    open = undefined;
    store.changed();
    then();
  };
  const question: KeyQuestion = {
    found, project, ...("session" in place ? { place, server: serverOf(place.session) } : { place: { folder: place.folder }, server: place.server }), send: (names) => end(() => send((text) => withNames(text, names))), back: () => end(back),
  };
  open = question;
  store.changed();
}
