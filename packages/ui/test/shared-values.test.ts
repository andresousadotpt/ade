import type { AgentOption, SharedItem } from "@ade/client";
import { expect, test } from "vitest";
import { offeredOf, pickOption, withChosen } from "../src/agent-choices.ts";
import { clashesOf, compareLines, linesOf, titleOf } from "../src/compare-words.ts";
import { costOf, hoursOf, NO_LIMITS, readAfterLimit, readAfterRestart, readBegin, readEdits, readLimits, readSharedColours, settingOf } from "../src/shared-values.ts";

const personal = [{ name: "text-size", title: "Text size", check: (content: unknown) => (content === "large" ? content : undefined), words: () => "Large" }];
const item = (name: string, content: unknown, ...others: unknown[]): SharedItem => ({ item: name, content, by: "a", at: 5, others: others.map((content) => ({ content, by: "b", at: 4 })) });

test("only limits that a server takes are limits", () => {
  expect(readLimits(undefined)).toEqual(NO_LIMITS);
  const cost = { amount: 20.5, currency: "USD" };
  expect(readLimits({ hours: 8, cost })).toEqual({ hours: 8, cost });
  expect(readLimits({ hours: null })).toEqual(NO_LIMITS);
  for (const bad of [null, 3, [], { hours: 0 }, { hours: 1.5 }, { hours: 1_001 }, { cost: { amount: 0, currency: "USD" } }, { cost: { amount: 5, currency: "U D" } }, { cost: { ...cost, more: 1 } }, { days: 3 }]) expect(readLimits(bad), JSON.stringify(bad)).toBeUndefined();
  expect([hoursOf("8"), hoursOf(" 8 "), hoursOf("0"), hoursOf("8.5"), hoursOf(""), hoursOf("1e2")]).toEqual([8, 8, undefined, undefined, undefined, undefined]);
  expect([costOf("20.5", "USD"), costOf("", "USD"), costOf("5", ""), costOf("x", "USD")]).toEqual([cost, undefined, undefined, undefined]);
});

test("what is not clearly allowed asks", () => {
  expect([undefined, "setup", "never", null, { edits: "setup" }].map(readEdits)).toEqual(["setup", "setup", "never", "never", "never"]);
  expect([undefined, "go-on", "wait", null, { "after-restart": "go-on" }].map(readAfterRestart)).toEqual(["go-on", "go-on", "wait", "wait", "wait"]);
  expect([undefined, "go-on", "wait", null, { "after-limit": "go-on" }].map(readAfterLimit)).toEqual(["wait", "go-on", "wait", "wait", "wait"]);
});

test("colours and choices take only what they know", () => {
  expect([...readSharedColours({ acme: 3, storefront: 10, other: "2", half: 1.5 })]).toEqual([["acme", 3]]);
  expect([readSharedColours(null).size, readSharedColours([1, 2]).size]).toEqual([0, 0]);
  expect(Object.keys(Object.fromEntries(readSharedColours(Object.fromEntries(Array.from({ length: 400 }, (_, i) => [`p${i}`, 1])))))).toHaveLength(300);
  expect(readBegin({ options: { model: "opus", effort: 3 } })).toEqual({ model: "opus" });
  expect([readBegin(undefined), readBegin({ options: [] }), readBegin("opus")]).toEqual([{}, {}, {}]);
  expect(settingOf([item("setup/edits", 1), item("setting/edits", 2)], "edits")?.content).toBe(2);
});

test("a session begins only with what the agent still offers", () => {
  const choices = (...values: string[]) => values.map((value) => ({ value, name: value, description: "", group: null }));
  const offered = [{ id: "m", name: "Model", category: "model", value: "a", choices: choices("a", "b") }, { id: "e", name: "Effort", category: "effort", value: "low", choices: choices("low", "high") }] as unknown as AgentOption[];
  expect(offeredOf(offered, { m: "b", e: "high", x: "1" })).toEqual({ m: "b", e: "high" });
  expect(offeredOf(offered, { m: "gone" })).toEqual({});
  expect(offeredOf([], { m: "a" })).toEqual({});
  const values = (chosen: Record<string, string>) => withChosen(offered, chosen).map(({ value }) => value);
  expect([values({}), values({ m: "b" }), values({ m: "b", e: "high" })]).toEqual([["a", "low"], ["b"], ["b", "high"]]);
  expect(pickOption(offered, { m: "b", e: "high" }, "m", "a")).toEqual({ m: "a" });
  expect(pickOption(offered, { m: "b" }, "e", "high")).toEqual({ m: "b", e: "high" });
});

test("only settings and setups that two computers changed can be compared", () => {
  const all = [item("setting/edits", "setup", "never"), item("setup/1", null, { name: "Fix CI" }), item("setting/limits", null), item("access/a/b", {}, {}), item("machine/a", {}, {})];
  expect(clashesOf(all).map((one) => one.item)).toEqual(["setting/edits", "setup/1"]);
  expect(clashesOf(undefined)).toEqual([]);
  const title = (one: SharedItem) => titleOf(one, personal, (id) => id.toUpperCase());
  expect([item("setting/app/text-size", 1), item("setting/app/new", 1), item("setting/agents/claude", 1), item("setup/1", null, { name: "Fix CI" }), item("setup/1", 3), item("setting/later", 1)].map(title)).toEqual(["Text size", "app/new", "How CLAUDE begins", "Setup Fix CI", "A setup", "later"]);
});

test("the lines of two versions say what is different", () => {
  const lines = (name: string, content: unknown) => linesOf(name, content, personal).map(({ label, text }) => [label, text]);
  expect(lines("setting/app/text-size", "large")).toEqual([["", "Large"]]);
  expect(lines("setting/app/text-size", { a: 1 })).toEqual([["", '{"a":1}']]);
  expect(lines("setting/limits", { hours: 8, cost: null })).toEqual([["Hours of work", "8"], ["Cost", "No limit"]]);
  expect(lines("setting/limits", { days: 8 })).toEqual([["Unknown: days", "8"]]);
  expect(lines("setup/1", null)).toEqual([["", "Deleted"]]);
  const setup = { name: "Fix CI", server: null, project: { name: "acme-api", path: "/work/acme-api" }, agent: { id: "a", name: "Agent" }, options: { model: "b" }, permission: "edits", apps: [{ app: "github", account: "work" }], variables: [], extra: { x: 1 } };
  expect(lines("setup/1", setup)).toEqual([["Name", "Fix CI"], ["Server", "The one in the form"], ["Project", "acme-api, /work/acme-api"], ["Agent", "Agent"], ["Choices", "model: b"], ["Edits without asking", "Yes, in its own copy"], ["Apps", "github work"], ["Variables", "None"], ["Unknown: extra", '{"x":1}']]);
  // All of it, when the words are the same.
  const other = compareLines(linesOf("setup/1", setup, personal), linesOf("setup/1", { ...setup, agent: { name: "Agent", id: "b" } }, personal));
  expect(other[0]).toMatchObject({ label: "Agent", used: 'Agent {"id":"a","name":"Agent"}', kept: 'Agent {"id":"b","name":"Agent"}', same: false });
  const compared = compareLines(linesOf("setup/1", setup, personal), linesOf("setup/1", { ...setup, permission: "ask", later: true }, personal));
  expect(compared.filter(({ same }) => !same)).toEqual([{ key: "permission", label: "Edits without asking", used: "Yes, in its own copy", kept: "No", same: false }, { key: "?later", label: "Unknown: later", used: "", kept: "true", same: false }]);
});
