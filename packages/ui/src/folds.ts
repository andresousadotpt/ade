import type { Runs, Turn } from "@ade/client";

/** A finished turn hides its work only when that saves more than this many rows. */
const LEAST = 3;

/** The line of a finished turn. It stands at the top of row `line`, above what that row shows. */
export type Fold = { turn: Turn; line: number; open: boolean };

const NO_RUNS: Runs = [];

/** The rows of a turn that go away when it is folded. */
export function hiddenRuns({ start, end, keep }: Turn): Runs {
  const runs: Runs = [];
  let from = start;
  for (const row of [...keep, end! + 1].sort((a, b) => a - b)) {
    if (row > from) runs.push([from, Math.min(row, end! + 1)]);
    from = Math.max(from, row + 1);
  }
  return runs;
}

const length = (runs: Runs) => runs.reduce((sum, [from, to]) => sum + to - from, 0);

/** Which rows are hidden. Without folds, a place in the list is the same as an index. */
export class Folds {
  /** By the row that the line stands in. */
  readonly lines = new Map<number, Fold>();
  /** Rows that take no space, in order. Never the row of a line. */
  readonly runs: Runs = NO_RUNS;
  /** Rows that show only a line and nothing of their own. */
  readonly bare = new Set<number>();
  /** Hidden rows before each run, and then all of them. */
  #before: number[] = [0];

  /** `folds` says if a finished turn is folded, open, or shown without a line. Turns whose rows did not all arrive wait. */
  constructor(turns: readonly Turn[] = [], size = 0, folds: (turn: Turn) => "folded" | "open" | "whole" = () => "folded") {
    let next = 0;
    for (const turn of turns) {
      // Turns never lie in each other.
      if (turn.end === null || turn.end >= size || turn.start < next) continue;
      next = turn.end + 1;
      const state = folds(turn);
      if (state === "whole") continue;
      const hidden = hiddenRuns(turn);
      if (length(hidden) <= LEAST) continue;
      // Below the message of the user, also when what comes next is always visible. A turn that was tried again has no message.
      const line = turn.keep.includes(turn.start) ? turn.start + 1 : turn.start;
      this.lines.set(line, { turn, line, open: state === "open" });
      if (state === "open") continue;
      if (this.runs === NO_RUNS) this.runs = [];
      for (let [from, to] of hidden) {
        if (from === line) {
          this.bare.add(line);
          from++;
        }
        if (from >= to) continue;
        this.runs.push([from, to]);
        this.#before.push(this.#before.at(-1)! + to - from);
      }
    }
  }

  /** The number of runs that start at or before a row. */
  #upTo(row: number): number {
    let low = 0;
    let high = this.runs.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (this.runs[middle]![0] <= row) low = middle + 1;
      else high = middle;
    }
    return low;
  }

  isHidden(row: number): boolean {
    const run = this.runs[this.#upTo(row) - 1];
    return run !== undefined && row < run[1];
  }

  /** How many visible rows come before this one. */
  place(row: number): number {
    const n = this.#upTo(row);
    if (n === 0) return row;
    return row - this.#before[n - 1]! - Math.min(row, this.runs[n - 1]![1]) + this.runs[n - 1]![0];
  }

  /** The visible row at a place. */
  row(place: number): number {
    let low = 0;
    let high = this.runs.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (this.runs[middle]![0] - this.#before[middle]! <= place) low = middle + 1;
      else high = middle;
    }
    return place + this.#before[low]!;
  }

  /** The visible parts from `start` to `end`. */
  visible(start: number, end: number): Runs {
    const parts: Runs = [];
    let from = start;
    for (let i = Math.max(0, this.#upTo(start) - 1); i < this.runs.length && this.runs[i]![0] < end; i++) {
      const [hidden, to] = this.runs[i]!;
      if (to <= from) continue;
      if (hidden > from) parts.push([from, hidden]);
      from = to;
    }
    if (from < end) parts.push([from, end]);
    return parts;
  }

  /** It stays visible in a turn that is folded. */
  isKept(row: number): boolean {
    const line = this.lines.get(this.lineOf(row));
    return line !== undefined && !line.open;
  }

  /** The line of the turn that hides this row. */
  lineOf(row: number): number {
    for (const { line, turn } of this.lines.values()) if (row >= turn.start && row <= turn.end!) return line;
    return row;
  }
}

const HOUR = 3_600_000;
const MINUTE = 60_000;

/** "21 min", "1 h 5 min" or "40 s". */
export function duration(ms: number): string {
  if (ms < MINUTE) return `${Math.max(1, Math.round(ms / 1_000))} s`;
  const minutes = Math.round(ms / MINUTE);
  if (ms < HOUR && minutes < 60) return `${minutes} min`;
  return minutes % 60 === 0 ? `${minutes / 60} h` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

const count = (n: number, one: string) => (n === 1 ? `1 ${one}` : `${n.toLocaleString("en")} ${one}s`);

/** "64 steps, 8 images", without what is zero. */
export const workWords = ({ steps, images }: Turn): string => [steps > 0 && count(steps, "step"), images > 0 && count(images, "image")].filter(Boolean).join(", ");
