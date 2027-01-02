import type { CommandRow, Helper, Option, Row, Server, Session } from "@ade/client";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

// Attacks on the approval of a helper in the chat of its asker, and on its words. docs/helpers.md is the contract.

const held = vi.hoisted(() => {
  const none = new Proxy(() => {}, { get: (_, name) => (name === Symbol.toPrimitive ? () => "" : none), apply: () => none }) as never;
  Object.assign(globalThis, { indexedDB: { open: () => ({}) }, innerWidth: 1400, window: { ade: { bench: false, version: "1" }, addEventListener() {}, matchMedia: () => none }, document: none, localStorage: { getItem: () => null, setItem() {} } });
  return { servers: [] as unknown[], sessions: [] as unknown[], rows: new Map<string, unknown[]>() };
});
vi.mock("react", async (original) => ({ ...(await original<typeof import("react")>()), useSyncExternalStore: (_: unknown, get: () => unknown) => get() }));
vi.mock("../src/core.ts", () => {
  const nothing = () => () => {};
  const keyIn = (id = "") => id.slice(0, Math.max(0, id.indexOf("~")));
  const server = (id?: string) => (held.servers as Server[]).find(({ key }) => key === keyIn(id));
  const client = {
    onFrame: nothing, subscribeSessions: nothing, subscribeRequests: nothing, subscribeServers: nothing, subscribeAgents: nothing, requestFrame() {},
    sessions: () => held.sessions, servers: () => held.servers, agents: () => [], canAnswer: () => true, problem: () => "", picked: () => undefined,
    hold: nothing, follow: (id: string) => ({ state: { loaded: true, rowCount: held.rows.get(id)?.length ?? 0, row: (i: number) => held.rows.get(id)?.[i] } }),
  };
  return { client, entry: { openSession() {} }, list: { onMoved: nothing }, useServers: () => held.servers, useServer: server, useConnected: () => true, useSession: (id?: string) => (held.sessions as Session[]).find((one) => one.id === id) };
});

const { HelperCard } = await import("../src/helper-card.tsx");
const { askTitle, withoutMark } = await import("../src/approval.ts");

const HOME = "a".repeat(64), FAR = "b".repeat(64);
const server = (key: string, id: string, name: string): Server => ({ key, id, name, state: "ready", lastSeen: null, machine: undefined });
const session = (id: string, part: Partial<Session> = {}): Session => ({
  id, title: id, project: "acme-api", agent: "a", status: "needs_you", lastSeq: 1, rowCount: 1, updatedAt: 0, live: true,
  statusAt: 10, waiting: "approval", settled: false, branch: null, worktree: false, changes: null, exposed: null, model: null, folder: "/work/acme-api", steers: false, ...part,
});
const options: Option[] = [{ id: "yes", name: "Allow once", kind: "allow_once" }, { id: "no", name: "Reject", kind: "reject_once" }];
const ask = (part: object = {}) => ({ id: "x", index: 0, firstSeq: 1, lastSeq: 1, ts: 1, type: "ask", title: "Run a command", detail: "git push --force", detailBytes: 16, options, state: "open", answer: null, ...part }) as unknown as Row;
const helper: Helper = { title: "Look at the docs", agent: "a", name: "Pretend", model: null, session: null, begins: null, waits: true, withheld: false, work: null };
const row = (part: Partial<CommandRow>, more: Partial<Helper> = {}): CommandRow => ({
  id: "c", index: 0, firstSeq: 1, lastSeq: 1, ts: 1, type: "command", command: "task", names: [], environment: "development", folder: "", state: "running", exitCode: null, ms: null, hidden: 0, helper: { ...helper, ...more }, ...part,
});
const draw = (sessionId: string, one: CommandRow) => renderToStaticMarkup(<HelperCard sessionId={sessionId} row={one} helper={one.helper!} />);

describe("the approval of a helper in the chat of its asker", () => {
  beforeEach(() => {
    held.servers = [server("", HOME, "This Mac"), server(FAR, FAR, "hetzner-1")];
    held.sessions = [];
    held.rows.clear();
  });

  it("is there for a real helper, here and on another server", () => {
    held.sessions = [session("live-1", { asker: "live-0" }), session(`${FAR}~live-2`, { link: { machine: HOME, name: "This Mac", session: "live-0", title: "t", helper: true } })];
    for (const { id } of held.sessions as Session[]) held.rows.set(id, [ask()]);
    expect(draw("live-0", row({}, { session: "live-1" }))).toContain("git push --force");
    expect(draw("live-0", row({ server: { machine: FAR, name: "hetzner-1", stage: "waits", session: "live-2" } as never }))).toContain("git push --force");
  });

  it("never shows one of a session that is no helper of this one", () => {
    // hetzner-1 says what it likes in its own chats. It knows the ids of sessions here that gave it a task.
    held.sessions = [session("live-9", { title: "My own work" })];
    held.rows.set("live-9", [ask()]);
    const html = draw(`${FAR}~live-0`, row({ server: { machine: HOME, name: "This Mac", stage: "waits", session: "live-9" } as never }));
    expect(html).toContain("Look at the docs");
    expect(html).not.toContain("git push --force");
  });

  it("never reaches a third server through the id of a session", () => {
    const THIRD = "c".repeat(64);
    held.servers.push(server(THIRD, THIRD, "homelab"));
    held.sessions = [session(`${THIRD}~live-9`)];
    held.rows.set(`${THIRD}~live-9`, [ask()]);
    expect(draw(`${FAR}~live-0`, row({ server: { machine: HOME, name: "This Mac", stage: "waits", session: `${THIRD}~live-9` } as never }))).not.toContain("git push --force");
  });
});

describe("the mark of a recommended answer", () => {
  it("is taken off the end, however many spaces there are", () => {
    expect(withoutMark("Keep it (Recommended) ")).toBe("Keep it");
    expect(withoutMark("(Recommended)")).toBe("(Recommended)");
    const long = `Keep${" ".repeat(250_000)}x`;
    const began = performance.now();
    expect(withoutMark(long)).toBe(long);
    expect(performance.now() - began).toBeLessThan(200);
  });
});

describe("the title of an approval", () => {
  it("can't name another server by the name of a file", () => {
    const title = askTitle("Change notes.txt on This Mac", "hetzner-1", true);
    // Where the name of the file ends must be clear, or the server comes first.
    expect(title).not.toBe("Change notes.txt on This Mac on hetzner-1?");
  });
});
