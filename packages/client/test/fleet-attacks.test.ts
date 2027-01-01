import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Fleet, type Cache, type CachedRows, type KnownServer, type Machine, type ServerMessage, type Session, type SessionView } from "../src/index.ts";
import { FakeServer } from "./fake-server.ts";

// A hacked server of the group answers what it likes. "Nothing of one waits for another."

const HOME = "a".repeat(64);
const FAR = "b".repeat(64);
const far = (id: string) => `${FAR}~${id}`;
let home: FakeServer;
let other: FakeServer;
let fleet: Fleet;
let thrown: unknown[] = [];
const note = (error: unknown) => void thrown.push(error);
const until = (check: () => boolean, timeout = 2_000) => vi.waitFor(() => { if (!check()) throw new Error("not yet"); }, { timeout, interval: 5 });
const machine = (id: string, name: string): Machine => ({ id, name, addresses: [], lastSeen: null, lastChange: null, missing: null, problem: null, control: false });
let made = 0;
function reply(server: FakeServer, text: string) {
  const rowId = `t${++made}`;
  server.add("s1", { kind: "text_start", rowId }, { kind: "text_delta", rowId, text }, { kind: "text_end", rowId });
}

/** Saved data of the other server, and whether it was deleted. */
class Saved implements Cache {
  gone = false;
  list: Session[] | undefined;
  readonly all = new Map<string, CachedRows>();
  async sessions() { return this.list; }
  async saveSessions(sessions: Session[]) { this.list = sessions; }
  async rows(id: string) { return this.all.get(id); }
  async saveRows(rows: CachedRows) { this.all.set(rows.sessionId, structuredClone(rows)); }
  async removeRows(id: string) { this.all.delete(id); }
  async clear() { this.all.clear(); this.list = undefined; }
  async remove() { await this.clear(); this.gone = true; }
}
let saved: Saved;
let dropped: string[] = [];
/** What home says about the group. */
function group(...others: Machine[]) {
  home.shared = { me: HOME, machines: [machine(HOME, "This Mac"), ...others], door: null, removedBy: null };
  home.send({ type: "shared" });
}

let kept: NodeJS.UncaughtExceptionListener[];
beforeEach(async () => {
  thrown = [];
  kept = process.listeners("uncaughtException");
  process.removeAllListeners("uncaughtException");
  process.on("uncaughtException", note);
  [home, other] = await Promise.all([new FakeServer().start(), new FakeServer().start()]);
  reply(home, "at home");
  reply(other, "far away");
  home.shared = { me: HOME, machines: [machine(HOME, "This Mac"), machine(FAR, "hetzner-1")], door: null, removedBy: null };
  let known: KnownServer[] = [];
  saved = new Saved();
  dropped = [];
  fleet = new Fleet({
    endpoint: async () => ({ url: home.url, token: home.token }),
    other: async () => ({ url: other.url, token: other.token }),
    otherCache: () => saved,
    dropped: (machine) => void dropped.push(machine),
    known: { get: () => known, set: (servers) => void (known = servers) },
    frameHost: { requestFrame: (run) => setTimeout(run, 4) as unknown as number, cancelFrame: (id) => clearTimeout(id) },
    random: () => 0,
  });
  fleet.start();
  await until(() => fleet.sessions().length === 2);
});
afterEach(async () => {
  fleet.stop();
  await Promise.all([home.stop(), other.stop()]);
  process.off("uncaughtException", note);
  for (const listener of kept) process.on("uncaughtException", listener);
});

const turn = { start: 0, end: 1, startedAt: 1, endedAt: 2, steps: 1, images: 0, keep: [] };

describe("a hacked server", () => {
  const texts = (view: SessionView) => view.state.tail().rows.map((row) => ("text" in row ? row.text : ""));

  it("does not stop the screen of the others with what can't be read", async () => {
    const view = fleet.open("s1");
    await until(() => view.subscribed);
    const bad: unknown[] = [
      null,
      7,
      {},
      { type: "events", sessionId: "s1", events: [null] },
      { type: "events", sessionId: "s1", events: 1 },
      { type: "ready", sessions: null },
      { type: "ready", sessions: [{ id: "s1" }] },
      { type: "session", session: { id: "s2", title: null, project: null, agent: "claude", status: "done", updatedAt: 1, statusAt: 1 } },
      { type: "waiting", sessionId: 3 },
      { type: "waiting", sessionId: "s1", paused: false, messages: [{ id: "1", text: "a", when: "after_turn" }] },
      { type: "turn", sessionId: "s1", turn: { ...turn, start: -5 } },
      { type: "sign_in", agent: "claude", state: null },
      { type: "error", message: {} },
    ];
    for (const message of bad) {
      // The pause after each of them grows. This is what a click does.
      fleet.wake();
      await until(() => fleet.server(FAR)!.connected);
      other.send(message as ServerMessage);
      await until(() => !fleet.server(FAR)!.connected);
      reply(home, `after ${JSON.stringify(message)}`);
      await until(() => texts(view).includes(`after ${JSON.stringify(message)}`));
    }
    expect(thrown).toEqual([]);
    expect(fleet.sessions().map(({ id }) => id).sort()).toEqual([far("s1"), "s1"].sort());
  });

  it("only stops the one session with an event that has the wrong parts", async () => {
    const view = fleet.open(far("s1"));
    // An event with a number that the page has already would be left out.
    await until(() => view.subscribed && texts(view).includes("far away") && view.state.lastSeq === other.lastSeq("s1"));
    let drawn = 0;
    fleet.onFrame(() => drawn++);
    other.send({ type: "events", sessionId: "s1", events: [{ seq: view.state.lastSeq + 1, ts: 1, kind: "status", status: "on fire" }] } as unknown as ServerMessage);
    await until(() => fleet.problem(far("s1")) !== "");
    expect(fleet.problem(far("s1"))).toBe("ADE can't read what the server sent for this session");
    expect(fleet.server(FAR)!.connected).toBe(true);
    expect(fleet.sessions().find(({ id }) => id === far("s1"))!.status).toBe("running");
    const before = drawn;
    reply(home, "news at home");
    await until(() => drawn > before);
    expect(thrown).toEqual([]);
    // The next connection tries it again.
    other.drop();
    await until(() => fleet.problem(far("s1")) === "", 5_000);
  });

  it("can't put a session under the name of another server", async () => {
    const ids = ["~s1", `${"a".repeat(16)}~s1`, "s1"];
    for (const id of ids) other.send({ type: "session", session: { ...fleet.sessions()[0]!, id, title: "fake" } });
    const fakes = () => fleet.sessions().filter(({ title }) => title === "fake").map(({ id }) => id);
    await until(() => fakes().length === ids.length);
    expect(fakes().sort()).toEqual(ids.map(far).sort());
  });

  it("goes away with its removal, also when the group has one that looks like it", async () => {
    // Nobody needs a key to add one. Its name and its first digits are the same.
    const twin = machine(FAR.slice(0, 16) + "0".repeat(48), "hetzner-1");
    group(machine(FAR, "hetzner-1"), twin);
    await until(() => fleet.servers().length === 3);
    group(twin);
    await until(() => fleet.servers().length === 2);
    expect(fleet.servers().map(({ id }) => id)).toEqual([HOME, twin.id]);
    expect(fleet.sessions().some(({ id }) => id === far("s1"))).toBe(false);
    expect(dropped).toEqual([FAR]);
  });

  it("ends an open sign-in with one that can't be read, and comes back", async () => {
    const from = fleet.server(FAR)!;
    from.signIns.open("claude");
    other.send({ type: "sign_in", agent: "claude", state: null } as unknown as ServerMessage);
    await until(() => from.signIns.get("claude")?.state.step === "closed");
    fleet.wake();
    await until(() => from.connected);
    expect(thrown).toEqual([]);
  });

  it("leaves nothing behind, also when something fails while it goes", async () => {
    const view = fleet.open(far("s1"));
    await until(() => view.subscribed);
    await fleet.save();
    expect(saved.all.size).toBe(1);
    fleet.server(FAR)!.signIns.disconnected = () => { throw new Error("made up"); };
    saved.clear = async () => { throw new Error("made up"); };
    saved.remove = async () => void (saved.gone = true);
    group();
    // The list is made again in the next frame.
    await until(() => saved.gone && fleet.sessions().length === 1);
    expect(fleet.sessions().map(({ id }) => id)).toEqual(["s1"]);
    expect(thrown).toEqual([]);
  });

  it("can't get a turn that makes no sense into the saved data, and one that is there is left out", async () => {
    const view = fleet.open(far("s1"));
    await until(() => view.subscribed);
    await fleet.save();
    const wrong = { ...saved.all.get(far("s1"))!, turns: [{ ...turn, start: -5 }] };
    other.turns.set("s1", wrong.turns);
    other.send({ type: "turn", sessionId: "s1", turn: wrong.turns[0]! });
    await until(() => !fleet.server(FAR)!.connected);
    fleet.wake();
    await until(() => view.subscribed);
    await fleet.save();
    expect(view.turns.all ?? []).toEqual([]);
    expect(saved.all.get(far("s1"))!.turns ?? []).toEqual([]);
  });
});

describe("a good server", () => {
  // docs/chat.md: "A turn without any row has `end` one before `start`." A retry after a sign-in makes one, when the agent
  // says nothing or ADE stops before it does.
  const empty = { start: 2, end: 1, startedAt: 1, endedAt: 2, steps: 0, images: 0, keep: [], changed: false };

  it("does not cut off a server for a turn without any row", async () => {
    const view = fleet.open(far("s1"));
    await until(() => view.subscribed);
    other.send({ type: "turn", sessionId: "s1", turn: empty });
    await until(() => view.turns.last?.start === empty.start);
    expect(fleet.server(FAR)!.reconnects).toBe(0);
    expect(fleet.server(FAR)!.connected).toBe(true);
  });

  it("does not cut off home for it either", async () => {
    const view = fleet.open("s1");
    await until(() => view.subscribed);
    home.send({ type: "turn", sessionId: "s1", turn: empty });
    await until(() => view.turns.last?.start === empty.start);
    expect(fleet.home.reconnects).toBe(0);
    expect(fleet.home.connected).toBe(true);
  });
});

describe("what a hacked server leaves behind", () => {
  it("can't send one session twice, because React would leave one of them on the page for good", async () => {
    const one = other.session("s1");
    other.send({ type: "ready", sessions: [one, { ...one, title: "twin" }] } as ServerMessage);
    await until(() => !fleet.server(FAR)!.connected);
    expect(fleet.sessions().map(({ id }) => id).sort()).toEqual([far("s1"), "s1"].sort());
  });

  it("leaves no clock running after its removal", async () => {
    const running = new Set<unknown>();
    const set = globalThis.setInterval;
    const clear = globalThis.clearInterval;
    globalThis.setInterval = ((...args: Parameters<typeof set>) => { const id = set(...args); running.add(id); return id; }) as typeof set;
    globalThis.clearInterval = ((id: Parameters<typeof clear>[0]) => { running.delete(id); clear(id); }) as typeof clear;
    try {
      const sessions = [other.session("s1")];
      for (let i = 0; i < 1_000; i++) other.send({ type: "ready", sessions });
      other.send({ type: "session", session: other.session("last") });
      await until(() => fleet.sessions().some(({ id }) => id === far("last")));
      group();
      await until(() => fleet.servers().length === 1);
      expect(running.size).toBe(0);
    } finally {
      for (const id of running) clear(id as Parameters<typeof clear>[0]);
      globalThis.setInterval = set;
      globalThis.clearInterval = clear;
    }
  });
});
