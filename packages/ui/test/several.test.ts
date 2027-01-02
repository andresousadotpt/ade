import type { Session } from "@ade/client";
import { expect, it } from "vitest";
import { foldSeveral, listed, membersOf, modelNames, stillBusy, withRun } from "../src/several.ts";

// docs/several-models.md is the contract.

const one = (id: string, at: number, more: object = {}) =>
  ({ id, title: id, project: "acme-api", agent: "one", status: "done", settled: false, statusAt: at, model: null, several: { id: "g", title: "Fix the login", base: "4f2c1ab", at }, ...more }) as unknown as Session;
const alone = (id: string, more: object = {}) => one(id, 0, { several: null, ...more });

it("shows one entry, where the most urgent one belongs", () => {
  const sessions = [one("c", 2, { status: "running" }), alone("x"), one("b", 1, { status: "needs_you" }), one("a", 0)];
  const { sessions: shown, groups } = foldSeveral(sessions);
  expect(shown.map(({ id }) => id)).toEqual(["x", "b"]);
  const group = groups.get("b")!;
  expect(group.title).toBe("Fix the login");
  expect(group.members.map(({ id }) => id)).toEqual(["a", "b", "c"]);
});

it("has no entry for one that is alone", () => {
  const sessions = [one("a", 0), one("b", 1, { settled: true }), alone("x")];
  const { sessions: shown, groups } = foldSeveral(sessions);
  expect(shown).toBe(sessions);
  expect(groups.size).toBe(0);
  // The page still has both.
  expect(membersOf(sessions, "g").map(({ id }) => id)).toEqual(["a", "b"]);
  expect(membersOf(sessions, undefined)).toEqual([]);
});

it("keeps two tasks apart", () => {
  const other = { id: "h", title: "Tidy up", base: "4f2c1ab", at: 0 };
  const { groups } = foldSeveral([one("a", 0), one("b", 1), one("c", 0, { several: other }), one("d", 1, { several: { ...other, at: 1 } })]);
  expect([...groups.values()].map(({ id, members }) => [id, members.length])).toEqual([["g", 2], ["h", 2]]);
});

it("calls each by its model, and two with the same one by a number", () => {
  expect(modelNames([one("a", 0, { model: "Opus" }), one("b", 1), one("c", 2, { model: "Opus" })], () => "Kimi")).toEqual(["Opus (1)", "Kimi", "Opus (2)"]);
});

it("adds a model only once, and at most four", () => {
  const small = { agent: "one", options: { model: "small" } };
  const runs = withRun([small], { agent: "two", options: {} });
  expect(runs).toHaveLength(2);
  expect(withRun(runs, { agent: "one", options: { model: "small" } })).toHaveLength(2);
  expect(withRun(runs, { agent: "one", options: { model: "small", effort: "high" } })).toHaveLength(3);
  expect(withRun([small, small, small, small], { agent: "two", options: {} })).toHaveLength(4);
});

it("says who has to stop", () => {
  const others = [one("a", 0), one("b", 1, { status: "needs_you" }), one("c", 2, { status: "running" }), one("d", 3, { settled: true })];
  expect(stillBusy(others).map(({ id }) => id)).toEqual(["b", "c"]);
  expect([listed(["A"]), listed(["A", "B"]), listed(["A", "B", "C"])]).toEqual(["A", "A and B", "A, B and C"]);
});
