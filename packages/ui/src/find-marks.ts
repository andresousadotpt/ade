import { asQuestion, placesOf, type Question } from "./fold-text.ts";

/** One place where the text is: in a row, and there the one with this number, or its output. */
export type Spot = { row: number; nth: number; output: boolean };

/** The server does not search in these words of ADE. */
const OURS = ".fold-line, .since, .verb, .result, .effect, .ask-options, .ask-note, .said-comments h4, .compaction, .compaction-why, .compacting, button:not(.tool-line, .chip)";
/** Words in two of these never belong together. */
const BLOCKS = "p, li, pre, td, th, h1, h2, h3, h4, h5, h6, div, dt, dd, button, section, .target";
/** An output has this long to arrive. */
const PATIENCE = 2_000;

/** All places in an element, with those of its output apart. */
function rangesIn(row: Element, question: Question): { shown: Range[]; output: Range[] } {
  const found = { shown: [] as Range[], output: [] as Range[] };
  let nodes: Text[] = [];
  let block: Element | null = null;
  const finish = () => {
    if (nodes.length === 0) return;
    const ranges = block?.closest(".output") ? found.output : found.shown;
    const places = placesOf(question, nodes.map((node) => node.data).join(""));
    const point = (at: number, isEnd: boolean): [Text, number] => {
      for (const node of nodes) {
        if (at < node.length || (isEnd && at === node.length)) return [node, at];
        at -= node.length;
      }
      return [nodes.at(-1)!, nodes.at(-1)!.length];
    };
    for (const [start, end] of places) {
      const range = document.createRange();
      range.setStart(...point(start, false));
      range.setEnd(...point(end, true));
      ranges.push(range);
    }
    nodes = [];
  };
  const walker = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
    const parent = node.parentElement!;
    if (parent.closest(OURS)) continue;
    const next = parent.closest(BLOCKS);
    if (next !== block) finish();
    block = next;
    nodes.push(node);
  }
  finish();
  return found;
}

type Seen = ReturnType<typeof rangesIn>;

/**
 * Marks the text in the rows that are in the page. The marks are not elements, so React does not
 * notice them. Rows come and go while the user scrolls, and only the new ones are read again.
 */
export class FindMarks {
  #rows: HTMLElement;
  #observer: MutationObserver;
  #question: Question = { text: "", signs: false };
  #seen = new Map<Element, Seen>();
  #spot: Spot | undefined;
  /** The spot is not on screen yet. */
  #wanted: { until: number; clicked: boolean } | undefined;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #show: (row: number, place: DOMRect) => void;
  #missing: (missing: boolean) => void;

  /** `show` brings a part of a row into view. `missing` says whether the current place can be marked. */
  constructor(rows: HTMLElement, show: (row: number, place: DOMRect) => void, missing: (missing: boolean) => void) {
    this.#rows = rows;
    this.#show = show;
    this.#missing = missing;
    this.#observer = new MutationObserver((records) => this.#changed(records));
    this.#observer.observe(rows, { subtree: true, childList: true, characterData: true });
  }

  /** What is marked, and which of them is the current one. */
  set(words: string, spot: Spot | undefined, go: boolean): void {
    const question = asQuestion(words);
    if (question.text !== this.#question.text || question.signs !== this.#question.signs) this.#seen.clear();
    this.#question = question;
    this.#spot = spot;
    clearTimeout(this.#timer);
    this.#wanted = spot && go ? { until: performance.now() + PATIENCE, clicked: false } : undefined;
    if (this.#wanted) this.#timer = setTimeout(() => this.#draw(), PATIENCE + 10);
    this.#missing(false);
    this.#draw();
  }

  dispose(): void {
    this.#observer.disconnect();
    clearTimeout(this.#timer);
    this.#line(undefined);
    CSS.highlights.delete("find");
    CSS.highlights.delete("find-now");
  }

  #changed(records: MutationRecord[]): void {
    for (const { target } of records) {
      const element = target instanceof Element ? target : target.parentElement;
      const row = element?.closest(".row");
      if (row) this.#seen.delete(row);
    }
    this.#draw();
  }

  /** Runs after React drew and before the browser paints. */
  #draw(): void {
    if (this.#question.text === "") {
      CSS.highlights.delete("find");
      CSS.highlights.delete("find-now");
      return this.#line(undefined);
    }
    const all = new Highlight();
    const rows = new Set(this.#rows.children);
    for (const row of this.#seen.keys()) if (!rows.has(row)) this.#seen.delete(row);
    for (const row of rows) {
      let seen = this.#seen.get(row);
      if (!seen) this.#seen.set(row, (seen = rangesIn(row, this.#question)));
      for (const range of seen.shown) all.add(range);
      for (const range of seen.output) all.add(range);
    }
    CSS.highlights.set("find", all);
    this.#drawSpot();
  }

  #drawSpot(): void {
    const spot = this.#spot;
    const row = spot && this.#rows.querySelector<HTMLElement>(`:scope > .row[data-index="${spot.row}"]`);
    const seen = row && this.#seen.get(row);
    // The server counts in the text as it was written, which can have more of them than the page.
    const range = seen && (spot.output ? seen.output[0] : seen.shown[Math.min(spot.nth, seen.shown.length - 1)]);
    const now = new Highlight(...(range ? [range] : []));
    now.priority = 1;
    CSS.highlights.set("find-now", now);
    this.#line(range ? undefined : (row ?? undefined));
    const wanted = this.#wanted;
    if (!wanted || !row || row.ariaBusy !== null) return;
    if (range) {
      this.#wanted = undefined;
      const box = range.startContainer.parentElement!.closest("pre");
      if (box) inBox(box, range);
      this.#show(spot!.row, range.getBoundingClientRect());
      return this.#missing(false);
    }
    const line = row.querySelector<HTMLElement>(":is(.tool-line, .compaction button)[aria-expanded=false]");
    if (spot!.output && line && !wanted.clicked) {
      wanted.clicked = true;
      // Later, because React may be drawing now.
      queueMicrotask(() => line.click());
    } else if (!spot!.output || performance.now() > wanted.until) {
      this.#wanted = undefined;
      this.#show(spot!.row, row.getBoundingClientRect());
      this.#missing(true);
    }
  }

  /** For a place that cannot be marked. */
  #line(row: HTMLElement | undefined): void {
    for (const other of this.#rows.querySelectorAll<HTMLElement>(":scope > [data-found]")) if (other !== row) delete other.dataset.found;
    if (row) row.dataset.found = "";
  }
}

/** Scrolls inside a box with an output, and nothing around it. */
function inBox(box: HTMLElement, range: Range): void {
  const place = range.getBoundingClientRect();
  const frame = box.getBoundingClientRect();
  if (place.top < frame.top || place.bottom > frame.bottom) box.scrollTop += place.top - frame.top - box.clientHeight / 3;
  if (place.left < frame.left || place.right > frame.right) box.scrollLeft += place.left - frame.left - box.clientWidth / 3;
}
