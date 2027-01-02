import type { Agent } from "@ade/client";
import { expect, test } from "vitest";
import { alsoOn, lastWords, missingAgents, onlyThere, serversWith } from "../src/agent-words.ts";

const NOW = 1_800_000_000_000;
const MINUTE = 60_000;
const agent = (id: string, name = id): Agent => ({ id, name });

test("an agent that answered is ready, with the time", () => {
  expect(lastWords({ last: { how: "answered", at: NOW - 5 * MINUTE } }, NOW)).toMatchObject({ state: { words: "Ready" }, about: "Answered 5 min ago", signIn: false });
  expect(lastWords({ last: { how: "signed_in", at: NOW - 1 } }, NOW)).toMatchObject({ state: { words: "Ready" }, about: "Was signed in just now", signIn: false });
});

test("one that was signed out, or did not start, can sign in", () => {
  expect(lastWords({ last: { how: "signed_out", at: NOW - 60 * MINUTE } }, NOW)).toMatchObject({ state: { words: "Sign-in needed", tone: "needs_you" }, signIn: true });
  expect(lastWords({ last: { how: "failed", at: NOW } }, NOW)).toMatchObject({ state: { tone: "error" }, signIn: true });
});

test("without a last use, nothing is claimed", () => {
  expect(lastWords({ last: null }, NOW)).toEqual({ state: undefined, about: "Not used here yet", signIn: true });
  expect(lastWords({}, NOW).state).toBeUndefined();
});

test("a clock that is ahead does not count backwards", () => {
  expect(lastWords({ last: { how: "answered", at: NOW + 9 * MINUTE } }, NOW).about).toBe("Answered just now");
});

test("other servers are named", () => {
  expect(alsoOn([])).toBe("");
  expect(alsoOn(["hetzner-1"])).toBe("Also on hetzner-1");
  expect(onlyThere(["hetzner-1", "mac-mini", "homelab"])).toBe("On hetzner-1, mac-mini and homelab, not here");
});

test("only servers that say they have it count", () => {
  const agents: Record<string, Agent[] | undefined> = { "": [agent("a")], one: [agent("a"), agent("b")], two: undefined };
  const servers = [{ key: "" }, { key: "one" }, { key: "two" }];
  expect(serversWith("a", "", servers, (key) => agents[key])).toEqual([{ key: "one" }]);
});

test("missing agents are there once, by name", () => {
  expect(missingAgents([agent("a")], [[agent("c", "Zed"), agent("a")], [agent("b", "Codex"), agent("c", "Zed")]]).map(({ id }) => id)).toEqual(["b", "c"]);
});
