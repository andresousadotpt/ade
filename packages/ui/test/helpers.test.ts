import type { CommandRow, Helper, Server, Session } from "@ade/client";
import { describe, expect, it } from "vitest";
import { foldHelpers, helperLines, helperStatus, taskFrom, workingFor } from "../src/helper-words.ts";
import { newsOf } from "../src/news.ts";

const session = (id: string, part: Partial<Session> = {}): Session => ({
  id, title: id, project: "acme-api", agent: "a", status: "done", lastSeq: 1, rowCount: 1, updatedAt: 0, live: true,
  statusAt: 10, waiting: null, settled: false, branch: null, worktree: false, changes: null, exposed: null, model: null, folder: null, steers: false, ...part,
});
const servers: Server[] = [{ key: "", id: "m-mac", name: "This Mac", state: "ready", lastSeen: 1, machine: undefined }, { key: "m-mini", id: "m-mini", name: "mac-mini", state: "ready", lastSeen: 1, machine: undefined }];
const visitor = { machine: "m-mac", name: "This Mac", session: "top", title: "top", helper: true };

describe("agents that work for another one", () => {
  const all = [
    session("top", { status: "running" }), session("below", { asker: "top", status: "running" }),
    session("deep", { asker: "below", status: "needs_you", waiting: "approval", statusAt: 5 }),
    session("m-mini~far", { link: visitor, status: "needs_you", waiting: "command", statusAt: 7 }),
    session("m-mini~command", { link: { ...visitor, helper: false } }), session("lost", { asker: "gone" }), session("other"),
  ];
  it("are in the list as a part of the one that asked", () => {
    const { sessions, working, top } = foldHelpers(all, servers);
    expect(sessions.map(({ id }) => id)).toEqual(["top", "m-mini~command", "lost", "other"]);
    // The one that has waited longest.
    expect(sessions[0]).toMatchObject({ id: "top", title: "top", status: "needs_you", waiting: "approval", statusAt: 5 });
    expect([working.get("top"), working.size, top("deep"), top("lost")]).toEqual([3, 1, "top", "lost"]);
  });
  it("don't change a list without them, or one that was settled", () => {
    const plain = [session("a"), session("b")];
    expect(foldHelpers(plain, servers).sessions).toBe(plain);
    expect(foldHelpers([session("a", { settled: true }), session("b", { asker: "a", status: "needs_you" })], servers).sessions).toMatchObject([{ id: "a", status: "done" }]);
  });
  it("never hide everything when a server says something impossible", () => {
    expect(foldHelpers([session("a", { asker: "b" }), session("b", { asker: "a" })], servers).sessions).toHaveLength(2);
  });
  it("are above the composer, first what needs the user", () => {
    expect(workingFor("top", all, servers).map(({ id }) => id)).toEqual(["m-mini~far", "below"]);
    expect(workingFor("other", all, servers)).toEqual([]);
  });
  it("make no news when they are done", () => {
    const [before, after] = [session("h", { asker: "top", status: "running" }), session("h", { asker: "top", statusAt: 11 })];
    expect([newsOf(before, after), newsOf({ ...before, asker: null }, { ...after, asker: null }), newsOf(before, { ...after, status: "needs_you", waiting: "approval" })]).toEqual([undefined, "done", "approval"]);
  });

  const helper: Helper = { title: "Write a benchmark", agent: "a", name: "Pretend", model: null, session: null, begins: null, waits: false, withheld: false, work: null };
  const row = (part: Partial<CommandRow>, more: Partial<Helper> = {}): CommandRow => ({
    id: "c", index: 0, firstSeq: 1, lastSeq: 1, ts: 1, type: "command", command: "task", names: [], environment: "development", folder: "", state: "running", exitCode: null, ms: null, hidden: 0, helper: { ...helper, ...more }, ...part,
  });
  const far = (stage: "sends" | "waits" | "runs") => ({ machine: "m-mini", name: "mac-mini", stage, session: null });
  it("say how they go", () => {
    expect([
      row({}), row({}, { session: "s" }), row({}, { session: "s", waits: true }), row({ server: far("sends") }), row({ server: far("waits") }), row({ server: far("runs") }),
      row({ state: "refused" }), row({ state: "cancelled" }), row({ state: "cancelled", problem: "x" }), row({ state: "done", ms: 65_000 }),
    ].map((one) => helperStatus(one).words)).toEqual(["Getting ready", "Running", "Needs you", "Sending the code", "Needs you", "Running", "Not allowed", "Stopped", "Could not go on", "Done in 1 min"]);
  });
  it("say what they did and what stayed, with hidden characters", () => {
    const code = { commit: "a", uncommitted: 0, leftOut: [".env"], more: 0 };
    const work = { commit: "b", files: 3, added: 24, removed: 61, names: ["a.ts", "b\u202e"], leftOut: ["a\u202eb", "c"], more: 4, brought: false };
    expect(helperLines(row({ code }, { work })).map(({ words }) => words)).toEqual(["Began without .env"]);
    expect(helperLines(row({ state: "done", code }, { work, withheld: true })).map(({ words, side }) => [words, side])).toEqual([
      ["Began without .env", "They look like secrets"],
      ["It has text that other people wrote. So its answer and its work did not go to the agent here", undefined],
      ["Stayed in its copy: a<U+202E>b, c and 4 more", "They look like secrets"],
      ["3 files changed: a.ts, b<U+202E> and 1 more", "+24 −61"],
    ]);
  });
  it("say whose task it is", () => {
    expect([taskFrom(session("h"), session("t", { title: "Faster" })), taskFrom(session("h", { link: visitor }), undefined), taskFrom(undefined, undefined)])
      .toEqual(["Task from the agent of “Faster”", "Task from an agent on This Mac", "Task from another agent"]);
  });
});
