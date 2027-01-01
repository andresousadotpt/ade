import { AdeClient, IndexedDbCache, type Endpoint, type PromptResult } from "@ade/client";
import { flushSync } from "react-dom";
import { markPainted } from "./bench.ts";
import { ChatList } from "./chat-list.ts";

// What the desktop app and the phone app share: one client, and the chat of the session that is open.

export type Entry = {
  endpoint: (again: boolean) => Promise<Endpoint>;
  signedOut?: () => void;
  /** Opens the sign-in dialog. A phone has none. */
  signIn?: (agent: string, sessionId: string) => void;
  /** The layout for a thumb, and a list that waits with its corrections while a finger scrolls. */
  phone: boolean;
};

/** The app fills this in before it starts the client. */
export const entry: Entry = { endpoint: () => Promise.reject(new Error("not set up")), phone: false };

export const client = new AdeClient({
  endpoint: (again) => entry.endpoint(again),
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

export const list = new ChatList(
  (view, start, end) => client.need(view, start, end),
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

export function sendPrompt(sessionId: string, text: string): Promise<PromptResult> {
  const result = client.prompt(sessionId, text);
  if (client.isSending(sessionId)) list.scrollToEnd();
  return result;
}
