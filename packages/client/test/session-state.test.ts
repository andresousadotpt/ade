import { describe, expect, it } from "vitest";
import type { AdeEvent, Row } from "../src/protocol.ts";
import { SessionState } from "../src/session-state.ts";
import { Ledger } from "../src/stats.ts";

const text = (index: number, extra: Partial<Row> = {}): Row =>
  ({ id: `r${index}`, index, firstSeq: index * 2 + 1, lastSeq: index * 2 + 2, ts: 0, type: "text", text: `row ${index}`, done: true, ...extra }) as Row;
const range = (from: number, to: number) => Array.from({ length: to - from }, (_, i) => text(from + i));
const delta = (seq: number, rowId: string, t: string): AdeEvent => ({ seq, ts: 0, kind: "text_delta", rowId, text: t });

function empty(maxRows = 1_000) {
  const ledger = new Ledger();
  const state = new SessionState("s", maxRows, ledger);
  state.loadTail({ rows: [], seq: 0, rowCount: 0 });
  return { state, ledger };
}

describe("folding events into rows", () => {
  it("builds each kind of row", () => {
    const { state } = empty();
    const events: AdeEvent[] = [
      { seq: 1, ts: 1, kind: "user", rowId: "a", text: "Olá, 日本 👩‍💻" },
      { seq: 2, ts: 2, kind: "text_start", rowId: "b" },
      delta(3, "b", "Hel"),
      { seq: 4, ts: 4, kind: "status", status: "running" },
      delta(5, "b", "lo"),
      { seq: 6, ts: 6, kind: "tool_start", rowId: "c", verb: "Ran", target: "pnpm test" },
      { seq: 7, ts: 7, kind: "text_end", rowId: "b" },
      { seq: 8, ts: 8, kind: "tool_end", rowId: "c", ok: false, result: "exit 1", preview: "no", outputBytes: 9 },
    ];
    expect(events.map((e) => state.apply(e))).toEqual(Array(8).fill("applied"));
    expect(state.rowCount).toBe(3);
    expect(state.row(0)).toMatchObject({ type: "user", text: "Olá, 日本 👩‍💻", index: 0 });
    expect(state.row(1)).toMatchObject({ type: "text", text: "Hello", done: true, firstSeq: 2, lastSeq: 7 });
    expect(state.row(2)).toMatchObject({ type: "tool", state: "failed", result: "exit 1", outputBytes: 9 });
  });

  it("makes a new object only for the row that changed", () => {
    const { state } = empty();
    state.apply({ seq: 1, ts: 0, kind: "user", rowId: "a", text: "x" });
    state.apply({ seq: 2, ts: 0, kind: "text_start", rowId: "b" });
    state.takeChanges();
    const [a, b] = [state.row(0), state.row(1)];
    state.apply(delta(3, "b", "y"));
    expect(state.row(0)).toBe(a);
    expect(state.row(1)).not.toBe(b);
    expect(state.takeChanges()).toEqual({ rows: [1], count: false });
  });

  it("ignores repeats and refuses gaps", () => {
    const { state, ledger } = empty();
    state.apply({ seq: 1, ts: 0, kind: "text_start", rowId: "a" });
    state.apply(delta(2, "a", "one"));
    expect(state.apply(delta(2, "a", "one"))).toBe("ignored");
    expect(state.apply(delta(4, "a", "three"))).toBe("gap");
    expect(state.lastSeq).toBe(2);
    expect(state.apply(delta(3, "a", "two"))).toBe("applied");
    expect(state.apply(delta(4, "a", "three"))).toBe("applied");
    expect(state.row(0)).toMatchObject({ text: "onetwothree" });
    expect(ledger).toMatchObject({ gaps: 0, duplicates: 0 });
  });

  it("has a ledger that would notice a broken filter", () => {
    const ledger = new Ledger();
    ledger.rebase("s", 10);
    ledger.folded("s", 11);
    ledger.folded("s", 11);
    ledger.folded("s", 15);
    expect(ledger).toMatchObject({ gaps: 3, duplicates: 1 });
  });
});

describe("pages and memory", () => {
  it("does not add text twice when a page is newer than the state", () => {
    const { state } = empty();
    state.loadTail({ rows: [], seq: 10, rowCount: 1 });
    state.addPage({ rows: [text(0, { firstSeq: 9, lastSeq: 12, text: "abc", done: false } as Partial<Row>), text(1)] });
    expect(state.row(1)).toBeUndefined(); // Its own events will create it.
    state.apply(delta(11, "r0", "b"));
    state.apply(delta(12, "r0", "c"));
    state.apply(delta(13, "r0", "d"));
    expect(state.row(0)).toMatchObject({ text: "abcd" });
  });

  it("refuses a page row that missed an event on the way", () => {
    const { state } = empty();
    state.loadTail({ rows: [], seq: 10, rowCount: 1 });
    const end = state.beginRequest();
    state.apply(delta(11, "r0", "b"));
    expect(state.addPage({ rows: [text(0, { lastSeq: 10, text: "a" } as Partial<Row>)] })).toBe(false);
    expect(state.row(0)).toBeUndefined();
    end();
    expect(state.addPage({ rows: [text(0, { lastSeq: 11, text: "ab" } as Partial<Row>)] })).toBe(true);
    expect(state.row(0)).toMatchObject({ text: "ab" });
  });

  it("keeps rows near the reader and at the end, and forgets the rest", () => {
    const state = new SessionState("s", 500);
    state.loadTail({ rows: range(19_900, 20_000), seq: 40_000, rowCount: 20_000 });
    for (let page = 0; page < 40; page++) {
      state.addPage({ rows: range(page * 100, page * 100 + 100) });
      state.trim(page * 100 + 50);
      expect(state.rowsInMemory).toBeLessThanOrEqual(500);
      expect(state.row(page * 100 + 50)).toBeDefined();
    }
    expect(state.row(0)).toBeUndefined();
    expect(state.row(19_950)).toBeDefined();
  });

  it("keeps finished rows but not growing ones after a reset", () => {
    const state = new SessionState("s", 1_000);
    state.loadTail({ rows: [...range(0, 5), text(5, { done: false } as Partial<Row>)], seq: 12, rowCount: 6 });
    state.loadTail({ rows: range(2_900, 3_000), seq: 6_000, rowCount: 3_000 });
    expect(state.row(4)).toBeDefined();
    expect(state.row(5)).toBeUndefined();
    expect(state).toMatchObject({ lastSeq: 6_000, rowCount: 3_000 });
  });

  it("starts again when the server has older data", () => {
    const state = new SessionState("s", 1_000);
    state.loadTail({ rows: range(0, 50), seq: 100, rowCount: 50 });
    state.loadTail({ rows: range(0, 2), seq: 4, rowCount: 2 });
    expect(state.rowsInMemory).toBe(2);
  });

  it("saves only an unbroken end", () => {
    const state = new SessionState("s", 1_000);
    state.loadTail({ rows: range(190, 200), seq: 400, rowCount: 200 });
    state.addPage({ rows: range(0, 100) });
    expect(state.tail().rows.map((r) => r.index)).toEqual([190, 191, 192, 193, 194, 195, 196, 197, 198, 199]);
  });
});
