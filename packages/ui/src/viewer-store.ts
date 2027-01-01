import { client, frameStore } from "./core.ts";

/** One image in a session: its row, and its number in that row. */
export type Shown = { sessionId: string; row: number; nth: number; id: string };

let shown: Shown | undefined;
const store = frameStore();
export const subscribeViewer = store.subscribe;
export const getShown = (): Shown | undefined => shown;

export function openViewer(next: Shown): void {
  shown = next;
  store.changed();
}

/** The focus goes back to the image that was shown last, if it is still in the page. Otherwise it goes to the chat. */
export function closeViewer(last: Shown): void {
  shown = undefined;
  store.changed();
  const stop = client.onFrame(() => {
    stop();
    // After React took the viewer away.
    queueMicrotask(() => {
      const find = ({ row, nth }: Shown) => document.querySelector<HTMLElement>(`[data-image="${row}:${nth}"]`);
      (find(last) ?? document.querySelector<HTMLElement>('[data-testid="transcript"]'))?.focus({ preventScroll: true });
    });
  });
}
