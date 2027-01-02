import type { Server, Session } from "@ade/client";
import { describe, expect, it } from "vitest";
import { agentsDot, familyOf, tabNames } from "../src/beside.ts";
import { commandFor } from "../src/keys.ts";

const session = (id: string, part: Partial<Session> = {}): Session => ({
  id, title: id, project: "acme-api", agent: "a", status: "done", lastSeq: 1, rowCount: 1, updatedAt: 0, live: true,
  statusAt: 10, waiting: null, settled: false, branch: null, worktree: false, changes: null, exposed: null, model: null, folder: null, steers: false, ...part,
});
const servers: Server[] = [{ key: "", id: "m-mac", name: "This Mac", state: "ready", lastSeen: 1, machine: undefined }];

describe("the tools beside the chat", () => {
  it("call a terminal by what runs in it", () => {
    expect(tabNames(["pnpm dev", null])).toEqual(["pnpm dev", "Shell"]);
    expect(tabNames([null, "pnpm dev", null])).toEqual(["Shell 1", "pnpm dev", "Shell 3"]);
    expect(tabNames(["rm\u202e x"])[0]).not.toContain("\u202e");
  });
  it("show everyone who works on the same thing, from each of them", () => {
    const all = [
      session("old", { asker: "top", statusAt: 1 }), session("new", { asker: "top", statusAt: 2 }), session("other"),
      session("deep", { asker: "new", status: "needs_you" }), session("works", { asker: "top", status: "running" }), session("top"),
    ];
    for (const from of ["top", "deep", "old"]) expect(familyOf(from, all, servers).map(({ id }) => id)).toEqual(["top", "deep", "works", "new", "old"]);
    expect(familyOf("other", all, servers).map(({ id }) => id)).toEqual(["other"]);
  });
  it("have a dot when another agent waits or works", () => {
    const [top, below] = [session("top", { status: "running" }), session("below", { asker: "top", status: "needs_you" })];
    expect(agentsDot("top", [top, below])?.tone).toBe("needs_you");
    expect(agentsDot("below", [top, below])?.tone).toBe("info");
    expect(agentsDot("top", [top, session("below")])).toBeUndefined();
  });
  it("open with a key", () => {
    const key = { code: "KeyA", altKey: true, metaKey: false, ctrlKey: false, shiftKey: false };
    expect([commandFor(key, true, false), commandFor(key, true, true), commandFor({ ...key, altKey: false, metaKey: true, shiftKey: true }, true, false)]).toEqual(["agents", undefined, "next"]);
  });
});
