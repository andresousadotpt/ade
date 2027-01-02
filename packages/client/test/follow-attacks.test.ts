import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AdeClient, Fleet, type ClientOptions, type Machine, type Option, type Shared } from "../src/index.ts";
import { FakeServer } from "./fake-server.ts";

// Attacks on approvals that are answered in the chat of another session. docs/helpers.md is the contract.

const options: Option[] = [{ id: "yes", name: "Allow once", kind: "allow_once" }, { id: "no", name: "Reject", kind: "reject_once" }];
const frameHost = { requestFrame: (run: () => void) => setTimeout(run, 4) as unknown as number, cancelFrame: (id: number) => clearTimeout(id) };
const until = (check: () => boolean) => vi.waitFor(() => { if (!check()) throw new Error("not yet"); }, { timeout: 5_000, interval: 5 });
const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const ask = (server: FakeServer, id: string, rowId: string, detail: string) =>
  server.add(id, { kind: "ask", rowId, title: "Run a command", detail, detailBytes: detail.length, options }, { kind: "status", status: "needs_you" });
const hello = (server: FakeServer, id: string) => server.add(id, { kind: "user", rowId: `u-${id}`, text: "Hello" });
const answers = (server: FakeServer) => server.received.filter((message) => message.type === "answer");

let server: FakeServer;
let other: FakeServer;
const running: { stop: () => void }[] = [];
beforeEach(async () => void ([server, other] = await Promise.all([new FakeServer().start(), new FakeServer().start()])));
afterEach(async () => {
  for (const one of running.splice(0)) one.stop();
  await Promise.all([server.stop(), other.stop()]);
});
function connect(part: Partial<ClientOptions> = {}): AdeClient {
  const client = new AdeClient({ endpoint: async () => ({ url: server.url, token: server.token }), frameHost, random: () => 0, ...part });
  running.push(client);
  client.start();
  return client;
}

describe("a helper that is shown in the chat of its asker", () => {
  it("stays alive when it was opened long ago and another helper is followed", async () => {
    for (const id of ["asker", "h1", "h2", "a", "b"]) hello(server, id);
    const client = connect({ maxWarmSessions: 4 });
    // The user looked into the helper first, then at other sessions, and came back to the asker.
    for (const id of ["h1", "a", "b", "asker"]) client.open(id);
    const first = client.follow("h1");
    running.push({ stop: client.hold("h1") });
    client.follow("h2");
    ask(server, "h1", "x1", "ls");
    await until(() => client.canAnswer("h2"));
    await pause(100);
    expect({ canAnswer: client.canAnswer("h1"), sees: first.state.row(first.state.rowCount - 1)?.type, same: client.follow("h1") === first }).toEqual({ canAnswer: true, sees: "ask", same: true });
  });

  it("doesn't take an answer from what was saved, before the server said what is true", async () => {
    hello(server, "asker");
    ask(server, "h1", "old", "ls");
    const saved = { sessionId: "h1", savedAt: 1, seq: 1, rowCount: 1, rows: [{ id: "old", index: 0, firstSeq: 1, lastSeq: 1, ts: 1, type: "ask", title: "Run a command", detail: "ls", detailBytes: 2, options, state: "open", answer: null }] };
    const cache = { rows: async () => saved, sessions: async () => undefined, saveRows: async () => {}, saveSessions: async () => {}, clear: async () => {} } as never;
    const offline = connect({ cache, endpoint: () => Promise.reject(new Error("away")) });
    const view = offline.follow("h1");
    await until(() => view.state.loaded);
    expect([view.state.row(0)?.type, offline.canAnswer("h1"), offline.answer("h1", "old", "yes")]).toEqual(["ask", false, false]);
    expect(answers(server)).toEqual([]);
  });

  it("takes no answer while the connection is lost, and sends none later", async () => {
    hello(server, "asker");
    ask(server, "h1", "x1", "ls");
    const client = connect();
    client.open("asker");
    client.follow("h1");
    await until(() => client.canAnswer("h1"));
    server.drop();
    await until(() => !client.connected);
    expect(client.answer("h1", "x1", "yes")).toBe(false);
    await until(() => client.canAnswer("h1"));
    await pause(50);
    expect(answers(server)).toEqual([]);
  });

  it("answers the right server when two have the same ids", async () => {
    const [HOME, FAR] = ["a".repeat(64), "b".repeat(64)];
    const machine = (id: string, name: string): Machine => ({ id, name, addresses: [], lastSeen: null, lastChange: null, missing: null, problem: null, control: false });
    server.shared = { me: HOME, machines: [machine(HOME, "This Mac"), machine(FAR, "hetzner-1")], door: null, removedBy: null } as Shared;
    for (const one of [server, other]) ask(one, "h1", "same", one === server ? "ls" : "rm -rf build");
    const fleet = new Fleet({ endpoint: async () => ({ url: server.url, token: server.token }), other: async () => ({ url: other.url, token: other.token }), known: { get: () => [], set: () => {} }, frameHost, random: () => 0 });
    running.push(fleet);
    fleet.start();
    await until(() => fleet.sessions().length === 2);
    fleet.open("h1");
    const view = fleet.follow(`${FAR}~h1`);
    await until(() => fleet.canAnswer(`${FAR}~h1`) && fleet.canAnswer("h1"));
    expect(view.state.row(0)).toMatchObject({ id: "same", detail: "rm -rf build" });
    fleet.answer(`${FAR}~h1`, "same", "yes");
    await until(() => answers(other).length === 1);
    expect([answers(server).length, answers(other)[0], fleet.picked("h1", "same")]).toMatchObject([0, { sessionId: "h1", rowId: "same", optionId: "yes" }, undefined]);
  });

  it("keeps few sessions, however many are followed", async () => {
    const ids = Array.from({ length: 40 }, (_, i) => `s${i}`);
    for (const id of ids) hello(server, id);
    const client = connect();
    const open = client.open("s0");
    for (const id of ids) client.follow(id);
    await until(() => client.canAnswer("s39"));
    await pause(50);
    expect(Object.keys(client.lastSeqs()).length).toBeLessThanOrEqual(8);
    expect(client.open("s0")).toBe(open);
  });
});
