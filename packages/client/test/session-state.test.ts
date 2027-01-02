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

  it("builds questions, and knows which one waits", () => {
    const { state } = empty();
    const fields = [{ key: "a", title: "A", description: "", required: true, type: "yes_no" as const, default: null }];
    const question = (seq: number, rowId: string): AdeEvent => ({ seq, ts: 0, kind: "question", rowId, message: "Which?", fields });
    for (const event of [question(1, "q1"), question(2, "q2")]) state.apply(event);
    expect(state.card).toMatchObject({ id: "q1", state: "open", fields, content: null });
    state.apply({ seq: 3, ts: 0, kind: "question_end", rowId: "q1", result: "answered", content: { a: true } });
    expect(state.row(0)).toMatchObject({ state: "answered", content: { a: true } });
    expect(state.card?.id).toBe("q2");
    state.apply({ seq: 4, ts: 0, kind: "question_end", rowId: "q2", result: "cancelled", content: null });
    expect(state.card).toBeUndefined();
    state.apply(question(5, "q3"));
    state.loadTail({ rows: [], seq: 9, rowCount: 3 });
    expect(state.card).toBeUndefined();
  });

  it("builds values and commands, and never forgets one that waits", () => {
    const { state } = empty();
    const secret = { kind: "secret", rowId: "s", name: "DATABASE_URL", reason: "to migrate", usedFor: null, environment: "development", project: "acme-api" } as const;
    const command = { kind: "command", rowId: "c", command: "pnpm db:migrate", names: ["DATABASE_URL"] as string[], environment: "development", folder: "", state: "waiting" } as const;
    const events: AdeEvent[] = [{ seq: 1, ts: 5, ...secret }, { seq: 2, ts: 5, ...command }, ...Array.from({ length: 400 }, (_, i): AdeEvent => ({ seq: i + 3, ts: 0, kind: "notice", rowId: `n${i}`, level: "info", text: "x" }))];
    for (const event of events) state.apply(event);
    state.trim(400, 200);
    expect([state.card, state.row(5)]).toMatchObject([{ type: "secret", state: "waiting", project: "acme-api", savedFor: null }, undefined]);
    // A saved copy of the end has them too, and so has an answer of the server.
    const saved = state.tail();
    expect([saved.rows.length, saved.open?.map(({ id }) => id)]).toEqual([100, ["s", "c"]]);
    const again = empty().state;
    again.loadTail(saved);
    expect(again.card?.id).toBe("s");
    again.apply({ seq: 403, ts: 0, kind: "secret_end", rowId: "s", state: "saved", savedFor: { allProjects: true, environment: null } });
    expect([again.row(0), again.card?.id]).toMatchObject([{ state: "saved", savedFor: { allProjects: true, environment: null } }, "c"]);
    again.apply({ seq: 404, ts: 0, kind: "command_start", rowId: "c" });
    expect([again.row(1), again.card]).toMatchObject([{ state: "running" }, undefined]);
    again.apply({ seq: 405, ts: 0, kind: "command_end", rowId: "c", state: "done", exitCode: 0, ms: 90, hidden: 1 });
    expect(again.row(1)).toMatchObject({ state: "done", exitCode: 0, ms: 90, hidden: 1 });
    expect(again.tail().open).toBeUndefined();
  });

  it("follows a command on another server", () => {
    const { state } = empty();
    const server = { machine: "m", name: "mac-mini", stage: "sends", session: null } as const;
    state.apply({ seq: 1, ts: 5, kind: "command", rowId: "c", command: "make", names: [], environment: "development", folder: "", state: "running", server });
    const code = { commit: "abc", uncommitted: 2, leftOut: [".env"], more: 0 };
    state.apply({ seq: 2, ts: 6, kind: "command_away", rowId: "c", stage: "waits", session: "s-9", code });
    state.apply({ seq: 3, ts: 7, kind: "command_away", rowId: "c", stage: "runs", session: null, code: null });
    // What is known stays.
    expect([state.row(0), state.card]).toMatchObject([{ server: { name: "mac-mini", stage: "runs", session: "s-9" }, code }, undefined]);
    state.apply({ seq: 4, ts: 8, kind: "command_end", rowId: "c", state: "cancelled", exitCode: null, ms: null, hidden: 0, problem: "Could not check how it ended" });
    expect(state.row(0)).toMatchObject({ state: "cancelled", problem: "Could not check how it ended" });
    state.apply({ seq: 5, ts: 9, kind: "command", rowId: "w", command: "text", names: [], environment: "development", folder: "", state: "waiting", write: "a.txt", code });
    expect([state.row(1), state.card?.id]).toMatchObject([{ write: "a.txt" }, "w"]);
  });

  it("follows a task of a helper", () => {
    const { state } = empty();
    const helper = { title: "Write a benchmark", agent: "a", name: "Pretend", model: null, session: null, begins: null, waits: false, withheld: false, work: null };
    state.apply({ seq: 1, ts: 5, kind: "command", rowId: "c", command: "task", names: [], environment: "development", folder: "", state: "running", helper });
    const code = { commit: "abc", uncommitted: 0, leftOut: [".env"], more: 0 };
    state.apply({ seq: 2, ts: 6, kind: "command_away", rowId: "c", stage: "runs", session: null, code });
    expect(state.row(0)).toMatchObject({ helper, code });
    expect(state.row(0)).not.toHaveProperty("server");
    state.apply({ seq: 3, ts: 7, kind: "helper", rowId: "c", helper: { ...helper, session: "s-9", waits: true } });
    expect(state.row(0)).toMatchObject({ code, helper: { session: "s-9", waits: true } });
  });

  it("builds approvals and notices, and changes the target of a tool", () => {
    const { state } = empty();
    const options = [{ id: "y", name: "Yes", kind: "allow_once" as const }];
    const ask = { kind: "ask", title: "Run a command", detail: "ls", detailBytes: 2, options } as const;
    const events: AdeEvent[] = [
      { seq: 1, ts: 0, kind: "tool_start", rowId: "t", verb: "Use", target: "Terminal" },
      { seq: 2, ts: 0, kind: "tool_update", rowId: "t", verb: "Run", target: "ls" },
      { seq: 3, ts: 0, rowId: "a", ...ask },
      { seq: 4, ts: 0, rowId: "b", ...ask },
      { seq: 5, ts: 0, kind: "ask_end", rowId: "a", answer: "y" },
      { seq: 6, ts: 0, kind: "ask_end", rowId: "b", answer: null },
      { seq: 7, ts: 0, kind: "notice", rowId: "n", level: "info", text: "Stopped" },
      { seq: 8, ts: 0, rowId: "c", ...ask },
    ];
    for (const event of events) state.apply(event);
    expect(state.row(0)).toMatchObject({ verb: "Run", target: "ls", state: "running" });
    expect(state.row(1)).toMatchObject({ state: "answered", answer: "y", options });
    expect(state.row(2)).toMatchObject({ state: "cancelled", answer: null });
    expect(state.row(3)).toMatchObject({ type: "notice", level: "info", text: "Stopped" });
    // After a reset, only the open approval may have changed.
    state.loadTail({ rows: [], seq: 20, rowCount: 5 });
    expect([1, 2, 3, 4].map((i) => state.row(i) !== undefined)).toEqual([true, true, true, false]);
  });

  it("knows the approval that waits the longest, and never forgets one", () => {
    const { state } = empty();
    const ask = { kind: "ask", title: "Run a command", detail: "ls", detailBytes: 2, options: [] } as const;
    let seq = 0;
    const add = (event: object) => state.apply({ seq: ++seq, ts: 0, ...event } as AdeEvent);
    expect(state.ask).toBeUndefined();
    for (const rowId of ["a", "b"]) add({ rowId, ...ask });
    for (let i = 0; i < 3_000; i++) add({ kind: "notice", rowId: `n${i}`, level: "info", text: "x" });
    state.trim(100, 2_900);
    expect(state.ask?.id).toBe("a");
    // What is saved has both, although they are far above its end.
    expect(state.tail(10).open?.map(({ id }) => id)).toEqual(["a", "b"]);
    add({ kind: "ask_end", rowId: "a", answer: "y" });
    expect(state.ask?.id).toBe("b");
    add({ kind: "ask_end", rowId: "b", answer: null });
    expect(state.ask).toBeUndefined();
  });

  it("knows the app of a tool, how long it took, and what waits for an answer", () => {
    const { state } = empty();
    const app = { account: "a-1", name: "Linear", tool: "get_issue" };
    state.apply({ seq: 1, ts: 0, kind: "tool_start", rowId: "t", verb: "Use", target: "get_issue of Linear", app });
    state.apply({ seq: 2, ts: 0, kind: "ask", rowId: "a", title: "Use", detail: "", detailBytes: 0, options: [], tool: "t" });
    state.apply({ seq: 3, ts: 0, kind: "tool_end", rowId: "t", ok: true, result: "", ms: 600, preview: "", outputBytes: 0 });
    expect([state.row(0), state.row(1)]).toMatchObject([{ app, ms: 600 }, { tool: "t" }]);
    state.apply({ seq: 4, ts: 0, kind: "tool_update", rowId: "t", verb: "Run", target: "ls" });
    expect(state.row(0)).not.toHaveProperty("app");
  });

  it("takes what an agent says about a compaction after its end", () => {
    const { state } = empty();
    const end = (seq: number, compaction: object) => state.apply({ seq, ts: 0, kind: "tool_end", rowId: "c", ok: true, result: "", preview: "", outputBytes: 0, compaction });
    state.apply({ seq: 1, ts: 0, kind: "tool_start", rowId: "c", verb: "Compact", target: "context", compaction: { before: 9 } });
    expect(state.row(0)).toMatchObject({ type: "tool", state: "running", compaction: { before: 9 } });
    end(2, { before: 9 });
    end(3, { before: 9, after: 2 });
    expect(state.row(0)).toMatchObject({ state: "ok", compaction: { before: 9, after: 2 } });
    expect(state.rowCount).toBe(1);
  });

  it("has a row for a page of the agent, without its HTML", () => {
    const state = new SessionState("s", 500);
    state.apply({ seq: 1, ts: 0, kind: "page", rowId: "p", title: "Times", height: 200 });
    expect(state.row(0)).toEqual({ id: "p", index: 0, firstSeq: 1, lastSeq: 1, ts: 0, type: "page", title: "Times", height: 200 });
  });

  it("knows a thought, and keeps that when it ends", () => {
    const { state } = empty();
    state.apply({ seq: 1, ts: 0, kind: "tool_start", rowId: "t", verb: "Think", target: "", thought: true });
    expect(state.row(0)).toMatchObject({ type: "tool", state: "running", thought: true });
    state.apply({ seq: 2, ts: 0, kind: "tool_end", rowId: "t", ok: true, result: "", ms: 12_000, preview: "", outputBytes: 31 });
    expect(state.row(0)).toMatchObject({ state: "ok", thought: true, ms: 12_000, outputBytes: 31 });
  });

  it("builds images and plans, and never counts a row twice", () => {
    const image = (id: string) => ({ id, type: "image/png" as const, width: 1, height: 1, bytes: 1, name: id });
    const state = new SessionState("s", 1_000);
    state.loadTail({ rows: [], seq: 0, rowCount: 50, plan: null });
    const entries = (status: "pending" | "completed") => [{ text: "Write it", status }];
    state.apply({ seq: 1, ts: 1, kind: "image", rowId: "i", index: 50, image: image("a") });
    state.apply({ seq: 2, ts: 1, kind: "image", rowId: "i", index: 50, image: image("b") });
    state.apply({ seq: 3, ts: 1, kind: "plan", rowId: "p", index: 51, entries: entries("pending") });
    state.apply({ seq: 4, ts: 1, kind: "plan", rowId: "p", index: 51, entries: entries("completed") });
    expect(state.rowCount).toBe(52);
    expect(state.row(50)).toMatchObject({ type: "images", images: [{ id: "a" }, { id: "b" }] });
    expect(state.row(51)).toMatchObject({ type: "plan", entries: entries("completed") });
    // These rows are not in memory.
    state.apply({ seq: 5, ts: 1, kind: "plan", rowId: "old", index: 7, entries: entries("pending") });
    state.apply({ seq: 6, ts: 1, kind: "image", rowId: "older", index: 3, image: image("c") });
    expect(state.rowCount).toBe(52);
    expect(state.plan).toEqual(entries("pending"));
    state.apply({ seq: 7, ts: 1, kind: "status", status: "done" });
    expect(state.plan).toBeNull();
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

describe("going back to an earlier message", () => {
  const back = (seq: number, row: number): AdeEvent => ({ seq, ts: 0, kind: "back", rowId: `r${row}`, row });
  const user = (seq: number, rowId: string): AdeEvent => ({ seq, ts: 0, kind: "user", rowId, text: rowId });

  it("forgets the message and all after it", () => {
    const { state } = empty();
    state.loadTail({ rows: range(0, 6), seq: 12, rowCount: 6, back: 0 });
    state.takeChanges();
    expect(state.apply(back(13, 4))).toBe("applied");
    expect(state.rowCount).toBe(4);
    expect(state.row(4)).toBeUndefined();
    expect(state.row(3)).toBeDefined();
    expect(state.back).toBe(13);
    expect(state.takeChanges()).toEqual({ rows: [4, 5], count: true });
    state.apply(user(14, "new"));
    expect(state.row(4)).toMatchObject({ id: "new", type: "user" });
    // The one that was there is gone for good.
    state.apply(delta(15, "r4", "late"));
    expect(state.row(4)).toMatchObject({ id: "new" });
  });

  it("does not take rows from before it", () => {
    const { state } = empty();
    state.loadTail({ rows: range(0, 2), seq: 400, rowCount: 200, back: 0 });
    state.apply(back(401, 50));
    for (let i = 0; i < 10; i++) state.apply(user(402 + i, `new${i}`));
    state.trim(0, 0);
    // The answer was on its way when the user went back.
    expect(state.addPage({ seq: 400, rows: range(48, 53) })).toBe(false);
    expect(state.row(49)).toMatchObject({ id: "r49" });
    expect(state.row(50)).toMatchObject({ id: "new0" });
  });

  it("keeps nothing when it missed it", () => {
    const { state } = empty();
    state.loadTail({ rows: range(0, 100), seq: 200, rowCount: 100, back: 0 });
    // By now, the session is as long as it was.
    const rows = Array.from({ length: 50 }, (_, i) => text(100 + i, { id: `new${i}`, firstSeq: 300 + i, lastSeq: 300 + i } as Partial<Row>));
    state.loadTail({ rows, seq: 400, rowCount: 150, back: 250 });
    expect(state.row(80)).toBeUndefined();
    expect(state.addPage({ seq: 240, rows: range(0, 100) })).toBe(false);
    expect(state.row(80)).toBeUndefined();
    expect(state.addPage({ seq: 400, rows: range(0, 100) })).toBe(true);
    expect(state.tail().back).toBe(250);
  });
});
