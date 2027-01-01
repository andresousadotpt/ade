import { client, frameStore } from "./core.ts";

/** One image in a session: its row, and its number in that row. Without a row it is the last one with this id. */
export type Shown = { sessionId: string; row: number; nth: number; id: string };

let shown: Shown | undefined;
const store = frameStore();
export const subscribeViewer = store.subscribe;
export const getShown = (): Shown | undefined => shown;

export function openViewer(next: Shown): void {
  shown = next;
  store.changed();
}

/** The focus goes back to the image that was shown last, if it is still in the page. Otherwise it goes to the chat, or where `focus` puts it. */
export function closeViewer(last: Shown, focus?: () => void): void {
  shown = undefined;
  store.changed();
  const stop = client.onFrame(() => {
    stop();
    // After React took the viewer away.
    queueMicrotask(() => {
      if (focus) return focus();
      const find = ({ row, nth }: Shown) => document.querySelector<HTMLElement>(`[data-image="${row}:${nth}"]`);
      (find(last) ?? document.querySelector<HTMLElement>('[data-testid="transcript"]'))?.focus({ preventScroll: true });
    });
  });
}
