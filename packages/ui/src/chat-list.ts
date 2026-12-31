import type { Row, SessionView } from "@ade/client";
import { askHeight, wrappedLines } from "./approval.ts";
import { HeightIndex } from "./height-index.ts";
import { ScrollPulse } from "./scroll-pulse.ts";

/** What React draws: a run of rows from one session. */
export type ListRange = { view: SessionView | undefined; start: number; end: number };

/** What must stay still on screen when heights change. */
type Anchor =
  | { kind: "end" }
  /** Row `index` starts `-delta` pixels below the top edge. */
  | { kind: "row"; index: number; delta: number; jump: boolean };

type Place = { heights: HeightIndex; measured: Set<number>; anchor: Anchor };

const PADDING = 24;
const UNKNOWN_HEIGHT = 64;
/** Pixels drawn before the edge you scroll towards, and behind the other one. */
const LEAD = 700;
const TRAIL = 250;
/** Rows that are already drawn stay until they are this far away. */
const KEEP = 1_100;
export const MAX_ROWS = 120;
/** The limit from the contract is 150. Only an extremely tall window gets here. */
const HARD_MAX_ROWS = 145;
/** Moving down to within this distance of the end counts as "at the bottom". */
const STICKY = 24;
const PREFETCH_ROWS = 100;

/** A guess from the content, so that most rows are nearly right before they are drawn. */
export function estimateHeight(row: Row | undefined, width: number): number {
  if (!row) return UNKNOWN_HEIGHT;
  if (row.type === "tool") return 34;
  if (row.type === "ask") return askHeight(row, width);
  if (row.type === "notice") return wrappedLines(row.text, Math.max(20, (width - 14) / 7.2)) * 22 + (row.action ? 20 : 12);
  const perLine = Math.max(20, (row.type === "user" ? width * 0.75 : width) / 7.2);
  return wrappedLines(row.text, perLine) * 22 + (row.type === "user" ? 44 : 20);
}

/**
 * The scrolling chat. It works on pixels and indexes; React only draws the range it publishes.
 *
 * The idea: never think in scroll positions, because they change whenever a height above is
 * corrected. Remember which row the reader looks at (the anchor), and derive the position from it.
 */
export class ChatList {
  range: ListRange = { view: undefined, start: 0, end: 0 };

  #need: (view: SessionView, start: number, end: number) => void;
  #requestFrame: () => void;
  #listeners = new Set<() => void>();
  #moveListeners = new Set<() => void>();
  #places = new WeakMap<SessionView, Place>();
  #view: SessionView | undefined;

  #scroller: HTMLElement | undefined;
  #sizer: HTMLElement | undefined;
  #block: HTMLElement | undefined;
  #rows = new Map<Element, number>();
  #observer: ResizeObserver | undefined;
  #pulse: ScrollPulse | undefined;

  #height = 800;
  #width = 700;
  /** The position we last wrote or saw. A scroll event with another value came from the user. */
  #top = 0;
  #direction = -1;
  #speed = 0;
  #drawnTotal = -1;
  #drawnOffset = -1;

  constructor(need: (view: SessionView, start: number, end: number) => void, requestFrame: () => void) {
    this.#need = need;
    this.#requestFrame = requestFrame;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => void this.#listeners.delete(listener);
  };
  getRange = (): ListRange => this.range;

  /** Runs each time that rows may be at another place on screen. */
  onMoved(listener: () => void): () => void {
    this.#moveListeners.add(listener);
    return () => void this.#moveListeners.delete(listener);
  }

  // Commands

  show(view: SessionView): void {
    if (this.#view === view) return;
    this.#view = view;
    this.#direction = -1;
    this.#speed = 0;
    this.#requestFrame();
  }

  scrollToIndex(index: number): void {
    const place = this.#place();
    if (!place) return;
    const last = Math.max(0, place.heights.size - 1);
    const target = Math.max(0, Math.min(last, Math.floor(index)));
    place.anchor = { kind: "row", index: target, delta: 0, jump: true };
    this.#speed = 0;
    this.#requestFrame();
  }

  scrollToEnd(): void {
    const place = this.#place();
    if (place) place.anchor = { kind: "end" };
    this.#requestFrame();
  }

  // Page

  attach(scroller: HTMLElement, sizer: HTMLElement, block: HTMLElement): () => void {
    this.#scroller = scroller;
    this.#sizer = sizer;
    this.#block = block;
    this.#drawnTotal = this.#drawnOffset = -1;
    this.#top = scroller.scrollTop;
    this.#pulse = new ScrollPulse(scroller.parentElement!);
    this.#observer = new ResizeObserver((entries) => this.#resized(entries));
    this.#observer.observe(scroller);
    for (const element of this.#rows.keys()) this.#observer.observe(element);
    scroller.addEventListener("scroll", this.#scrolled, { passive: true });
    this.#requestFrame();
    return () => {
      scroller.removeEventListener("scroll", this.#scrolled);
      this.#observer?.disconnect();
      this.#pulse?.dispose();
      this.#pulse = this.#observer = this.#scroller = this.#sizer = this.#block = undefined;
    };
  }

  /** A row element entered the page. Returns the function for when it leaves. */
  addRow(element: HTMLElement, index: number): () => void {
    this.#rows.set(element, index);
    this.#observer?.observe(element);
    return () => {
      this.#rows.delete(element);
      this.#observer?.unobserve(element);
    };
  }

  /** Placeholders use this, so that they take exactly the space that is reserved for them. */
  heightOf(index: number): number {
    return this.#place()?.heights.get(index) ?? UNKNOWN_HEIGHT;
  }

  // Each frame

  /** Before React draws: take in changes and choose the rows. */
  update(changed: number[]): void {
    const view = this.#view;
    if (!view?.state.loaded) {
      if (this.range.view !== view || this.range.end > 0) this.#publish({ view, start: 0, end: 0 });
      return;
    }
    const place = this.#place()!;
    const { heights, measured } = place;
    heights.resize(view.state.rowCount, UNKNOWN_HEIGHT);
    for (const index of changed) {
      if (index < heights.size && !measured.has(index) && view.state.row(index)) {
        heights.set(index, estimateHeight(view.state.row(index), this.#width));
      }
    }
    const range = this.#choose(place, this.#wanted(place));
    const before = this.#direction < 0 ? PREFETCH_ROWS : 20;
    const after = this.#direction < 0 ? 20 : PREFETCH_ROWS;
    this.#need(view, range.start - before, range.end + after);
    if (range.start !== this.range.start || range.end !== this.range.end || this.range.view !== view) {
      this.#publish({ view, ...range });
    }
  }

  /** After React drew, and again after rows were measured: put everything in its place. */
  layout(): void {
    const place = this.#place();
    if (!place || !this.#scroller || !this.#sizer || !this.#block || this.range.view !== this.#view) return;
    const total = place.heights.total + PADDING * 2;
    const offset = place.heights.offset(this.range.start) + PADDING;
    if (total !== this.#drawnTotal) this.#sizer.style.height = `${(this.#drawnTotal = total)}px`;
    if (offset !== this.#drawnOffset) this.#block.style.transform = `translateY(${(this.#drawnOffset = offset)}px)`;
    const wanted = this.#wanted(place);
    if (Math.abs(wanted - this.#top) >= 0.5) {
      this.#scroller.scrollTop = wanted;
      this.#top = this.#scroller.scrollTop;
    }
    const { anchor } = place;
    if (anchor.kind === "row" && anchor.jump && place.measured.has(anchor.index) && this.#view!.state.row(anchor.index)) {
      // The target is drawn and real. If it ended up at the bottom, follow new text from here.
      if (this.#end(place) <= place.heights.offset(anchor.index) + PADDING) place.anchor = { kind: "end" };
    }
    for (const listener of this.#moveListeners) listener();
  }

  #publish(range: ListRange): void {
    this.range = range;
    for (const listener of this.#listeners) listener();
  }

  #place(): Place | undefined {
    if (!this.#view) return undefined;
    let place = this.#places.get(this.#view);
    if (!place) this.#places.set(this.#view, (place = { heights: new HeightIndex(), measured: new Set(), anchor: { kind: "end" } }));
    return place;
  }

  #end({ heights }: Place): number {
    return Math.max(0, heights.total + PADDING * 2 - this.#height);
  }

  /** The scroll position that keeps the anchor where it is. */
  #wanted(place: Place): number {
    const { anchor, heights } = place;
    const end = this.#end(place);
    if (anchor.kind === "end") return end;
    const delta = Math.min(anchor.delta, Math.max(0, heights.get(anchor.index) - 1));
    return Math.max(0, Math.min(end, heights.offset(anchor.index) + PADDING + delta));
  }

  #choose({ heights }: Place, top: number): { start: number; end: number } {
    const y = top - PADDING;
    const bottom = y + this.#height;
    const fast = this.#speed > this.#height;
    const above = fast ? TRAIL : this.#direction < 0 ? LEAD : TRAIL;
    const below = fast ? TRAIL : this.#direction < 0 ? TRAIL : LEAD;
    let start = heights.at(y - above);
    let end = Math.min(heights.size, heights.at(bottom + below) + 1);
    // Rows that are drawn already cost nothing to keep, and may be needed when you turn around.
    const old = this.range;
    if (old.view === this.#view && old.start < end && old.end > start) {
      start = Math.min(start, Math.max(old.start, heights.at(y - KEEP)));
      end = Math.max(end, Math.min(old.end, heights.size, heights.at(bottom + KEEP) + 1));
    }
    if (end - start > MAX_ROWS) {
      const first = heights.at(y);
      const last = Math.min(heights.size, heights.at(bottom) + 1);
      const spare = Math.max(0, MAX_ROWS - (last - first));
      const lead = Math.round(spare * (this.#direction < 0 ? 0.7 : 0.3));
      start = Math.max(start, first - lead);
      end = Math.min(end, Math.max(last, start + MAX_ROWS), start + HARD_MAX_ROWS);
    }
    return { start, end };
  }

  // What the browser tells us

  #scrolled = (): void => {
    const place = this.#place();
    if (!place || !this.#scroller) return;
    const top = this.#scroller.scrollTop;
    const moved = top - this.#top;
    if (Math.abs(moved) < 0.5) {
      this.#speed = 0;
      return;
    }
    this.#pulse?.scrolled();
    this.#top = top;
    this.#direction = moved < 0 ? -1 : 1;
    this.#speed = Math.abs(moved);
    const left = this.#end(place) - top;
    place.anchor = left < (moved < 0 ? 1 : STICKY) ? { kind: "end" } : this.#anchorAt(place, top);
    for (const listener of this.#moveListeners) listener();
    this.#requestFrame();
  };

  /** The first row in view that has its content, because its height will not jump. */
  #anchorAt({ heights, measured }: Place, top: number): Anchor {
    const y = top - PADDING;
    const first = heights.at(y);
    let index = first;
    for (let i = first; i < heights.size && heights.offset(i) < y + this.#height; i++) {
      if (measured.has(i)) {
        index = i;
        break;
      }
    }
    return { kind: "row", index, delta: y - heights.offset(index), jump: false };
  }

  #resized(entries: ResizeObserverEntry[]): void {
    const place = this.#place();
    if (!place) return;
    let changed = false;
    for (const { target, borderBoxSize } of entries) {
      const box = borderBoxSize[0]!;
      if (target === this.#scroller) {
        this.#height = box.blockSize;
        this.#width = Math.min(760, box.inlineSize - 48);
        changed = true;
        continue;
      }
      const index = this.#rows.get(target);
      if (index === undefined || this.range.view !== this.#view || !target.isConnected) continue;
      // A placeholder has the height we gave it. That is not news.
      if (!this.#view!.state.row(index)) continue;
      place.measured.add(index);
      if (index < place.heights.size && place.heights.get(index) !== box.blockSize) {
        place.heights.set(index, box.blockSize);
        changed = true;
      }
    }
    // This runs after layout and before paint, so a correction is never visible.
    this.layout();
    if (changed) this.#requestFrame();
  }
}
