import { IDBFactory } from "fake-indexeddb";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { backoff } from "../src/connection.ts";
import { AdeClient, IndexedDbCache, type ClientOptions } from "../src/index.ts";
import { FakeServer } from "./fake-server.ts";

let server: FakeServer;
const clients: AdeClient[] = [];

function connect(options: Partial<ClientOptions> = {}): AdeClient {
  const client = new AdeClient({
    endpoint: async () => ({ url: server.url, token: server.token }),
    frameHost: { requestFrame: (run) => setTimeout(run, 4) as unknown as number, cancelFrame: (id) => clearTimeout(id) },
    random: () => 0,
    ...options,
  });
  clients.push(client);
  client.start();
  return client;
}

const until = (check: () => boolean) => vi.waitFor(() => { if (!check()) throw new Error("not yet"); }, { timeout: 5_000, interval: 5 });
const caughtUp = (client: AdeClient, id: string) => until(() => client.lastSeqs()[id] === server.lastSeq(id));

/** Every row the client has must be the same as the server's. */
function expectSameRows(client: AdeClient, id: string) {
  const { state } = client.open(id);
  const rows = server.rows(id);
  expect(state.rowCount).toBe(rows.length);
  let compared = 0;
  for (const row of rows) {
    const have = state.row(row.index);
    if (!have) continue;
    compared++;
    expect({ ...have, lastSeq: 0 }).toEqual({ ...row, lastSeq: 0 });
  }
  expect(compared).toBeGreaterThan(0);
  expect(client.ledger).toMatchObject({ gaps: 0, duplicates: 0 });
}

let made = 0;
function reply(id: string, pieces: number) {
  const rowId = `t${++made}`;
  server.add(id, { kind: "text_start", rowId });
  for (let i = 0; i < pieces; i++) server.add(id, { kind: "text_delta", rowId, text: `${i} ` });
  server.add(id, { kind: "text_end", rowId });
}

beforeEach(async () => {
  server = await new FakeServer().start();
  for (let i = 0; i < 30; i++) reply("s1", 3);
  reply("s2", 3);
});
afterEach(async () => {
  for (const client of clients.splice(0)) client.stop();
  await server.stop();
});

describe("live events", () => {
  it("loads the last rows, then follows", async () => {
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    reply("s1", 20);
    client.prompt("s1", "olá");
    await until(() => server.rows("s1").at(-1)?.type === "user");
    await caughtUp(client, "s1");
    expectSameRows(client, "s1");
  });

  it("tells only the listeners of rows that changed, once per frame", async () => {
    const client = connect();
    const view = client.open("s1");
    await caughtUp(client, "s1");
    server.add("s1", { kind: "text_start", rowId: "live" });
    await caughtUp(client, "s1");
    await new Promise((resolve) => setTimeout(resolve, 20));
    const index = view.state.rowCount - 1;
    const grew = vi.fn();
    const other = vi.fn();
    view.subscribeRow(index, grew);
    view.subscribeRow(index - 1, other);
    for (let i = 0; i < 50; i++) server.add("s1", { kind: "text_delta", rowId: "live", text: "x" });
    await until(() => (view.state.row(index) as { text: string }).text.length === 50);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(other).not.toHaveBeenCalled();
    expect(grew.mock.calls.length).toBeGreaterThan(0);
    expect(grew.mock.calls.length).toBeLessThan(50);
  });
});

describe("after a drop", () => {
  it("asks from the last applied event and does not fetch rows again", async () => {
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    const before = server.lastSeq("s1");
    const requests = server.requests.length;
    server.drop();
    reply("s1", 5);
    await until(() => client.reconnects === 1);
    await caughtUp(client, "s1");
    expect(server.received.filter((m) => m.type === "subscribe").at(-1)).toMatchObject({ sessionId: "s1", afterSeq: before });
    expect(server.requests.length).toBe(requests);
    expectSameRows(client, "s1");
  });

  it("loses and repeats nothing over many drops in two sessions", async () => {
    const client = connect();
    client.open("s1");
    client.open("s2");
    await caughtUp(client, "s1");
    let on = true;
    const load = (async () => {
      while (on) {
        reply("s1", 4);
        reply("s2", 4);
        await new Promise((resolve) => setTimeout(resolve, 2));
      }
    })();
    for (let i = 0; i < 25; i++) {
      await until(() => client.connected);
      await new Promise((resolve) => setTimeout(resolve, (i * 7) % 40));
      server.drop();
      await until(() => !client.connected);
    }
    on = false;
    await load;
    await caughtUp(client, "s1");
    await caughtUp(client, "s2");
    expectSameRows(client, "s1");
    expectSameRows(client, "s2");
    expect(client.reconnects).toBeGreaterThanOrEqual(24);
  }, 30_000);

  it("waits longer each time, with some randomness, up to a limit", () => {
    expect([0, 1, 2].map((n) => backoff(n, () => 1))).toEqual([100, 200, 400]);
    expect(backoff(0, () => 0)).toBe(50);
    expect(backoff(50, () => 1)).toBe(5_000);
  });
});

describe("bad deliveries", () => {
  it("ignores repeated events", async () => {
    server.tamper = (events) => [...events, ...events];
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    reply("s1", 10);
    await caughtUp(client, "s1");
    expectSameRows(client, "s1");
  });

  it("asks again when events are missing", async () => {
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    let lost = 0;
    server.tamper = (events) => (lost++ === 2 ? [] : events);
    reply("s1", 10);
    await caughtUp(client, "s1");
    expect(lost).toBeGreaterThan(3);
    expectSameRows(client, "s1");
  });

  it("starts from the last rows after a reset", async () => {
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    server.resetAfter = 10;
    server.drop();
    for (let i = 0; i < 150; i++) reply("s1", 2);
    await caughtUp(client, "s1");
    reply("s1", 3);
    await caughtUp(client, "s1");
    expect(server.requests.filter((r) => r.includes("s1/rows?limit")).length).toBe(2);
    expectSameRows(client, "s1");
  });

  it("starts from the last rows when the server drops a slow client", async () => {
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    server.send({ type: "reset", sessionId: "s1", seq: server.lastSeq("s1") });
    await until(() => server.requests.length === 2);
    reply("s1", 3);
    await caughtUp(client, "s1");
    expectSameRows(client, "s1");
  });
});

describe("older rows", () => {
  it("loads pages, and gets live text right for a row that was on its way", async () => {
    for (let i = 0; i < 300; i++) reply("s1", 1);
    server.add("s1", { kind: "text_start", rowId: "old" });
    for (let i = 0; i < 150; i++) reply("s1", 1);
    const client = connect();
    const view = client.open("s1");
    await caughtUp(client, "s1");
    const index = server.rows("s1").findIndex((r) => r.id === "old");
    let release = () => {};
    server.beforeRows = () => new Promise((resolve) => (release = resolve));
    client.need(view, index, index + 1);
    await until(() => server.requests.some((r) => r.includes("start=")));
    await new Promise((resolve) => setTimeout(resolve, 20));
    server.add("s1", { kind: "text_delta", rowId: "old", text: "late" });
    await caughtUp(client, "s1");
    server.beforeRows = async () => {};
    release();
    await until(() => {
      client.need(view, index, index + 1);
      return view.state.row(index) !== undefined;
    });
    expect(view.state.row(index)).toMatchObject({ text: "late" });
    expectSameRows(client, "s1");
  });
});

describe("hidden window", () => {
  it("does not draw or pile up events, and is right when it comes back", async () => {
    let visible = true;
    let updates = 0;
    const client = connect({
      visible: () => visible,
      batch: (update) => { updates++; update(); },
      // No animation frames at all, as in a hidden window.
      frameHost: { requestFrame: () => 0, cancelFrame: () => {} },
      maxQueuedEvents: 50,
    });
    const view = client.open("s1");
    await caughtUp(client, "s1");
    visible = false;
    const before = updates;
    reply("s1", 500);
    // Far sooner than the slow timer: the queue limit applied them.
    await until(() => view.state.lastSeq > server.lastSeq("s1") - 50);
    await caughtUp(client, "s1");
    expect(updates).toBe(before);
    visible = true;
    client.wake();
    await until(() => updates > before);
    expectSameRows(client, "s1");
  });
});

describe("cache", () => {
  it("shows saved rows before the server answers, then resumes by number", async () => {
    const factory = new IDBFactory();
    const cache = () => new IndexedDbCache("test", factory);
    const first = connect({ cache: cache() });
    first.open("s1");
    await caughtUp(first, "s1");
    await first.save();
    first.stop();
    const saved = server.lastSeq("s1");
    reply("s1", 4);
    const requests = server.requests.length;

    let allow = () => {};
    const gate = new Promise<void>((resolve) => (allow = resolve));
    const second = connect({ cache: cache(), endpoint: async () => { await gate; return { url: server.url, token: server.token }; } });
    const view = second.open("s1");
    await until(() => view.state.loaded);
    expect(view.source).toBe("cache");
    expect(view.state.lastSeq).toBe(saved);
    expect(second.sessions().map((s) => s.id)).toEqual(["s1", "s2"]);
    allow();
    await caughtUp(second, "s1");
    expect(server.requests.length).toBe(requests);
    expectSameRows(second, "s1");
  });

  it("drops saved rows that are newer than the server", async () => {
    const factory = new IDBFactory();
    const first = connect({ cache: new IndexedDbCache("test", factory) });
    first.open("s1");
    await caughtUp(first, "s1");
    await first.save();
    first.stop();
    server.replace("s1", { kind: "user", rowId: "new", text: "other data" });
    const second = connect({ cache: new IndexedDbCache("test", factory) });
    second.open("s1");
    await until(() => second.connected);
    await caughtUp(second, "s1");
    expectSameRows(second, "s1");
  });

  it("keeps a limited number of sessions", async () => {
    const cache = new IndexedDbCache("limit", new IDBFactory());
    for (let i = 0; i < 40; i++) await cache.saveRows({ sessionId: `s${i}`, rows: [], seq: 0, rowCount: 0, savedAt: i });
    expect(await cache.rows("s0")).toBeUndefined();
    expect(await cache.rows("s39")).toBeDefined();
  });
});

describe("many sessions", () => {
  it("stops following the ones used longest ago", async () => {
    const client = connect({ maxWarmSessions: 1 });
    client.open("s1");
    await caughtUp(client, "s1");
    client.open("s2");
    await caughtUp(client, "s2");
    expect(Object.keys(client.lastSeqs())).toEqual(["s2"]);
    await until(() => server.received.some((m) => m.type === "unsubscribe" && m.sessionId === "s1"));
    client.open("s1");
    await caughtUp(client, "s1");
    expectSameRows(client, "s1");
  });
});

describe("terminals", () => {
  it("routes bytes by number and opens again after a drop", async () => {
    const client = connect();
    await until(() => client.connected);
    const got: string[] = [];
    const restarted = vi.fn();
    client.terminals.open(7, "shell", 80, 24, { data: (b) => got.push(new TextDecoder().decode(b)), exit: () => {}, restarted });
    client.terminals.received(new Uint8Array([7, 0, 0, 0, 104, 105]).buffer);
    client.terminals.received(new Uint8Array([8, 0, 0, 0, 110, 111]).buffer);
    expect(got).toEqual(["hi"]);
    await until(() => server.received.some((m) => m.type === "term_open"));
    server.drop();
    await until(() => client.reconnects === 1);
    expect(restarted).toHaveBeenCalledOnce();
    await until(() => server.received.filter((m) => m.type === "term_open").length === 2);
  });
});
