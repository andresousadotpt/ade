import type { Check } from "@ade/client";
import { expect, test } from "vitest";
import { checkWords, sortChecks } from "../src/checks.ts";

const check = (part: Partial<Check>): Check => ({ row: 1, kinds: ["tests"], command: "pnpm test", state: "passed", exitCode: 0, changedSince: false, ...part });

test("the words say what the exit code says", () => {
  expect(checkWords(check({}))).toEqual({ title: "Tests passed", note: "" });
  expect(checkWords(check({ changedSince: true }))).toEqual({ title: "Tests passed", note: "files changed since" });
  expect(checkWords(check({ kinds: ["types"], state: "failed", exitCode: 2, changedSince: true }))).toEqual({ title: "Type check failed", note: "exit 2, files changed since" });
  expect(checkWords(check({ kinds: ["tests", "types", "lint"] })).title).toBe("Tests, type check and lint passed");
  expect(checkWords(check({}), true)).toEqual({ title: "Tests passed", note: "after the last edit" });
  expect(checkWords(check({ changedSince: true }), true).note).toBe("files changed since");
  // The code of another command in the line says nothing.
  expect(checkWords(check({ state: "unknown", exitCode: 1 }))).toEqual({ title: "Tests: result unknown", note: "" });
});

test("what failed comes first, and the order stays otherwise", () => {
  const all = [check({ row: 1 }), check({ row: 2, state: "unknown" }), check({ row: 3 }), check({ row: 4, state: "failed" })];
  expect(sortChecks(all).map(({ row }) => row)).toEqual([4, 2, 1, 3]);
});
