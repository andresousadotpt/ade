import { IDBFactory } from "fake-indexeddb";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Fleet, IndexedDbCache, NotLetIn, serverOf, type Problem, type Endpoint, type FleetOptions, type KnownServer, type Machine, type Shared } from "../src/index.ts";
import { FakeServer } from "./fake-server.ts";

const HOME = "a".repeat(64);
const FAR = "b".repeat(64);
const far = (id: string) => `${FAR}~${id}`;

let home: FakeServer;
let other: FakeServer;
const fleets: Fleet[] = [];
let known: KnownServer[];

const machine = (id: string, name: string): Machine => ({ id, name, addresses: [], lastSeen: null, lastChange: null, missing: null, problem: null, control: false });
const group = (...machines: Machine[]): Shared => ({ me: HOME, machines: [machine(HOME, "This Mac"), ...machines], door: null, removedBy: null });
const until = (check: () => boolean) => vi.waitFor(() => { if (!check()) throw new Error("not yet"); }, { timeout: 5_000, interval: 5 });
const stateOf = (fleet: Fleet, key = FAR) => fleet.servers().find((server) => server.key === key)?.state;

function connect(options: Partial<FleetOptions> = {}): Fleet {
  const fleet = new Fleet({
    endpoint: async () => ({ url: home.url, token: home.token }),
    other: async () => ({ url: other.url, token: other.token }),
    known: { get: () => known, set: (servers) => void (known = servers) },
    frameHost: { requestFrame: (run) => setTimeout(run, 4) as unknown as number, cancelFrame: (id) => clearTimeout(id) },
    random: () => 0,
    ...options,
  });
  fleets.push(fleet);
  fleet.start();
  return fleet;
}

let made = 0;
function reply(server: FakeServer, text: string, id = "s1") {
  const rowId = `t${++made}`;
  server.add(id, { kind: "text_start", rowId }, { kind: "text_delta", rowId, text }, { kind: "text_end", rowId });
}
const texts = (fleet: Fleet, id: string) => {
  const { state } = fleet.open(id);
  return Array.from({ length: state.rowCount }, (_, i) => state.row(i)).map((row) => (row && "text" in row ? row.text : ""));
};

beforeEach(async () => {
  [home, other] = await Promise.all([new FakeServer().start(), new FakeServer().start()]);
  reply(home, "at home");
  reply(other, "far away");
  home.shared = group(machine(FAR, "hetzner-1"));
  known = [];
});
afterEach(async () => {
  vi.useRealTimers();
  for (const fleet of fleets.splice(0)) fleet.stop();
  await Promise.all([home.stop(), other.stop()]);
});

describe("side chats", () => {
  it("are in no list, and stand by the session that they are about", async () => {
    const fleet = connect();
    await until(() => fleet.sessions().length === 2);
    reply(other, "an answer", "s2");
    other.tell("s2", { asker: "s1", side: true, status: "running" });
    await until(() => fleet.side(far("s1"))?.status === "running");
    expect(fleet.sessions().map(({ id }) => id).sort()).toEqual([far("s1"), "s1"].sort());
    expect(fleet.side("s1")).toBeUndefined();
    expect(fleet.session(far("s2"))?.asker).toBe(far("s1"));
    other.remove("s2");
    await until(() => fleet.side(far("s1")) === undefined);
  });
});

describe("on a phone", () => {
  it("connects to the others after a restart too, which is how the first code starts it", async () => {
    const fleet = new Fleet({ endpoint: async () => ({ url: home.url, token: home.token }), other: async () => ({ url: other.url, token: other.token }), known: { get: () => [], set: () => {} }, frameHost: { requestFrame: (run) => setTimeout(run, 4) as unknown as number, cancelFrame: (id) => clearTimeout(id) }, phone: true });
    fleets.push(fleet);
    fleet.restart();
    await until(() => fleet.sessions().length === 2);
  });

  it("needs only the names of the group", async () => {
    const { me, machines } = home.shared!;
    home.shared = { me, machines: machines.map(({ id, name, lastSeen }) => ({ id, name, lastSeen, client: false })) } as unknown as Shared;
    const fleet = connect({ phone: true });
    await until(() => stateOf(fleet) === "ready");
    expect(fleet.servers().map(({ name }) => name)).toEqual(["This Mac", "hetzner-1"]);
    expect(fleet.shared()).toMatchObject({ door: null, machines: [{ addresses: [] }, { addresses: [] }] });
  });

  it("says after each new connection whether someone looks", async () => {
    const fleet = connect({ phone: true });
    fleet.home.watch(true);
    const said = () => home.received.filter((message) => message.type === "watching").map((message) => message.on);
    await until(() => said().length > 0);
    const before = said().length;
    home.drop();
    await until(() => said().length > before);
    expect(new Set(said())).toEqual(new Set([true]));
    fleet.home.watch(false);
    await until(() => said().at(-1) === false);
    expect(other.received.some(({ type }) => type === "watching")).toBe(false);
  });
});

describe("several servers", () => {
  it("keeps sessions with the same id apart", async () => {
    const fleet = connect();
    await until(() => fleet.sessions().length === 2);
    expect(fleet.sessions().map(({ id }) => id)).toEqual(["s1", far("s1")]);
    expect(fleet.sessions().map(({ id }) => serverOf(id))).toEqual(["", FAR]);

    fleet.open("s1");
    await until(() => texts(fleet, "s1").join() === "at home");
    fleet.open(far("s1"));
    await until(() => texts(fleet, far("s1")).join() === "far away");

    other.requests.length = 0;
    await expect(fleet.prompt(far("s1"), "only there")).resolves.toEqual({ ok: true });
    expect(other.rows("s1").at(-1)).toMatchObject({ type: "user", text: "only there" });
    expect(home.rows("s1")).toHaveLength(1);
    expect(home.received.filter(({ type }) => type === "prompt")).toEqual([]);

    // The other server never hears of the prefix.
    await fleet.changes(far("s1"));
    fleet.stopTurn(far("s1"));
    const shell = fleet.of(far("s1")).terminals;
    shell.open(shell.nextId(), "shell", far("s1"), 80, 24, { data: () => {}, exit: () => {}, restarted: () => {} });
    await until(() => other.received.at(-1)?.type === "term_open");
    expect(JSON.stringify(other.received) + other.requests.join()).not.toContain(FAR);
    // And no two terminals have the same number.
    expect(fleet.home.terminals.nextId()).not.toBe(shell.nextId());

    const session = await fleet.server(FAR)!.createSession({ agent: "claude", folder: "/work", text: "new" });
    expect(serverOf(session.id)).toBe(FAR);
    await until(() => fleet.sessions().some(({ id }) => id === session.id));
    expect(fleet.ledger).toEqual({ gaps: 0, duplicates: 0 });
  });

  it("keeps tasks for several models with the same id apart", async () => {
    const several = { id: "g1", title: "Fix the login", base: "4f2c1ab", at: 0 };
    for (const server of [home, other]) server.about.set("s1", { several });
    const fleet = connect();
    await until(() => fleet.sessions().length === 2);
    expect(fleet.sessions().map((session) => session.several)).toEqual([several, { ...several, id: far("g1") }]);
  });

  it("shows what is there while another server never answers", async () => {
    const fleet = connect({ other: () => new Promise(() => {}) });
    await until(() => fleet.isConnected() && fleet.sessions().length === 1);
    fleet.open("s1");
    await until(() => texts(fleet, "s1").join() === "at home");
    expect(stateOf(fleet)).toBe("connecting");
    expect(fleet.isConnected(far("s1"))).toBe(false);
    expect(fleet.canAnswer(far("s1"))).toBe(false);
  });

  it("shows saved sessions of a server before anything has answered", async () => {
    const factory = new IDBFactory();
    const caches = { cache: new IndexedDbCache("home", factory), otherCache: (key: string) => new IndexedDbCache(key, factory) };
    const first = connect(caches);
    first.open(far("s1"));
    await until(() => known.length === 1);
    first.open(far("s1"));
    await until(() => texts(first, far("s1")).join() === "far away");
    await first.save();
    first.stop();
    expect(known).toMatchObject([{ id: FAR, name: "hetzner-1" }]);

    const never = (): Promise<Endpoint> => new Promise(() => {});
    const second = connect({ ...caches, endpoint: never, other: never });
    second.open(far("s1"));
    await until(() => second.sessions().length === 2 && texts(second, far("s1")).join() === "far away");
    expect(second.servers().map(({ name }) => name)).toEqual(["", "hetzner-1"]);

    // Out of the group, out of the app, and off the disk.
    const third = connect(caches);
    await until(() => third.isConnected(far("s1")));
    home.shared = group();
    home.send({ type: "shared" });
    await until(() => third.servers().length === 1 && third.sessions().length === 1);
    expect(third.knows(far("s1"))).toBe(false);
    expect(known).toEqual([]);
    await vi.waitFor(async () => expect((await factory.databases()).map(({ name }) => name)).toEqual(["home"]));
  });

  it("applies every event once after 20 dropped connections of one server", async () => {
    const fleet = connect();
    await until(() => fleet.isConnected(far("s1")));
    fleet.open(far("s1"));
    const there = fleet.server(FAR)!;
    for (let i = 0; i < 20; i++) {
      // Right after a drop, it can still look connected.
      await until(() => there.connected && there.reconnects === i);
      reply(other, `${i} `);
      other.drop();
      reply(other, `${i}b `);
    }
    await until(() => fleet.lastSeqs()[far("s1")] === other.lastSeq("s1"));
    expect(texts(fleet, far("s1"))).toEqual(other.rows("s1").map((row) => ("text" in row ? row.text : "")));
    expect(fleet.ledger).toEqual({ gaps: 0, duplicates: 0 });
    expect(there.reconnects).toBeGreaterThanOrEqual(19);
    expect(fleet.home.reconnects).toBe(0);
  }, 30_000);

  it("says which address answered, for as long as it does", async () => {
    let address = "http://hetzner-1.example.ts.net:41830";
    const fleet = connect({ other: async () => ({ url: other.url, token: other.token, address }) });
    await until(() => stateOf(fleet) === "ready" && fleet.servers()[1]!.address === address);
    address = "http://192.0.2.7:41830";
    other.drop();
    await until(() => fleet.servers()[1]!.address === address);
    await other.stop();
    await until(() => stateOf(fleet) === "reconnecting");
    expect(fleet.servers()[1]!.address).toBeUndefined();
    other = await new FakeServer().start();
  });

  it("says how each server is", async () => {
    let letIn = false;
    const fleet = connect({
      other: async () => {
        if (!letIn) throw new NotLetIn("no");
        return { url: other.url, token: other.token };
      },
    });
    await until(() => stateOf(fleet) === "refused");
    letIn = true;
    await until(() => stateOf(fleet) === "ready");
    expect(stateOf(fleet, "")).toBe("ready");

    letIn = false;
    // Its user took it back, and the server says so at once.
    other.close(4401);
    await until(() => stateOf(fleet) === "refused");
    letIn = true;
    await until(() => stateOf(fleet) === "ready");

    vi.useFakeTimers({ toFake: ["Date"] });
    await other.stop();
    await until(() => stateOf(fleet) === "reconnecting");
    const lost = Date.now();
    vi.setSystemTime(lost + 61_000);
    fleet.requestFrame();
    await until(() => stateOf(fleet) === "offline");
    expect(fleet.servers()[1]!.lastSeen).toBeLessThanOrEqual(lost);
    expect(stateOf(fleet, "")).toBe("ready");
    other = await new FakeServer().start();
  });

  it("keeps the problems of each server apart", async () => {
    const disk = (level: Problem["level"], free: number): Problem => ({ id: "disk:data", kind: "disk", level, since: 7, free, total: 80_000_000_000, holds: ["data", "copies"] });
    other.problems = [disk("warning", 3_200_000_000)];
    const fleet = connect();
    let told = 0;
    fleet.subscribeProblems(() => told++);
    const levels = () => fleet.servers().map(({ key }) => fleet.server(key)!.problems().map(({ level }) => level).join());
    await until(() => stateOf(fleet) === "ready" && stateOf(fleet, "") === "ready");
    // The one at home has an older version, and sends nothing.
    await until(() => levels().join("|") === "|warning");
    await until(() => told > 0);

    other.send({ type: "problems", problems: [disk("urgent", 600_000_000), { id: "power", kind: "battery" } as unknown as Problem] });
    await until(() => levels().join("|") === "|urgent");
    other.send({ type: "problems", problems: [] });
    await until(() => levels().join("|") === "|");
    home.send({ type: "problems", problems: [disk("warning", 4_000_000_000)] });
    await until(() => levels().join("|") === "warning|");

    // It comes back with the older version.
    home.problems = undefined;
    home.drop();
    await until(() => levels().join("|") === "|");

    // After a while away, nobody knows how full it is. At home, too, which never counts as offline.
    for (const server of [home, other]) server.send({ type: "problems", problems: [disk("urgent", 600_000_000)] });
    const known = () => ["", FAR].map((key) => fleet.problems(key).length).join();
    await until(() => known() === "1,1");
    vi.useFakeTimers({ toFake: ["Date"] });
    await home.stop();
    await until(() => stateOf(fleet, "") === "reconnecting");
    expect(known()).toBe("1,1");
    vi.setSystemTime(Date.now() + 61_000);
    expect(known()).toBe("0,1");
    vi.useRealTimers();
    home = await new FakeServer().start();

    other.space = { count: 4, bytes: 18_400_000_000 };
    await expect(fleet.at(FAR).copiesSpace()).resolves.toEqual({ count: 4, bytes: 18_400_000_000 });
    expect(home.requests.filter((request) => request.includes("/copies/"))).toEqual([]);
  });

  it("asks for a new pass before the old one ends, and keeps the connection", async () => {
    let passes = 0;
    const fleet = connect({ other: async () => ({ url: other.url, token: other.token, until: Date.now() + (++passes === 1 ? 1_000 : 3_600_000) }) });
    await until(() => fleet.isConnected(far("s1")));
    await until(() => fleet.agents(far("s1")) !== undefined);
    await Promise.all([fleet.changes(far("s1")), fleet.changes(far("s1"))]);
    await fleet.changes(far("s1"));
    expect(passes).toBe(2);
    expect(fleet.server(FAR)!.reconnects).toBe(0);
  });

  it("shows this computer as no server while it only controls others", async () => {
    home.shared = group(machine(FAR, "hetzner-1"), { ...machine("c".repeat(64), "mac-mini"), client: true });
    const fleet = connect({ homeRuns: false, homeName: "This Mac" });
    await until(() => stateOf(fleet) === "ready" && fleet.sessions().length === 1);
    expect(fleet.servers().map(({ name }) => name)).toEqual(["hetzner-1"]);
    expect(fleet.self()).toMatchObject({ key: "", id: HOME, name: "This Mac" });
    expect([fleet.has(""), fleet.knows("s1"), fleet.knows(far("s1"))]).toEqual([false, false, true]);
    await until(() => fleet.home.agents() !== undefined);

    // At once, because the page is drawn right after the user changed it.
    fleet.setHomeRuns(true);
    expect(fleet.servers().map(({ name }) => name)).toEqual(["This Mac", "hetzner-1"]);
    expect(fleet.sessions().map(({ id }) => id)).toEqual(["s1", far("s1")]);
    // Its server starts again, and can have other agents.
    expect(fleet.home.agents()).toBeUndefined();
    await until(() => fleet.home.isConnected() && fleet.home.agents() !== undefined);
    fleet.setHomeRuns(false);
    expect(fleet.servers().map(({ name }) => name)).toEqual(["hetzner-1"]);
    expect(fleet.sessions().map(({ id }) => id)).toEqual([far("s1")]);
  });

  it("draws one time for changes of all servers", async () => {
    let drawn = 0;
    const waiting: (() => void)[] = [];
    const fleet = connect({ batch: (update) => { drawn++; update(); }, frameHost: { requestFrame: (run) => waiting.push(run), cancelFrame: () => {} } });
    const frame = () => waiting.splice(0).forEach((run) => run());
    await until(() => { frame(); return fleet.sessions().length === 2 && fleet.isConnected(far("s1")) && fleet.agents(far("s1")) !== undefined; });
    let told = 0;
    fleet.subscribeSessions(() => told++);
    const before = fleet.sessions();
    frame();
    expect(fleet.sessions()).toBe(before);
    home.tell("s1", { title: "one" });
    other.tell("s1", { title: "two" });
    const titles = () => fleet.sessions().map(({ title }) => title).join();
    drawn = 0;
    await until(() => titles() === "one,two");
    frame();
    expect([drawn, told]).toEqual([1, 1]);
  });
});

describe("a phone that is removed", () => {
  /** An answer that was on its way brought the names of the other servers back. */
  it("keeps nothing of the group after it was told to forget", async () => {
    let release = () => {};
    const held = new Promise<void>((resolve) => (release = resolve));
    let asked = false;
    let answered = false;
    const slow: typeof fetch = async (input, init) => {
      const response = await fetch(input, init);
      if (String(input).endsWith("/shared")) {
        asked = true;
        await held;
        answered = true;
      }
      return response;
    };
    const fleet = connect({ phone: true, fetch: slow });
    await until(() => asked);
    // The phone is removed now.
    await fleet.forget();
    release();
    await until(() => answered);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(known).toEqual([]);
    expect(fleet.servers().map(({ key }) => key)).toEqual([""]);
    expect(fleet.shared()).toBeUndefined();
  });
});
