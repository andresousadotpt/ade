import { helperLines } from "./helper-words.ts";
import { taskWords } from "./task-words.ts";
import type { Row, Runs, SessionView } from "@ade/client";
import { answerWords } from "./answers.ts";
import { askHeight, wrappedLines } from "./approval.ts";
import { Folds, keyOf, type Fold } from "./folds.ts";
import { HeightIndex } from "./height-index.ts";
import { groupHeight, smallHeight } from "./image-layout.ts";
import { openTurns } from "./kept.ts";
import { metrics } from "./metrics.ts";
import { ScrollPulse } from "./scroll-pulse.ts";

/** What React draws: a run of rows from one session. */
export type ListRange = {
  view: SessionView | undefined;
  start: number;
  end: number;
  folds: Folds;
  /** The last row of the latest turn, when that changed files. */
  result: number | undefined;
};

/** What must stay still on screen when heights change. */
type Anchor =
  | { kind: "end" }
  /**
   * Row `index` starts `-delta` pixels below the top edge. With `follow`, it becomes the end when the list stands still.
   * With `hold`, the chat is too short for that place, so there is empty space below until new rows fill it.
   * With `wasEnd`, it was the end before somebody opened a fold there.
   */
  | { kind: "row"; index: number; delta: number; jump: boolean; follow?: boolean; hold?: boolean; wasEnd?: boolean };

/** Heights are measured for one width. */
type Place = {
  heights: HeightIndex;
  measured: Set<number>;
  anchor: Anchor;
  width: number;
  folds: Folds;
  /** What `folds` was made from. */
  made: { turns: number; change: number; size: number; complete: boolean };
  /** Goes up when a turn is opened or closed, or may fold from now on. */
  change: number;
  /** Measured heights of rows that are folded away now. */
  away: Map<number, number>;
  /** Turns that the list knows, and the ones that the user watched. Those fold when the user comes back, so that nothing moves before. */
  known: Set<number> | undefined;
  watched: Set<number>;
  /** Until this moment, finished turns that are new here ended before the user came back. */
  backUntil: number;
};

const PADDING = 16;
const UNKNOWN_HEIGHT = 64;
/** The bar that finds text covers this much of the top. */
const CLEAR = 56;
const TOUCHES = ["touchstart", "touchend", "touchcancel"] as const;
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
/** Between folded turns, rows are far apart, and each part is a request of its own. */
const PREFETCH_PARTS = 4;
/** After the user came back, the server has this long to say what happened in the meantime. */
const BACK = 5_000;
const NO_FOLDS = new Folds();
/** A list that still moves by itself after a finger left it sends a scroll event at least this often. */
const STILL = 150;

/** A guess from the content, so that most rows are nearly right before they are drawn. */
export function estimateHeight(row: Row | undefined, width: number): number {
  if (!row) return UNKNOWN_HEIGHT;
  const { scale, tool } = metrics;
  const line = 22 * scale;
  const letter = 7.2 * scale;
  // The reason why it failed stands in a line of its own.
  if (row.type === "tool" && row.compaction) return tool + (row.state === "running" ? 0 : 4 + (row.state === "failed" && !row.compaction.stopped ? line : 0));
  if (row.type === "tool") return tool + (row.images ? smallHeight(row.images.length, width - 24) : 0);
  if (row.type === "ask") return askHeight(row, width);
  if (row.type === "question") {
    if (row.state === "open") return 32 * scale;
    const wide = Math.max(20, (width - 30) / letter);
    const answers = row.state === "answered" ? row.fields.reduce((sum, field) => sum + wrappedLines(answerWords(field, row.content?.[field.key]), wide * 0.65) * line + 4, 6) : line;
    return 42 + (row.message ? wrappedLines(row.message, wide) * line : 0) + answers;
  }
  if (row.type === "command" && row.helper && (row.server || row.helper.session !== null || row.state !== "waiting")) return (78 + (helperLines(row).length > 0 ? 8 + 30 * helperLines(row).length : 0) + (row.state === "done" ? 36 : 0)) * scale;
  if (row.type === "command" && row.server) return (96 + 30 * taskWords(row, row.server).steps.length + (row.code?.leftOut.length ? 30 : 0) + (row.state === "running" ? 0 : 30)) * scale;
  // As high before the answer as after it.
  if (row.type === "secret" || row.type === "command" || row.type === "proposal" || (row.type === "user" && row.from === "ade")) return tool + 4;
  if (row.type === "notice") return wrappedLines(row.text, Math.max(20, (width - 14) / letter)) * line + (row.action ? 20 : 12);
  if (row.type === "images") return groupHeight(row.images, width) + 16;
  // A line above and below, the title with its line, and the padding of the row.
  if (row.type === "page") return row.height + metrics.pageHead + 2 + 16;
  if (row.type === "plan") return row.entries.reduce((sum, { text }) => sum + wrappedLines(text, Math.max(20, (width - 54) / letter)) * line + 4, 54);
  const perLine = Math.max(20, (row.type === "user" ? Math.min(width * 0.75, 440) - 28 : width) / letter);
  if (row.type === "text") return wrappedLines(row.text, perLine) * line + 32;
  const pictures = row.images ? smallHeight(row.images.length, width) : 0;
  const comments = row.comments ? row.comments.reduce((sum, { text }) => sum + wrappedLines(text, perLine - 4) * line + 4, 0) + new Set(row.comments.map(({ image }) => image)).size * line + 8 : 0;
  return (row.text === "" ? 16 : wrappedLines(row.text, perLine) * line + 44) + pictures + comments + (row.outside ? line + 8 : 0) + (row.from ? line : 0);
}

/** The last visible row of the latest turn, if that turn is over and there is a result to show. */
function resultRow({ turns: { last } }: SessionView, folds: Folds): number | undefined {
  if ((!last?.changed && !last?.checks) || last.end === null || last.end < last.start) return undefined;
  for (let row = last.end; row > last.start; row--) if (!folds.isHidden(row)) return row;
  return last.start;
}

/**
 * The scrolling chat. It works on pixels and indexes; React only draws the range it publishes.
 *
 * The idea: never think in scroll positions, because they change whenever a height above is
 * corrected. Remember which row the reader looks at (the anchor), and derive the position from it.
 */
export class ChatList {
  range: ListRange = { view: undefined, start: 0, end: 0, folds: NO_FOLDS, result: undefined };
  /**
   * For touch screens. Writing a scroll position there stops a list that still moves. So while it
   * moves, corrections shift the rows instead, and the position follows when the list stands still.
   * New rows at the end wait too: they must not push away what is under the finger.
   */
  waits = false;
  #finger = false;
  #movedAt = Number.NEGATIVE_INFINITY;
  #settle: ReturnType<typeof setTimeout> | undefined;
  /** How far the rows are drawn from where they belong. */
  #shift = 0;

  #need: (view: SessionView, start: number, end: number, runs?: Runs) => void;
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
  /** The row that the user wants to go to, until it is in the page. */
  #goal: number | undefined;
  /** The empty space before the first row. */
  #above = PADDING;
  #width = 700;
  /** The position we last wrote or saw. A scroll event with another value came from the user. */
  #top = 0;
  #direction = -1;
  #speed = 0;
  #drawnTotal = -1;
  #drawnOffset = -1;

  constructor(need: (view: SessionView, start: number, end: number, runs?: Runs) => void, requestFrame: () => void) {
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

  show(view: SessionView | undefined): void {
    // A chat that is not in the page is one that the user comes back to.
    const same = this.#view === view;
    if (same && this.#scroller) return;
    this.#view = view;
    this.cameBack();
    if (same) return;
    this.#direction = -1;
    this.#speed = 0;
    this.#requestFrame();
  }

  /** From now on, turns that ended while the user watched may fold. */
  cameBack(): void {
    const place = this.#place();
    if (!place) return;
    place.backUntil = performance.now() + BACK;
    this.foldWatched();
  }
  foldWatched(): void {
    const place = this.#place();
    if (!place || place.watched.size === 0) return;
    place.watched.clear();
    place.change++;
    this.#requestFrame();
  }

  /** Opens or closes a turn or small steps. Their line stays where it is. */
  toggleFold(key: number): void {
    const place = this.#place();
    const fold = [...(place?.folds.lines.values() ?? [])].find((one) => keyOf(one) === key);
    if (place && fold) this.#toggle(place, fold);
  }

  #toggle(place: Place, fold: Fold): void {
    const { line } = fold;
    const key = keyOf(fold);
    const { id } = this.#view!;
    const open = openTurns.get(id) ?? new Set();
    openTurns.set(id, open);
    const opens = !open.delete(key);
    if (opens) open.add(key);
    place.change++;
    const before = place.anchor;
    const delta = this.#top - this.#shift - this.#above - place.heights.offset(line);
    this.#fold(place, this.#view!);
    // Somebody who only had a look follows the end again.
    const wasEnd = before.kind === "row" && before.wasEnd === true;
    if (!opens && wasEnd) return this.scrollToEnd();
    const anchor: Anchor = { kind: "row", index: line, delta, jump: false, wasEnd: opens && (wasEnd || before.kind === "end") };
    place.anchor = anchor;
    if (this.#desired(place, anchor) > this.#realEnd(place)) anchor.hold = true;
    this.#speed = 0;
    this.#requestFrame();
  }

  scrollToIndex(index: number): void {
    const place = this.#place();
    if (!place) return;
    const last = Math.max(0, place.heights.size - 1);
    const asked = Math.max(0, Math.min(last, Math.floor(index)));
    const target = place.folds.isHidden(asked) ? place.folds.lineOf(asked) : asked;
    place.anchor = { kind: "row", index: target, delta: 0, jump: true };
    this.#speed = 0;
    this.#requestFrame();
  }

  /** While the bar is there, the first rows can be scrolled out from under it. What is on screen stays. */
  makeRoom(bar: boolean): void {
    this.#above = bar ? CLEAR + 8 : PADDING;
    this.#requestFrame();
  }

  /** The last row that is on screen. */
  lastRow(): number {
    const place = this.#place();
    return place ? place.heights.at(this.#top - this.#shift - this.#above + this.#height - 1) : 0;
  }

  /** Opens the turn that hides a row, and brings the row on screen if it is not there. Nothing moves when it is. */
  reveal(index: number): void {
    const place = this.#place();
    if (!place || index >= place.heights.size) return;
    const { folds, heights } = place;
    if (folds.isHidden(index) || folds.bare.has(index)) this.#toggle(place, folds.lines.get(folds.lineOf(index))!);
    const top = heights.offset(index) + this.#above - this.#wanted(place);
    if (top < CLEAR || top + Math.min(heights.get(index), metrics.tool) > this.#height) this.#put(place, index, 0);
    this.#requestFrame();
  }

  /** The same, and then puts the focus on what can be opened in it. */
  goTo(index: number): void {
    this.reveal(index);
    this.#goal = index;
  }

  /** The same for a part of a row that is in the page. */
  showPart(index: number, { top, bottom }: { top: number; bottom: number }): void {
    const place = this.#place();
    if (!place || !this.#scroller) return;
    const edge = this.#scroller.getBoundingClientRect().top;
    if (top - edge >= CLEAR && bottom - edge <= this.#height) return;
    this.#put(place, index, top - edge - (place.heights.offset(index) + this.#above - (this.#top - this.#shift)));
    this.#requestFrame();
  }

  /** Puts a part of a row in the upper half of the screen. */
  #put(place: Place, index: number, part: number): void {
    place.anchor = { kind: "row", index, delta: Math.round(part - this.#height / 3), jump: false };
    this.#speed = 0;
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
    if (this.waits) for (const type of TOUCHES) scroller.addEventListener(type, this.#touched, { passive: true });
    this.#requestFrame();
    return () => {
      scroller.removeEventListener("scroll", this.#scrolled);
      for (const type of TOUCHES) scroller.removeEventListener(type, this.#touched);
      clearTimeout(this.#settle);
      this.#finger = false;
      this.#shift = 0;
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
    const place = this.#place();
    return place ? place.heights.get(index) - (place.folds.lines.has(index) ? metrics.tool : 0) : UNKNOWN_HEIGHT;
  }

  // Each frame

  /** Before React draws: take in changes and choose the rows. */
  update(changed: number[]): void {
    const view = this.#view;
    if (!view?.state.loaded) {
      if (this.range.view !== view || this.range.end > 0) this.#publish({ view, start: 0, end: 0, folds: NO_FOLDS, result: undefined });
      return;
    }
    const place = this.#place()!;
    const { heights, measured } = place;
    this.#checkWidth(place);
    if (place.anchor.kind === "row" && place.anchor.follow && !this.#moving()) place.anchor = { kind: "end" };
    if (view.state.rowCount < heights.size && place.folds.lines.size > 0) this.#startAgain(place);
    heights.resize(view.state.rowCount, UNKNOWN_HEIGHT);
    this.#fold(place, view);
    const { folds } = place;
    for (const index of changed) {
      if (index < heights.size && !measured.has(index) && view.state.row(index) && !folds.isHidden(index) && !folds.bare.has(index)) {
        heights.set(index, estimateHeight(view.state.row(index), this.#width) + (folds.lines.has(index) ? metrics.tool : 0));
      }
    }
    if (place.anchor.kind === "row" && place.anchor.hold && this.#realEnd(place) >= this.#desired(place, place.anchor)) {
      // New rows filled the empty space, so the reader is at the end of the chat.
      place.anchor = this.#endAnchor(place, this.#top - this.#shift);
    }
    const range = this.#choose(place, this.#wanted(place));
    const before = this.#direction < 0 ? PREFETCH_ROWS : 20;
    const after = this.#direction < 0 ? 20 : PREFETCH_ROWS;
    if (folds.runs.length === 0) this.#need(view, range.start - before, range.end + after);
    else this.#needParts(view, folds, range, before, after);
    const result = resultRow(view, folds);
    if (range.start !== this.range.start || range.end !== this.range.end || this.range.view !== view || this.range.folds !== folds || this.range.result !== result) {
      this.#publish({ view, ...range, folds, result });
    }
  }

  /** Rows that are folded away are not asked for. */
  #needParts(view: SessionView, folds: Folds, { start, end }: { start: number; end: number }, before: number, after: number): void {
    const from = folds.row(Math.max(0, folds.place(start) - before));
    const to = Math.min(view.state.rowCount, folds.row(folds.place(end) + after));
    const parts = folds.visible(from, to).map(([a, b]): Runs[number] => [a, folds.bare.has(b - 1) ? b - 1 : b]).filter(([a, b]) => a < b);
    const first = parts.findIndex(([, b]) => b > start);
    const last = parts.findLastIndex(([a]) => a < end);
    // What is on screen comes first.
    const near = first < 0 || last < 0 ? parts : [...parts.slice(first, last + 1), ...parts.slice(Math.max(0, first - PREFETCH_PARTS), first).reverse(), ...parts.slice(last + 1, last + 1 + PREFETCH_PARTS)];
    this.#need(view, start, end, near);
  }

  // Folding

  /** The server replaced the session, so nothing about its rows is sure any more. */
  #startAgain(place: Place): void {
    place.heights.resize(0, UNKNOWN_HEIGHT);
    place.measured.clear();
    place.away.clear();
    place.folds = NO_FOLDS;
    place.made = { turns: -1, change: 0, size: 0, complete: true };
  }

  /** Brings the heights in line with the turns, when something about them changed. */
  #fold(place: Place, view: SessionView): void {
    const { turns, state } = view;
    const { made } = place;
    if (!turns.all || (made.turns === turns.version && made.change === place.change && (made.complete || made.size === state.rowCount))) return;
    const back = place.known === undefined || performance.now() < place.backUntil;
    const known = (place.known ??= new Set());
    for (const { start, end } of turns.all) {
      if (end === null || (!known.has(start) && !back)) place.watched.add(start);
      known.add(start);
    }
    const size = Math.min(state.rowCount, place.heights.size);
    const open = openTurns.get(view.id);
    const folds = new Folds(turns.all, size, ({ start }) => (place.watched.has(start) ? "whole" : open?.has(start) ? "open" : "folded"), (key) => open?.has(key) === true);
    place.made = { turns: turns.version, change: place.change, size: state.rowCount, complete: turns.all.every(({ end, small }) => (end ?? small?.at(-1)?.end ?? -1) < size) };
    const old = place.folds;
    if (folds.lines.size === 0 && old.lines.size === 0) return;
    place.folds = folds;
    for (const [from, to] of old.runs) for (let i = from; i < to; i++) if (!folds.isHidden(i)) this.#refold(place, view, old, i);
    for (const [from, to] of folds.runs) for (let i = from; i < to; i++) if (!old.isHidden(i)) this.#refold(place, view, old, i);
    for (const i of new Set([...old.lines.keys(), ...folds.lines.keys()])) if (!old.isHidden(i) && !folds.isHidden(i)) this.#refold(place, view, old, i);
    const { anchor } = place;
    if (anchor.kind === "row" && folds.isHidden(anchor.index)) place.anchor = { kind: "row", index: folds.lineOf(anchor.index), delta: 0, jump: anchor.jump, follow: anchor.follow };
  }

  #refold({ heights, measured, away, folds }: Place, view: SessionView, old: Folds, index: number): void {
    const was = old.isHidden(index) || old.bare.has(index);
    const is = folds.isHidden(index) || folds.bare.has(index);
    let height = heights.get(index) - (old.lines.has(index) ? metrics.tool : 0);
    if (is && !was && measured.has(index)) away.set(index, height);
    if (was && !is) {
      if (!away.has(index)) measured.delete(index);
      height = away.get(index) ?? estimateHeight(view.state.row(index), this.#width);
      away.delete(index);
    }
    heights.set(index, (is ? 0 : height) + (folds.lines.has(index) ? metrics.tool : 0));
  }

  /** After React drew, and again after rows were measured: put everything in its place. */
  layout(): void {
    const place = this.#place();
    if (!place || !this.#scroller || !this.#sizer || !this.#block || this.range.view !== this.#view) return;
    const total = place.heights.total + this.#above + PADDING + this.#end(place) - this.#realEnd(place);
    const wanted = this.#wanted(place);
    const moving = this.#moving();
    // When the chat gets shorter, the browser itself pulls the position back to the new end.
    if (moving) this.#top = Math.min(this.#top, this.#end(place));
    this.#shift = moving ? this.#top - wanted : 0;
    const offset = place.heights.offset(this.range.start) + this.#above + this.#shift;
    if (total !== this.#drawnTotal) this.#sizer.style.height = `${(this.#drawnTotal = total)}px`;
    if (offset !== this.#drawnOffset) this.#block.style.transform = `translateY(${(this.#drawnOffset = offset)}px)`;
    if (this.#shift === 0 && Math.abs(wanted - this.#top) >= 0.5) {
      this.#scroller.scrollTop = wanted;
      this.#top = this.#scroller.scrollTop;
    }
    const { anchor } = place;
    if (anchor.kind === "row" && anchor.jump && place.measured.has(anchor.index) && this.#view!.state.row(anchor.index)) {
      // The target is drawn and real. If it ended up at the bottom, follow new text from here.
      if (this.#end(place) <= place.heights.offset(anchor.index) + this.#above) place.anchor = { kind: "end" };
    }
    for (const listener of this.#moveListeners) listener();
    this.#arrive();
  }

  #arrive(): void {
    const row = this.#goal === undefined ? null : this.#block!.querySelector(`.row[data-index="${this.#goal}"]:not([aria-busy])`);
    if (!row) return;
    this.#goal = undefined;
    row.querySelector<HTMLElement>("button:not(.fold-line)")?.focus({ preventScroll: true });
    row.animate([{ background: "#2a2a2a" }, { background: "transparent" }], 1_200);
  }

  #publish(range: ListRange): void {
    this.range = range;
    for (const listener of this.#listeners) listener();
  }

  #place(): Place | undefined {
    if (!this.#view) return undefined;
    let place = this.#places.get(this.#view);
    if (!place) this.#places.set(this.#view, (place = { heights: new HeightIndex(), measured: new Set(), anchor: { kind: "end" }, width: this.#width, folds: NO_FOLDS,
      made: { turns: -1, change: 0, size: 0, complete: true }, change: 0, away: new Map(), known: undefined, watched: new Set(), backUntil: 0 }));
    return place;
  }

  #realEnd({ heights }: Place): number {
    return Math.max(0, heights.total + this.#above + PADDING - this.#height);
  }

  /** The last scroll position, with the empty space that a line needs to stay where it is. */
  #end(place: Place): number {
    const { anchor } = place;
    return anchor.kind === "row" && anchor.hold ? Math.max(this.#realEnd(place), this.#desired(place, anchor)) : this.#realEnd(place);
  }

  #desired({ heights }: Place, { index, delta }: Extract<Anchor, { kind: "row" }>): number {
    return heights.offset(index) + this.#above + Math.min(delta, Math.max(0, heights.get(index) - 1));
  }

  /** The scroll position that keeps the anchor where it is. */
  #wanted(place: Place): number {
    const { anchor } = place;
    const end = this.#end(place);
    return anchor.kind === "end" ? end : Math.max(0, Math.min(end, this.#desired(place, anchor)));
  }

  #choose({ heights, folds }: Place, top: number): { start: number; end: number } {
    const y = top - this.#above;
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
    // Rows that are folded away are not drawn, so they don't count.
    if (folds.place(end) - folds.place(start) > MAX_ROWS) {
      const first = folds.place(heights.at(y));
      const last = Math.min(heights.size, heights.at(bottom) + 1);
      const spare = Math.max(0, MAX_ROWS - (folds.place(last) - first));
      const lead = Math.round(spare * (this.#direction < 0 ? 0.7 : 0.3));
      start = Math.max(start, folds.row(first - lead));
      end = Math.min(end, Math.max(last, folds.row(folds.place(start) + MAX_ROWS)), folds.row(folds.place(start) + HARD_MAX_ROWS));
    }
    return { start, end };
  }

  // What the browser tells us

  #moving = (): boolean => this.waits && (this.#finger || performance.now() - this.#movedAt < STILL);

  #touched = (event: TouchEvent): void => {
    this.#finger = event.touches.length > 0;
    // After a touch that moved nothing, the list waits as long as after one that did.
    if (!this.#finger) this.#movedAt = performance.now();
    const place = this.#place();
    if (this.#finger && place?.anchor.kind === "end") place.anchor = this.#endAnchor(place, this.#top - this.#shift);
    this.#settleLater();
  };

  #settleLater(): void {
    if (!this.waits) return;
    clearTimeout(this.#settle);
    this.#settle = setTimeout(this.#requestFrame, STILL + 10);
  }

  #scrolled = (): void => {
    const place = this.#place();
    if (!place || !this.#scroller) return;
    let top = this.#scroller.scrollTop;
    // A phone can pull the list past its ends, and it then comes back by itself.
    if (this.waits) top = Math.max(0, Math.min(top, this.#scroller.scrollHeight - this.#scroller.clientHeight));
    if (this.#scroller.clientHeight !== Math.round(this.#height)) {
      // The size changed, and the browser moved the list for it before the observer could say so.
      // Nobody scrolled. The observer comes in the same frame, and puts the anchor back in its place.
      this.#top = top;
      return;
    }
    const moved = top - this.#top;
    if (Math.abs(moved) < 0.5) {
      this.#speed = 0;
      return;
    }
    this.#pulse?.scrolled();
    this.#top = top;
    this.#direction = moved < 0 ? -1 : 1;
    this.#speed = Math.abs(moved);
    this.#movedAt = performance.now();
    this.#settleLater();
    const seen = top - this.#shift;
    const left = this.#realEnd(place) - seen;
    if (place.anchor.kind === "row" && place.anchor.hold && left < 0) place.anchor = { ...this.#anchorAt(place, seen), hold: true };
    else place.anchor = left < (moved < 0 ? 1 : STICKY) ? this.#endAnchor(place, seen) : this.#anchorAt(place, seen);
    for (const listener of this.#moveListeners) listener();
    this.#requestFrame();
  };

  /** With another width, as when a phone is folded, only the rows in the page have heights that are sure. */
  #checkWidth(place: Place): void {
    if (place.width === this.#width) return;
    place.width = this.#width;
    const drawn = this.range.view === this.#view ? [...this.#rows.values()].filter((index) => place.measured.has(index)) : [];
    place.measured.clear();
    for (const index of drawn) place.measured.add(index);
  }

  #endAnchor(place: Place, top: number): Anchor {
    return this.waits ? { ...this.#anchorAt(place, top), follow: true } : { kind: "end" };
  }

  /** The first row in view that has its content, because its height will not jump. */
  #anchorAt({ heights, measured, folds }: Place, top: number): Extract<Anchor, { kind: "row" }> {
    const y = top - this.#above;
    const first = heights.at(y);
    let index = first;
    for (let at = folds.place(first), i = first; i < heights.size && heights.offset(i) < y + this.#height; i = folds.row(++at)) {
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
    const { anchor } = place;
    const before = anchor.kind === "row" ? place.heights.get(anchor.index) : 0;
    const { width } = place;
    for (const { target, borderBoxSize } of entries) {
      const box = borderBoxSize[0]!;
      if (target === this.#scroller) {
        this.#height = box.blockSize;
        this.#width = Math.min(metrics.widest, box.inlineSize - metrics.gutter);
        this.#checkWidth(place);
        changed = true;
        continue;
      }
      const index = this.#rows.get(target);
      if (index === undefined || this.range.view !== this.#view || !target.isConnected) continue;
      // A placeholder has the height we gave it. That is not news.
      if (!this.#view!.state.row(index) || place.folds.isHidden(index)) continue;
      place.measured.add(index);
      if (index < place.heights.size && place.heights.get(index) !== box.blockSize) {
        place.heights.set(index, box.blockSize);
        changed = true;
      }
    }
    // The top edge cuts through this row. Keep the same part of its text there.
    if (width !== place.width && anchor.kind === "row" && anchor.delta > 0 && before > 0) anchor.delta *= place.heights.get(anchor.index) / before;
    // This runs after layout and before paint, so a correction is never visible.
    this.layout();
    if (changed) this.#requestFrame();
  }
}
