import type { Turn } from "@ade/client";
import { describe, expect, it } from "vitest";
import { duration, Folds, hiddenRuns, keyOf, seconds, workWords } from "../src/folds.ts";

const turn = (start: number, end: number | null, keep: number[], part: Partial<Turn> = {}): Turn => ({ start, end, keep, startedAt: 0, endedAt: 1, steps: 2, images: 0, ...part });

describe("folding", () => {
  it("hides everything but what is kept", () => {
    expect(hiddenRuns(turn(10, 20, [10, 15, 20]))).toEqual([[11, 15], [16, 20]]);
    expect(hiddenRuns(turn(10, 20, [20, 11, 10]))).toEqual([[12, 20]]);
    expect(hiddenRuns(turn(3, 6, []))).toEqual([[3, 7]]);
    expect(hiddenRuns(turn(3, 2, []))).toEqual([]);
  });

  it("leaves out a turn that lies in another one", () => {
    const folds = new Folds([turn(0, 10, []), turn(5, 20, []), turn(11, 20, [])], 30);
    expect([...folds.lines.keys()]).toEqual([0, 11]);
  });

  it("changes nothing without turns", () => {
    const none = new Folds();
    for (const i of [-3, 0, 7, 20_000]) expect([none.place(i), none.row(i), none.isHidden(i)]).toEqual([i, i, false]);
    expect(none.visible(4, 90)).toEqual([[4, 90]]);
  });

  it("puts the line below the user's message, or first after another try", () => {
    const folds = new Folds([turn(0, 9, [0, 1, 9]), turn(10, 13, [10, 13]), turn(14, 20, [20]), turn(21, null, [21])], 30);
    // The second one would save only two rows.
    expect([...folds.lines.keys()]).toEqual([1, 14]);
    expect(folds.runs).toEqual([[2, 9], [15, 20]]);
    expect([...folds.bare]).toEqual([14]);
    expect(folds.lineOf(5)).toBe(1);
  });

  it("waits for rows that have not arrived, and keeps an open one open", () => {
    expect(new Folds([turn(0, 9, [0, 9])], 9).lines.size).toBe(0);
    const open = new Folds([turn(0, 9, [0, 9])], 10, () => "open");
    expect([open.lines.get(1)?.open, open.runs.length]).toEqual([true, 0]);
    expect(new Folds([turn(0, 9, [0, 9])], 10, () => "whole").lines.size).toBe(0);
  });

  it("makes one line of small steps, in a running turn and in one that is not folded", () => {
    const small = [{ start: 2, end: 5, ms: 14_000 }, { start: 8, end: 10, ms: 40 }];
    const folds = new Folds([turn(0, null, [], { small })], 12);
    expect([folds.runs, [...folds.lines.keys()], [...folds.bare]]).toEqual([[[3, 6], [9, 11]], [2, 8], [2, 8]]);
    expect([folds.lineOf(4), folds.lineOf(6), folds.isKept(2)]).toEqual([2, 6, false]);
    // The second one waits for its last row.
    expect([...new Folds([turn(0, null, [], { small })], 10).lines.keys()]).toEqual([2]);
    const open = new Folds([turn(0, null, [], { small })], 12, undefined, (key) => key === keyOf(folds.lines.get(2)!));
    expect([open.runs, open.lines.get(2)?.open]).toEqual([[[9, 11]], true]);
    const ended = (state: "folded" | "open" | "whole") => new Folds([turn(0, 11, [0, 11], { small })], 12, () => state);
    expect([ended("whole").runs.length, ended("folded").runs, ended("open").runs]).toEqual([2, [[2, 11]], []]);
  });

  it("agrees with counting", () => {
    const turns: Turn[] = [];
    let seed = 5;
    const random = (n: number) => (seed = (seed * 48_271) % 2_147_483_647) % n;
    let size = 3;
    while (size < 900) {
      const start = size;
      const end = start + random(60);
      turns.push(turn(start, end, [start, end, ...Array.from({ length: random(4) }, () => start + random(end - start + 1))]));
      size = end + 1 + random(3);
    }
    const folds = new Folds(turns, size);
    const hidden = new Set(folds.runs.flatMap(([from, to]) => Array.from({ length: to - from }, (_, i) => from + i)));
    const visible = Array.from({ length: size }, (_, i) => i).filter((i) => !hidden.has(i));
    expect(hidden.size).toBeGreaterThan(300);
    for (let i = 0; i < size; i++) {
      expect(folds.isHidden(i)).toBe(hidden.has(i));
      expect(folds.place(i)).toBe(visible.filter((row) => row < i).length);
    }
    visible.forEach((row, place) => expect(folds.row(place)).toBe(row));
    for (let i = 0; i < 50; i++) {
      const from = random(size);
      const to = from + random(200);
      const parts = folds.visible(from, to).flatMap(([a, b]) => Array.from({ length: b - a }, (_, n) => a + n));
      expect(parts.filter((row) => row < size)).toEqual(visible.filter((row) => row >= from && row < to));
    }
  });

  it("says how long and how much", () => {
    expect([400, 40_000, 21 * 60_000, 3_599_999, 3_600_000, 3_900_000].map(duration)).toEqual(["1 s", "40 s", "21 min", "1 h", "1 h", "1 h 5 min"]);
    expect([100, 4_120, 9_949, 9_950, 14_200].map(seconds)).toEqual(["0.1 s", "4.1 s", "9.9 s", "10 s", "14 s"]);
    expect(workWords(turn(0, 1, [], { steps: 64, images: 8 }))).toBe("64 steps, 8 images");
    expect(workWords(turn(0, 1, [], { steps: 1, images: 0 }))).toBe("1 step");
  });
});
