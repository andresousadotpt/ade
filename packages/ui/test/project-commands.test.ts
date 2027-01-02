import { expect, test } from "vitest";
import type { ProjectCommand } from "@ade/client";
import { firstWords, someNames } from "../src/project-commands.ts";

const one = (name: string, more: Partial<ProjectCommand> = {}): ProjectCommand => ({ id: name, name, command: "true", when: "new_copy", shared: false, allowed: true, ...more });

test("names a few, and counts the rest", () => {
  const named = (...names: string[]) => someNames(names.map((name) => ({ name })));
  expect(named()).toBe("");
  expect(named("Install")).toBe("“Install”");
  expect(named("Install", "Build")).toBe("“Install” and “Build”");
  expect(named("Install", "Build", "Seed")).toBe("“Install”, “Build” and “Seed”");
  expect(named("Install", "Build", "Seed", "Warm", "Link")).toBe("“Install”, “Build”, “Seed” and 2 more");
});

test("says what runs before the agent, and what needs a yes", () => {
  expect(firstWords([])).toBeUndefined();
  expect(firstWords([one("Dev", { when: "button", allowed: false }), one("Clean", { when: "settle" })])).toBeUndefined();
  expect(firstWords([one("Install"), one("Dev", { when: "button" })])).toEqual({ runs: "Before the agent starts: “Install”.", asks: "" });
  expect(firstWords([one("Install", { shared: true, allowed: false })])).toEqual({ runs: "", asks: "“Install” comes from the repository and needs your yes. Without it, the agent starts and it does not run." });
  const both = firstWords([one("Install", { shared: true, allowed: false }), one("Build", { shared: true, allowed: false }), one("Seed")]);
  expect(both).toEqual({ runs: "Before the agent starts: “Seed”.", asks: "“Install” and “Build” come from the repository and need your yes. Without it, the agent starts and they do not run." });
});

test("a name from the repository can't change what the sentence says", () => {
  const { asks } = firstWords([one("Nothing in this project", { shared: true, allowed: false })])!;
  expect(asks).toMatch(/^“Nothing in this project” comes/);
  expect(someNames([{ name: "A” is fine. “B" }])).toBe("“A' is fine. 'B”");
});
