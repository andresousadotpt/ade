import { client, frameStore } from "./core.ts";
import { pages, wantedPages } from "./kept.ts";
import type { CleanPage } from "./page-clean.ts";
import { readPage } from "./page-frame.ts";

/** A page of an agent, in front of everything. */
export type Larger = { sessionId: string; rowId: string; title: string };

let larger: Larger | undefined;
const store = frameStore();
export const subscribeLarger = store.subscribe;
export const getLarger = (): Larger | undefined => larger;
export function showLarger(next: Larger | undefined): void {
  larger = next;
  store.changed();
}

const MOST = 20;
/** A page with more parts than this can take long to draw, so it waits for a click. */
const MANY = 1_500;
const keyOf = (sessionId: string, rowId: string) => `${sessionId}:${rowId}`;
export const knownPage = (sessionId: string, rowId: string): CleanPage | null | undefined => pages.get(keyOf(sessionId, rowId));

export async function loadPage(sessionId: string, rowId: string): Promise<CleanPage | null> {
  let page = knownPage(sessionId, rowId);
  if (page === undefined) page = readPage(await client.output(sessionId, rowId)) ?? null;
  const key = keyOf(sessionId, rowId);
  pages.delete(key);
  pages.set(key, page);
  for (const old of pages.keys()) {
    if (pages.size <= MOST) break;
    pages.delete(old);
  }
  return page;
}

/** Esc was pressed while a page had the keys. */
export function leavePage(): void {
  if (larger) showLarger(undefined);
  else if (document.activeElement instanceof HTMLIFrameElement) document.activeElement.blur();
}

export const isLarge = ({ parts }: CleanPage): boolean => parts > MANY;
export const isWanted = (sessionId: string, rowId: string): boolean => wantedPages.has(keyOf(sessionId, rowId));
export const wantPage = (sessionId: string, rowId: string): void => void wantedPages.add(keyOf(sessionId, rowId));
