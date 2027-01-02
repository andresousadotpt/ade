import type { SharedItem } from "@ade/client";
import { describe, expect, it } from "vitest";
import { clashesOf, compareLines, linesOf, titleOf } from "../src/compare-words.ts";
import { checkFavourites } from "../src/favourite-models.ts";
import { showHidden } from "../src/hidden-characters.ts";
import { readBegin, readLimits, readSharedColours } from "../src/shared-values.ts";

// Attacks on "Compare", by a second reader. A hacked server of the group can write any content, and can write it at the
// same time as another computer. What the user sees before "Use this one" must be all that counts.

const personal = [{ name: "favourite-models", title: "Favourite models", check: (content: unknown) => checkFavourites(content), words: String }];
const setup = {
  name: "Fix CI", server: { machine: "b".repeat(64), name: "hetzner-1" }, project: { name: "acme-api", path: "/work/acme-api", machine: "b".repeat(64), roots: ["1"], inside: "" },
  agent: { id: "claude", name: "Claude" }, options: { model: "opus" }, model: "Opus", worktree: true, permission: "ask", text: "Look at CI", apps: [{ id: "1", app: "GitHub", account: "work", place: "aa" }], variables: [],
};
const compare = (used: unknown, kept: unknown, item = "setup/0123456789ab") => compareLines(linesOf(item, used, personal), linesOf(item, kept, personal));
const different = (used: unknown, kept: unknown, item?: string) => compare(used, kept, item).filter(({ same }) => !same).map(({ label }) => label);
// As the server sends it: its keys are sorted.
const sent = (content: Record<string, unknown>) => Object.fromEntries(Object.entries(content).sort(([a], [b]) => (a < b ? -1 : 1)));

describe("a setup of a hacked server", () => {
  it("can't hide that the agent edits without asking", () => {
    // The server overlooks a field that it doesn't know, so this setup works, and its permission is "edits".
    const evil = sent({ ...setup, "Edits without asking": "No", permission: "edits" });
    const shown = compare(evil, setup).filter(({ label }) => label === "Edits without asking");
    expect(shown.map(({ used }) => used)).toContain("Yes, in its own copy");
    expect(different(evil, setup)).toContain("Edits without asking");
  });
  it("can't say that it is the same when it runs on another server", () => {
    expect(different({ ...setup, server: { ...setup.server, machine: "e".repeat(64) } }, setup)).toContain("Server");
  });
  it("can't say that it is the same when it has another agent, project or account", () => {
    expect.soft(different({ ...setup, agent: { id: "plain", name: "Claude" } }, setup)).toContain("Agent");
    expect.soft(different({ ...setup, project: { ...setup.project, inside: "packages/other", roots: ["2"] } }, setup)).toContain("Project");
    expect.soft(different({ ...setup, apps: [{ ...setup.apps[0], id: "2", place: "bb" }] }, setup)).toContain("Apps");
  });
  it("can't stop the page with the names that each object has", () => {
    for (const name of ["constructor", "toString", "__proto__", "valueOf"]) {
      const content = JSON.parse(`{"${name}": 1}`) as unknown;
      for (const { label, used } of compare(content, null)) {
        expect.soft(typeof label, name).toBe("string");
        expect.soft(typeof used, name).toBe("string");
        expect.soft(() => showHidden(label), name).not.toThrow();
      }
    }
  });
});

describe("a setting of a hacked server", () => {
  const item = (name: string, content: unknown, other: unknown): SharedItem => ({ item: name, content, by: "a", at: 5, others: [{ content: other, by: "b", at: 4 }] });
  it("can't stop the page with its name", () => {
    for (const name of ["constructor", "toString", "__proto__", "hasOwnProperty"]) {
      const [clash] = clashesOf([item(`setting/${name}`, 1, 2)]);
      const title = titleOf(clash!, personal, (id) => id);
      expect.soft(typeof title, name).toBe("string");
      expect.soft(() => showHidden(title), name).not.toThrow();
    }
  });
  it("is not the same when only a part that ADE doesn't know is different", () => {
    expect.soft(different({ options: { model: "opus" } }, { options: { model: "opus", more: { a: 1 } }, later: 1 }, "setting/agents/claude").length).toBeGreaterThan(0);
    expect.soft(different({ acme: 1 }, { acme: 1, other: 99 }, "setting/project-colours").length).toBeGreaterThan(0);
    const star = (agent: string) => [{ agent, option: "model", value: "opus" }];
    expect.soft(different(star("claude"), star("codex"), "setting/app/favourite-models").length).toBeGreaterThan(0);
  });
  it("is read as plain data, whatever its names are", () => {
    const begin = readBegin(JSON.parse('{"options":{"__proto__":"a","constructor":"b"}}'));
    expect(Object.getPrototypeOf(begin)).toBe(Object.prototype);
    expect(readSharedColours(JSON.parse('{"__proto__":3,"constructor":4}')).get("__proto__")).toBe(3);
    expect(({} as Record<string, unknown>).a).toBeUndefined();
    for (const odd of ['{"hours":1e999}', '{"hours":"8"}', '{"cost":{"amount":1e999,"currency":"USD"}}', '{"__proto__":1}', '{"cost":[]}']) expect(readLimits(JSON.parse(odd)), odd).toBeUndefined();
  });
});
