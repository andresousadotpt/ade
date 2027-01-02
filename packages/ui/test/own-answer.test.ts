import type { AskRow, CardRow, Session } from "@ade/client";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { canSettle } from "../src/session-list.ts";

// What the field for messages is for on a phone. docs/phone.md is the contract.

const held = vi.hoisted(() => ({ ask: undefined as unknown, card: undefined as unknown, question: undefined as unknown, ready: true, phone: true, answers: [] as string[][] }));
vi.mock("../src/core.ts", () => ({
  entry: { get phone() { return held.phone; } },
  client: {
    ask: () => held.ask, card: () => held.card, question: () => held.question, canAnswer: () => held.ready, requestFrame() {},
    answer: (...all: string[]) => void held.answers.push(all),
  },
}));
const { aimNow, firstHere, giveOwn, isInstead, refuse, sawAsk, takesOwn } = await import("../src/own-answer.ts");

const ask = (id: string, index: number, ...kinds: string[]) => ({ type: "ask", id, index, state: "open", options: kinds.map((kind) => ({ id: `${kind} of ${id}`, name: kind, kind })) }) as unknown as AskRow;
const question = (index: number) => ({ type: "question", id: "q", index, state: "open" }) as unknown as CardRow;

beforeEach(() => void sawAsk("s", "a"));
beforeEach(() => Object.assign(held, { ask: undefined, card: undefined, question: undefined, ready: true, phone: true, answers: [] }));

describe("what the text is for", () => {
  it("is a message, when nothing waits and always on the computer", () => {
    expect(aimNow("s")).toBe("");
    Object.assign(held, { ask: ask("a", 1, "allow_once", "reject_once"), phone: false });
    expect(aimNow("s")).toBe("");
  });
  it("is what to do instead, when one can be refused once", () => {
    held.ask = ask("a", 1, "allow_once", "reject_always", "reject_once");
    expect([aimNow("s"), isInstead(aimNow("s"))]).toEqual(["no:a", true]);
    refuse("s", "no:a");
    expect(held.answers).toEqual([["s", "a", "reject_once of a"]]);
    // A text may never do more than this one time, and nobody can answer without a connection.
    held.ask = ask("a", 1, "allow_once", "reject_always");
    expect(aimNow("s")).toBe("");
    held.ask = ask("a", 1, "reject_once");
    held.ready = false;
    expect(aimNow("s")).toBe("");
  });
  it("refuses only the one that it was written for", () => {
    held.ask = ask("b", 2, "reject_once");
    refuse("s", "no:a");
    refuse("s", "");
    expect(held.answers).toEqual([]);
  });
  it("is the answer to a question that takes one, when it waits the longest", () => {
    const taken: string[] = [];
    const end = takesOwn({ sessionId: "s", key: "s:q:0", take: (text) => void taken.push(text) });
    held.card = held.question = question(1);
    held.ask = ask("a", 2, "reject_once");
    expect([aimNow("s"), aimNow("other")]).toEqual(["s:q:0", ""]);
    giveOwn("s:q:1", "for another one");
    giveOwn("s:q:0", "for this one");
    expect(taken).toEqual(["for this one"]);
    held.ask = ask("a", 0, "reject_once");
    expect(aimNow("s")).toBe("no:a");
    end();
    giveOwn("s:q:0", "too late");
    expect([taken, aimNow("s"), aimNow("other")]).toEqual([["for this one"], "no:a", ""]);
  });
  it("is a message while nobody has seen the approval", () => {
    held.ask = ask("b", 1, "reject_once");
    expect(aimNow("s")).toBe("");
    sawAsk("s", "b");
    expect(aimNow("s")).toBe("no:b");
  });
});

describe("what stands above the field", () => {
  const proposal = { type: "proposal", id: "p", index: 0, state: "waiting" } as unknown as CardRow;
  it("is never something for the computer, while something can be answered here", () => {
    held.card = proposal;
    expect(firstHere("s")).toBe(proposal);
    held.question = question(3);
    expect(firstHere("s")).toBe(held.question);
    held.ask = ask("a", 2, "reject_once");
    expect(firstHere("s")).toBe(held.ask);
    held.question = question(1);
    expect(firstHere("s")).toBe(held.question);
  });
});

it("settles only what is done", () => {
  const session = (more: Partial<Session>) => ({ settled: false, live: true, status: "done", waiting: null, ...more }) as Session;
  expect(canSettle(session({}), false, true)).toBe(true);
  expect(canSettle(session({ settled: true, status: "running" }), true, false)).toBe(true);
  for (const [more, messages, ended] of [[{}, true, true], [{ live: false }, false, true], [{ status: "running" }, false, false], [{ status: "needs_you", waiting: "approval" }, false, true], [{ status: "needs_you", waiting: "value" }, false, false]] as const) expect(canSettle(session(more as Partial<Session>), messages, ended), JSON.stringify(more)).toBe(false);
  expect(canSettle(session({ status: "needs_you", waiting: "value" }), false, true)).toBe(true);
  // It would end what waits, and a phone can't show that.
  expect(canSettle(session({ status: "needs_you", waiting: "value" }), false, true, true)).toBe(false);
});
