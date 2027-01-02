import type { ToolApp } from "@ade/client";
import { expect, it, vi } from "vitest";

vi.hoisted(() => {
  const none = new Proxy(() => {}, { get: (_, name) => (name === Symbol.toPrimitive ? () => "" : none), apply: () => none }) as never;
  Object.assign(globalThis, { indexedDB: { open: () => ({}) }, innerWidth: 1400, window: { ade: { bench: false, version: "1" }, addEventListener() {}, matchMedia: () => none }, document: none, localStorage: { getItem: () => null, setItem() {} } });
});
vi.mock("../src/core.ts", () => ({ client: new Proxy({}, { get: () => () => () => {} }), entry: {}, list: {}, frameStore: () => ({ subscribe() {} }) }));

const { appsWith } = await import("../src/setups.ts");
const { usedText } = await import("../src/tool-words.ts");

// Attacks from the security review of who may use a connected app. docs/connected-apps.md is the contract.

it("keeps what was chosen for another agent when the list gets shorter", () => {
  // "issues" and "mail" are there, and only "issues" was chosen. Then an agent that may not use "mail". The menu
  // doesn't show it, but it counts, because null is all of them: back at the first agent, "mail" would be chosen, too.
  const all = ["issues", "mail"];
  const off = appsWith(all, ["issues"], "issues");
  expect(appsWith(all, off, "issues")).toEqual(["issues"]);
});

it("shows no hidden character of an account in who used it last", () => {
  const app = { accounts: [{ id: "a", name: "Work\u202e", usedAt: 1, usedBy: null }, { id: "b", name: null, usedAt: null }] } as unknown as ToolApp;
  expect(usedText(app, 2, new Map(), new Map())).not.toContain("\u202e");
});
