import type { SavedSetup, Server } from "@ade/client";
import { expect, it, vi } from "vitest";
import { newSession } from "../src/drafts.ts";
import { NOTHING } from "../src/setup-choices.ts";
import { aboutSetup, appsText, appsWith, gapsAfter, moreOf, pickSetup, textWith } from "../src/setups.ts";

// They need a browser, and nothing here uses them.
vi.mock("../src/core.ts", () => ({ client: {} }));
vi.mock("../src/attachments.ts", () => ({ uploadAgain: () => {} }));
vi.stubGlobal("localStorage", { getItem: () => null });

const setup: SavedSetup = {
  id: "0123456789abcdef", by: "m", at: 1, name: "Nightly", server: null, project: { name: "acme-api", path: "/code/acme-api", machine: "m", roots: [], inside: "" },
  agent: { id: "claude", name: "Claude\u202e" }, options: { model: "small" }, model: "Small", worktree: true, permission: "edits", text: "Look at what CI found", apps: null, variables: ["KEY"],
};
const server = (key: string, id: string) => ({ key, id, name: key, state: "ready", lastSeen: null, machine: undefined }) as unknown as Server;

it("a setup keeps what the user typed, but not the text of the last one", () => {
  expect(textWith("new", undefined, "")).toBe("new");
  expect(textWith("new", "old", " old ")).toBe("new");
  expect(textWith("new", "old", "mine")).toBe("new\n\nmine");
  expect(textWith("", "old", "mine")).toBe("mine");
  expect(textWith("new", undefined, "new")).toBe("new");
});

it("a setup fills the form, and nothing of the last one stays", () => {
  Object.assign(newSession, { ...NOTHING, agent: "a", folder: "/old", text: "", permission: "edits", apps: ["1"] });
  pickSetup(setup, [server("", "home")]);
  // The server says what the agent and the folder are there.
  expect(newSession).toMatchObject({ agent: "", folder: "", text: setup.text, permission: "edits", apps: null, variables: ["KEY"], options: { model: "small" }, missing: [] });
  pickSetup(null, []);
  expect(newSession).toMatchObject({ setup: null, text: "", permission: "ask", variables: [] });
  pickSetup({ ...setup, server: { machine: "gone", name: "mac-mini" } }, [server("", "home")]);
  expect(newSession.missing).toMatchObject([{ what: "server" }]);
  pickSetup(null, []);
});

it("hidden characters in the text of a setup are shown, and sent as they are shown", () => {
  // A sentence in invisible characters that an agent can read
  const tags = [..." and more"].map((c) => String.fromCodePoint(0xe0000 + c.codePointAt(0)!)).join("");
  pickSetup({ ...setup, text: `Run the tests\r\n${tags}` }, []);
  expect(newSession.text).toMatch(/^Run the tests\n(<U\+E00[0-9A-F]{2}>){9}$/);
  pickSetup(null, []);
  expect(newSession.text).toBe("");
});

it("another choice takes only its own line away", () => {
  const missing = (["project", "agent", "model", "app", "variable"] as const).map((what) => ({ what, words: what }));
  const left = (part: Parameters<typeof gapsAfter>[1]) => gapsAfter(missing, part).map(({ what }) => what);
  expect(left({ agent: "b" })).toEqual(["project", "app", "variable"]);
  expect(left({ folder: "/b" })).toEqual(["agent", "model", "app", "variable"]);
  expect(left({ apps: [] })).toEqual(["project", "agent", "model", "variable"]);
  expect(left({ text: "b" })).toHaveLength(5);
});

it("only choices that an older server does not know use the new way", () => {
  const form = { ...newSession, ...NOTHING };
  expect(moreOf(form, true)).toBeUndefined();
  expect(moreOf({ ...form, permission: "edits" }, true)).toMatchObject({ permission: "edits", setup: null });
  // Without a separate copy there is no such permission.
  expect(moreOf({ ...form, permission: "edits" }, false)).toBeUndefined();
  expect(moreOf({ ...form, apps: [] }, false)).toMatchObject({ permission: "ask", apps: [] });
  expect(moreOf({ ...form, setup }, false)).toMatchObject({ setup: "Nightly" });
});

it("apps are all, some or none", () => {
  const all = ["1", "2", "3"];
  expect(appsWith(all, null, "2")).toEqual(["1", "3"]);
  expect(appsWith(all, ["1", "3"], "2")).toBeNull();
  expect(appsWith(all, ["1"], "1")).toEqual([]);
  expect([appsText(all, null), appsText(all, ["1", "gone"]), appsText(all, []), appsText(["1"], ["1"])]).toEqual(["3 apps", "1 of 3 apps", "No apps", "1 app"]);
});

it("the list says where it runs, with hidden characters", () => {
  expect(aboutSetup(setup, [])).toBe("Claude<U+202E>, acme-api");
  expect(aboutSetup({ ...setup, server: { machine: "x", name: "mac-mini" } }, [])).toBe("Claude<U+202E>, acme-api, on mac-mini");
});
