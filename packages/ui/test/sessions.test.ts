import type { Session } from "@ade/client";
import { describe, expect, it } from "vitest";
import { age, badge, groupSessions, nextWaiting, statusOf, type Filter } from "../src/session-list.ts";
import { COLOURS, pickColour, readColours } from "../src/project-colours.ts";
import { commandFor, type Key } from "../src/keys.ts";

const MINUTE = 60_000;
const NOW = 100 * 1_440 * MINUTE;
const session = (id: string, part: Partial<Session> = {}): Session => ({
  id, title: id, project: "shop-web", agent: "a", status: "done", lastSeq: 1, rowCount: 1, updatedAt: 0, live: true,
  statusAt: NOW, waiting: null, settled: false, branch: null, worktree: false, changes: null, exposed: null, model: null, folder: null, steers: false, ...part,
});

describe("the list of sessions", () => {
  it("says how long it has been so", () => {
    expect([0, NOW, NOW + MINUTE, NOW - 59_000, NOW - MINUTE, NOW - 60 * MINUTE, NOW - 1_440 * MINUTE].map((since) => age(since, NOW))).toEqual(["", "", "", "", "1m", "1h", "1d"]);
    expect(statusOf(session("a", { status: "needs_you", waiting: "question", statusAt: NOW - 3 * MINUTE }), NOW).words).toBe("Answer 3m");
    expect(statusOf(session("a", { status: "needs_you", waiting: "approval" }), NOW).words).toBe("Approve");
    expect(statusOf(session("a", { status: "needs_you", waiting: "value" }), NOW)).toMatchObject({ words: "Needs value", icon: "key" });
    expect(statusOf(session("a", { status: "needs_you", waiting: "command" }), NOW).words).toBe("Approve");
    expect(statusOf(session("a", { status: "needs_you" }), NOW).words).toBe("Needs you");
    expect(statusOf(session("a", { status: "running", statusAt: NOW - MINUTE }), NOW).words).toBe("Running 1m");
  });

  const all = [
    session("old", { status: "needs_you", statusAt: 1 }), session("new", { status: "needs_you", statusAt: 2 }),
    session("busy", { status: "running" }), session("Versão nova"), session("put away", { settled: true }),
  ];
  it("puts first what needs the user", () => {
    const ids = Object.fromEntries(Object.entries(groupSessions(all)).map(([name, group]) => [name, group.map((s) => s.id)]));
    expect(ids).toEqual({ needs_you: ["new", "old"], done: ["Versão nova"], working: ["busy"], snoozed: [], settled: ["put away"] });
  });
  it("finds titles and projects, whatever the accents", () => {
    expect(groupSessions(all, "VERSAO").done).toHaveLength(1);
    expect(groupSessions(all, "shop away").settled).toHaveLength(1);
    expect(Object.values(groupSessions(all, "nothing")).flat()).toEqual([]);
  });
  it("can show the sessions of one server", () => {
    const some = [session("s1"), session("3fa9~s1"), session("77b0~s1")];
    const ids = (server: string) => groupSessions(some, "", { server }).done.map(({ id }) => id);
    expect([ids(""), ids("3fa9")]).toEqual([["s1"], ["3fa9~s1"]]);
  });
  it("shows only what the filter lets through", () => {
    const some = [session("a", { agent: "x" }), session("b", { project: "api" }), session("c", { project: "api", status: "running" }), session("d", { project: "api", settled: true })];
    const ids = (filter: Filter, query = "") => Object.values(groupSessions(some, query, filter)).flat().map((s) => s.id);
    expect([ids({}), ids({ project: "api" }), ids({ agent: "x" }), ids({ agent: "x", project: "api" })]).toEqual([["a", "b", "c", "d"], ["b", "c", "d"], ["a"], []]);
    expect([ids({ state: "done" }), ids({ state: "working" }), ids({ state: "settled", project: "api" }), ids({ project: "api" }, "d")]).toEqual([["a", "b"], ["c"], ["d"], ["d"]]);
  });
  it("goes round the sessions that wait", () => {
    expect(nextWaiting(all, undefined)).toBe("new");
    expect(nextWaiting(all, "new")).toBe("old");
    expect(nextWaiting(all, "old")).toBe("new");
    expect(nextWaiting([session("x")], "x")).toBeUndefined();
  });
  it("gives each project its own colour, as long as there are enough", () => {
    const known = new Map<string, number>();
    for (let i = 0; i < COLOURS * 2; i++) known.set(`project-${i}`, pickColour(`project-${i}`, known));
    for (let colour = 0; colour < COLOURS; colour++) expect([...known.values()].filter((one) => one === colour)).toHaveLength(2);
    expect(badge("acme-api").colour).not.toBe(badge("storefront").colour);
    expect(readColours(JSON.stringify([["a", 3], ["b", COLOURS], ["c", "1"], 7]))).toEqual(new Map([["a", 3]]));
    for (const broken of [null, "{", "{}", "7"]) expect(readColours(broken).size).toBe(0);
  });
  it("gives a project the same badge every time", () => {
    expect(badge("shop-web")).toEqual(badge("shop-web"));
    expect(badge("shop-web").letters).toBe("SH");
    expect(badge("--").letters).toBe("?");
  });
});

describe("keys", () => {
  const key = (code: string, part: Partial<Key> = {}): Key => ({ code, altKey: false, metaKey: false, ctrlKey: false, shiftKey: false, ...part });
  it("leaves Option alone where somebody types", () => {
    expect(commandFor(key("KeyD", { altKey: true }), true, false)).toBe("changes");
    expect(commandFor(key("KeyD", { altKey: true }), true, true)).toBeUndefined();
    expect(commandFor(key("KeyT", { altKey: true }), true, false)).toBe("terminal");
    expect(commandFor(key("KeyN", { metaKey: true }), true, true)).toBe("new");
    expect(commandFor(key("KeyN", { ctrlKey: true }), true, true)).toBeUndefined();
    expect(commandFor(key("KeyN", { ctrlKey: true }), false, true)).toBe("new");
    expect(commandFor(key("KeyA", { metaKey: true, shiftKey: true }), true, true)).toBe("next");
    expect(commandFor(key("KeyA", { metaKey: true }), true, true)).toBeUndefined();
  });
});
