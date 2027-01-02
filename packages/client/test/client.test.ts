import { IDBFactory } from "fake-indexeddb";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { backoff } from "../src/connection.ts";
import { AdeClient, IndexedDbCache, SignedOut, VariablesExist, type ClientOptions, type Image, type Option, type SignInMethod, type SignInState, type Turn, type Waiting } from "../src/index.ts";
import { Turns } from "../src/turns.ts";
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
const askedForRows = () => server.requests.filter((path) => path.includes("/rows")).length;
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
    const requests = askedForRows();
    server.drop();
    reply("s1", 5);
    await until(() => client.reconnects === 1);
    await caughtUp(client, "s1");
    expect(server.received.filter((m) => m.type === "subscribe").at(-1)).toMatchObject({ sessionId: "s1", afterSeq: before });
    expect(askedForRows()).toBe(requests);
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
    // The rows come over HTTP, so they can be here before the subscription is there.
    await until(() => server.received.some((m) => m.type === "subscribe"));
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
    await until(() => askedForRows() === 2);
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
    const requests = askedForRows();

    let allow = () => {};
    const gate = new Promise<void>((resolve) => (allow = resolve));
    const second = connect({ cache: cache(), endpoint: async () => { await gate; return { url: server.url, token: server.token }; } });
    const view = second.open("s1");
    // The list and the rows are two reads, and either can be first.
    await until(() => view.state.loaded && second.sessions().length > 0);
    expect(view.source).toBe("cache");
    expect(view.state.lastSeq).toBe(saved);
    expect(second.sessions().map((s) => s.id)).toEqual(["s1", "s2"]);
    allow();
    await caughtUp(second, "s1");
    expect(askedForRows()).toBe(requests);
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

  it("throws away what an older version saved", async () => {
    const factory = new IDBFactory();
    await new Promise<void>((resolve) => {
      const request = factory.open("test", 1);
      request.onupgradeneeded = () => {
        request.result.createObjectStore("meta").put([{ id: "old" }], "sessions");
        request.result.createObjectStore("rows", { keyPath: "sessionId" });
      };
      request.onsuccess = () => { request.result.close(); resolve(); };
    });
    const cache = new IndexedDbCache("test", factory);
    expect(await cache.sessions()).toBeUndefined();
    await cache.saveRows({ sessionId: "s1", rows: [], seq: 0, rowCount: 0, savedAt: 1 });
    expect(await cache.rows("s1")).toBeDefined();
  });

  it("forgets a session that the user deleted, also when it was away then", async () => {
    const cache = new IndexedDbCache("test", new IDBFactory());
    const client = connect({ cache });
    for (const id of ["s1", "s2"]) {
      client.open(id);
      await caughtUp(client, id);
    }
    await client.save();
    server.remove("s1");
    await until(() => client.sessions().length === 1);
    expect(client.isGone("s1")).toBe(true);
    await vi.waitFor(async () => expect([await cache.rows("s1"), (await cache.sessions())?.map(({ id }) => id)]).toEqual([undefined, ["s2"]]));
    expect(await cache.rows("s2")).toBeDefined();

    client.stop();
    server.remove("s2");
    reply("s3", 1);
    client.start();
    await until(() => client.sessions().length === 1 && client.sessions()[0]!.id === "s3");
    expect(client.isGone("s2")).toBe(true);
    await vi.waitFor(async () => expect(await cache.rows("s2")).toBeUndefined());
    // Its data was brought back.
    reply("s2", 1);
    client.restart();
    await until(() => client.sessions().length === 2);
    expect(client.isGone("s2")).toBe(false);
  });

  it("keeps a limited number of sessions", async () => {
    const cache = new IndexedDbCache("limit", new IDBFactory());
    for (let i = 0; i < 40; i++) await cache.saveRows({ sessionId: `s${i}`, rows: [], seq: 0, rowCount: 0, savedAt: i });
    expect(await cache.rows("s0")).toBeUndefined();
    expect(await cache.rows("s39")).toBeDefined();
  });
});

const options: Option[] = [
  { id: "yes", name: "Yes", kind: "allow_once" },
  { id: "no", name: "No", kind: "reject_once" },
];
const ask = (rowId: string, detail = "ls") =>
  server.add("s1", { kind: "ask", rowId, title: "Run a command", detail, detailBytes: detail.length, options });
const answers = () => server.received.filter((m) => m.type === "answer");

describe("a session next to the open one", () => {
  it("can be answered, and never closes the open one", async () => {
    server.add("s2", { kind: "user", rowId: "u2", text: "Hello" });
    const client = connect({ maxWarmSessions: 1 });
    const open = client.open("s2");
    await until(() => client.canAnswer("s2"));
    ask("a1");
    const view = client.follow("s1");
    await until(() => client.canAnswer("s1") && client.canAnswer("s2"));
    expect(client.follow("s1")).toBe(view);
    const at = view.state.rowCount - 1;
    expect(view.state.row(at)).toMatchObject({ id: "a1", state: "open" });
    expect(client.answer("s1", "a1", "yes")).toBe(true);
    await until(() => answers().length === 1);
    expect(answers()[0]).toMatchObject({ sessionId: "s1", rowId: "a1", optionId: "yes" });
    server.add("s1", { kind: "ask_end", rowId: "a1", answer: "yes" });
    await until(() => view.state.row(at)?.type === "ask" && (view.state.row(at) as { state: string }).state === "answered");
    expect(client.open("s2")).toBe(open);
  });
});

describe("sending a message", () => {
  it("ends when the message is in the session", async () => {
    const client = connect();
    client.open("s1");
    await until(() => client.canAnswer("s1"));
    const sent = client.prompt("s1", "go on");
    expect(client.isSending("s1")).toBe(true);
    expect(await client.prompt("s1", "again")).toMatchObject({ ok: false });
    expect(await sent).toEqual({ ok: true });
    expect(client.isSending("s1")).toBe(false);
  });

  it("says why the server refused it", async () => {
    const client = connect();
    client.open("s1");
    await until(() => client.canAnswer("s1"));
    server.refuse = "prompt";
    expect(await client.prompt("s1", "go on")).toEqual({ ok: false, message: "The agent is still working" });
    expect(client.problem("s1")).toBe("The agent is still working");
    server.refuse = undefined;
    expect(await client.prompt("s1", "go on")).toEqual({ ok: true });
    expect(client.problem("s1")).toBe("");
  });

  it("knows after a drop whether it arrived", async () => {
    const client = connect();
    client.open("s1");
    await until(() => client.canAnswer("s1"));
    // The same words earlier in the session do not count.
    expect(await client.prompt("s1", "same words")).toEqual({ ok: true });
    server.lose = "prompt";
    const never = client.prompt("s1", "same words");
    server.drop();
    expect(await never).toEqual({ ok: false, message: "Not sent. The connection was lost" });
    server.lose = undefined;

    server.tamper = () => [];
    const arrived = client.prompt("s1", "saved, but nobody was told");
    await until(() => server.rows("s1").at(-1)!.type === "user" && server.lastSeq("s1") > client.lastSeqs().s1!);
    server.tamper = (events) => events;
    server.drop();
    // By now something else can be true, so nothing more happens by itself.
    expect(await arrived).toEqual({ ok: true, late: true });
    await caughtUp(client, "s1");
    expectSameRows(client, "s1");
  });

  it("refuses at once without a connection", async () => {
    const client = connect({ endpoint: () => new Promise(() => {}) });
    client.open("s1");
    expect(await client.prompt("s1", "hi")).toMatchObject({ ok: false });
    expect(client.problem("s1")).toBe("Not sent. Reconnecting");
    expect(client.stopTurn("s1")).toBe(false);
  });
});

describe("approvals", () => {
  it("answers once, and waits for the server", async () => {
    const client = connect();
    const view = client.open("s1");
    ask("a1");
    ask("a2");
    await until(() => view.state.rowCount === 32 && client.canAnswer("s1"));
    expect(client.answer("s1", "a1", "yes")).toBe(true);
    expect(client.answer("s1", "a1", "no")).toBe(false);
    expect([client.picked("s1", "a1"), client.picked("s1", "a2")]).toEqual(["yes", undefined]);
    expect(client.askCount("s1")).toBe(2);
    await until(() => client.picked("s1", "a1") === undefined);
    expect(client.askCount("s1")).toBe(1);
    expect(view.state.row(30)).toMatchObject({ state: "answered", answer: "yes" });
    expect(view.state.row(31)).toMatchObject({ state: "open", answer: null });
    expect(answers()).toHaveLength(1);
    client.stopTurn("s1");
    await until(() => (view.state.row(31) as { state: string }).state === "cancelled");
    expectSameRows(client, "s1");
  });

  it("can be answered again after the server refused", async () => {
    const client = connect();
    const view = client.open("s1");
    ask("a1");
    await until(() => view.state.rowCount === 31 && client.canAnswer("s1"));
    server.refuse = "answer";
    client.answer("s1", "a1", "yes");
    await until(() => client.problem("s1") !== "");
    expect(client.picked("s1", "a1")).toBeUndefined();
    server.refuse = undefined;
    expect(client.answer("s1", "a1", "no")).toBe(true);
  });

  it("never sends an answer later, and is possible again after a drop", async () => {
    const client = connect();
    const view = client.open("s1");
    ask("a1");
    await until(() => view.state.rowCount === 31 && client.canAnswer("s1"));
    server.lose = "answer";
    client.answer("s1", "a1", "yes");
    await until(() => answers().length === 1);
    server.lose = undefined;
    server.drop();
    await until(() => !client.connected);
    expect(client.answer("s1", "a1", "yes")).toBe(false);
    await until(() => client.canAnswer("s1"));
    expect(client.picked("s1", "a1")).toBeUndefined();
    expect(answers()).toHaveLength(1);
    expect(view.state.row(30)).toMatchObject({ state: "open" });
  });

  it("gives the full text with its size in bytes", async () => {
    const client = connect();
    await until(() => client.connected);
    server.texts.set("a1", "\ufeffecho olá");
    expect(await client.fullText("s1", "a1")).toEqual({ text: "\ufeffecho olá", bytes: 12 });
    await expect(client.fullText("s1", "nothing")).rejects.toThrow("404");
  });
});

describe("questions", () => {
  const fields = [{ key: "a", title: "A", description: "", required: true, type: "text" as const, default: null, maxLength: null }];

  it("replies once, and never later by itself", async () => {
    const client = connect();
    const view = client.open("s1");
    await caughtUp(client, "s1");
    server.add("s1", { kind: "question", rowId: "q", message: "Which?", fields });
    await until(() => view.state.card !== undefined);
    server.lose = "reply";
    expect(client.reply("s1", "q", "answered", { a: "one" })).toBe(true);
    expect(client.reply("s1", "q", "declined")).toBe(false);
    expect(client.picked("s1", "q")).toBe("answered");
    server.drop();
    expect(await vi.waitFor(() => { if (client.connected) throw new Error("not yet"); return client.reply("s1", "q", "declined"); })).toBe(false);
    server.lose = undefined;
    await until(() => client.canAnswer("s1") && client.picked("s1", "q") === undefined);
    expect(client.reply("s1", "q", "answered", { a: "two" })).toBe(true);
    await until(() => view.state.card === undefined);
    await caughtUp(client, "s1");
    expectSameRows(client, "s1");
    expect(view.state.row(30)).toMatchObject({ state: "answered", content: { a: "two" } });
  });

  it("stays open after a refusal", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const client = connect();
    const view = client.open("s1");
    await caughtUp(client, "s1");
    server.add("s1", { kind: "question", rowId: "q", message: "Which?", fields });
    await until(() => view.state.card !== undefined);
    server.refuse = "reply";
    client.reply("s1", "q", "answered", { a: "" });
    await until(() => client.problem("s1") !== "");
    expect([client.picked("s1", "q"), view.state.card?.id]).toEqual([undefined, "q"]);
  });
});

describe("values and commands", () => {
  const secret = { kind: "secret", rowId: "v", name: "DATABASE_URL", reason: "to migrate", usedFor: null, environment: "development", project: "demo" } as const;
  const command = { kind: "command", rowId: "c", command: "pnpm db:migrate", names: ["DATABASE_URL"] as string[], environment: "development", folder: "", state: "waiting" } as const;
  const VALUE = "made-up-value-1234";

  it("sends a value once, and keeps it nowhere", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const factory = new IDBFactory();
    const client = connect({ cache: new IndexedDbCache("values", factory) });
    const view = client.open("s1");
    await caughtUp(client, "s1");
    server.add("s1", secret, { kind: "status", status: "needs_you" });
    await until(() => client.card("s1")?.id === "v");
    expect(client.sessions().find((s) => s.id === "s1")?.waiting).toBe("value");
    const answer = { result: "saved", value: VALUE, allProjects: false, environment: "development" } as const;
    const [first, second] = [client.answerSecret("s1", "v", answer), client.answerSecret("s1", "v", { result: "declined" })];
    expect(client.picked("s1", "v")).toBe("saved");
    expect([await first, await second]).toEqual([{ ok: true }, { ok: false, message: "" }]);
    await until(() => client.card("s1") === undefined && client.picked("s1", "v") === undefined);
    expect(server.values.get("v")).toBe(VALUE);
    // Too late, and the error says nothing about the value.
    expect(await client.answerSecret("s1", "v", answer)).toEqual({ ok: false, message: "This is not open any more" });
    await client.save();
    const cached = await new IndexedDbCache("values", factory).rows("s1");
    expect(JSON.stringify([cached, await new IndexedDbCache("values", factory).sessions(), server.received, warn.mock.calls, client.problem("s1"), view.state.tail()])).not.toContain(VALUE);
    expect(cached?.rows.at(-1)).toMatchObject({ type: "secret", state: "saved" });
  });

  it("keeps what an agent proposes until the user sends it, and says where it is then", async () => {
    const client = connect();
    const view = client.open("s1");
    await caughtUp(client, "s1");
    server.add("s1", { kind: "proposal", rowId: "p", what: "reply", title: "", text: "It stops at 410 now.", to: "by lena-h", commentId: "c12", item: { app: "github", address: "https://github.com", project: "acme/acme-api", kind: "change", number: 318 } });
    server.tell("s1", { status: "needs_you", waiting: "proposal" });
    await until(() => client.card("s1")?.id === "p" && client.sessions().find((s) => s.id === "s1")?.waiting === "proposal");
    const url = "https://github.com/acme/acme-api/pull/318";
    expect(await client.answerProposal("s1", "p", "sent", url)).toEqual({ ok: true });
    await until(() => client.card("s1") === undefined);
    expect(view.state.tail().rows.at(-1)).toMatchObject({ type: "proposal", state: "sent", url });
    expect(await client.answerProposal("s1", "p", "declined")).toEqual({ ok: false, message: "This is not open any more" });
  });

  it("lets a command run, and can answer again after the server was away", async () => {
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    server.add("s1", command);
    await until(() => client.card("s1") !== undefined);
    const away = connect({ fetch: async (input, init) => { if (init?.method === "POST") throw new TypeError("no"); return fetch(input, init); } });
    away.open("s1");
    await until(() => away.card("s1") !== undefined && away.canAnswer("s1"));
    expect(await away.answerCommand("s1", "c", "once", null)).toEqual({ ok: false, message: "The server did not answer" });
    expect(away.picked("s1", "c")).toBeUndefined();
    expect(await client.answerCommand("s1", "c", "once", null)).toEqual({ ok: true });
    await until(() => client.card("s1") === undefined);
    expectSameRows(client, "s1");
  });

  it("does not take a message from ADE for one of the user", async () => {
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    server.lose = "prompt";
    void client.prompt("s1", "DATABASE_URL is available");
    server.add("s1", { kind: "user", rowId: "ade", text: "DATABASE_URL is available", from: "ade" });
    await caughtUp(client, "s1");
    expect(client.isSending("s1")).toBe(true);
    expectSameRows(client, "s1");
  });

  it("lists, adds, changes and removes variables", async () => {
    const client = connect();
    const news = vi.fn();
    client.onVariables(news);
    await until(() => client.connected);
    server.projects = [{ key: "/work/demo", name: "demo" }];
    const entry = { name: "DATABASE_URL", kind: "secret", value: VALUE, project: "/work/demo", environment: null } as const;
    await client.addVariables([entry], false);
    const refused = await client.addVariables([entry], false).catch((error: unknown) => error);
    expect(refused).toBeInstanceOf(VariablesExist);
    expect((refused as VariablesExist).names).toEqual(["DATABASE_URL"]);
    await client.addVariables([entry], true);
    const { variables } = await client.variables();
    expect(variables).toMatchObject([{ name: "DATABASE_URL", value: null, project: { name: "demo" } }]);
    await expect(client.changeVariable(variables[0]!.id, { kind: "plain" })).rejects.toThrow("A secret can't become plain");
    await client.removeVariable(variables[0]!.id);
    expect((await client.variables()).variables).toEqual([]);
    await until(() => news.mock.calls.length === 3);
  });

  it("saves keys that were found in a message, and doesn't replace a value", async () => {
    const client = connect();
    await until(() => client.connected);
    const found = { in: { session: "s1" }, secrets: [{ name: "DATABASE_URL", value: VALUE }], allProjects: false, environment: null };
    await client.saveFound(found);
    await client.saveFound(found);
    expect(server.found).toEqual([found, found]);
    const refused = await client.saveFound({ ...found, secrets: [{ name: "DATABASE_URL", value: "another one" }] }).catch((error: unknown) => error);
    expect(refused).toBeInstanceOf(VariablesExist);
    expect((refused as VariablesExist).names).toEqual(["DATABASE_URL"]);
    expect(String(refused)).not.toContain("another one");
  });

  it("asks again for the commands of a terminal when they change, and after a new connection", async () => {
    const client = connect();
    let waiting: string[] = [];
    client.onRuns(() => void client.runs().then(({ runs }) => (waiting = runs.map(({ id }) => id))));
    await until(() => client.connected);
    const run = { at: 1, command: "pnpm db:migrate", folder: "/work", project: "work", environment: "development", names: ["DATABASE_URL"] } as const;
    server.tellRuns([{ id: "r1", ...run, names: [...run.names] }]);
    await until(() => waiting.join() === "r1");
    await client.answerRun("r1", "once");
    await until(() => waiting.length === 0);
    expect(server.runAnswers).toEqual([["r1", "once"]]);
    await expect(client.answerRun("r1", "once")).rejects.toThrow("This is not open any more");
    server.runs = [{ id: "r2", ...run, names: [...run.names] }];
    client.restart();
    await until(() => waiting.join() === "r2");
  });
});

describe("the state of a session", () => {
  const of = (client: AdeClient) => client.sessions().find((s) => s.id === "s1")!;

  it("says at once what it waits for, and since when", async () => {
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    server.add("s1", { kind: "question", rowId: "q", message: "Which?", fields: [] }, { kind: "status", status: "needs_you" });
    await until(() => of(client).status === "needs_you");
    expect(of(client)).toMatchObject({ waiting: "question", statusAt: 0 });
  });

  it("can be settled only when it is done", async () => {
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    await client.settle("s1", true);
    expect([of(client).settled, client.problem("s1")]).toEqual([false, "Only a finished session can be settled"]);
    server.status = "done";
    await client.settle("s1", true);
    expect(of(client).settled).toBe(true);
    server.add("s1", { kind: "status", status: "running" });
    await until(() => of(client).status === "running");
    expect(of(client).settled).toBe(false);
  });
  it("saves that it is snoozed, also when nothing else happens", async () => {
    const cache = new IndexedDbCache("test", new IDBFactory());
    const client = connect({ cache });
    await until(() => client.connected);
    expect(await client.snooze("s1", 5)).toBe("");
    expect(of(client).snoozed?.until).toBe(5);
    await vi.waitFor(async () => expect((await cache.sessions())?.find(({ id }) => id === "s1")?.snoozed?.until).toBe(5), { timeout: 5_000 });
    await client.snooze("s1", null);
    expect(of(client).snoozed).toBeNull();
  });
});

describe("the choices of an agent", () => {
  const choices = ["small", "large"].map((value) => ({ value, name: value, description: "", group: null }));
  const now = (client: AdeClient) => client.options.get("s1")?.[0]?.value;

  it("shows a choice at once, and the real one after a refusal", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    server.options = [{ id: "model", name: "Model", category: "model", value: "small", choices }];
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    expect(client.options.get("s1")).toBeUndefined();
    await client.options.load("s1");
    expect(now(client)).toBe("small");
    expect(client.setOption("s1", "model", "large")).toBe(true);
    expect(now(client)).toBe("large");
    await until(() => server.options[0]!.value === "large");
    await until(() => server.requests.filter((r) => r.endsWith("/options")).length === 2);
    server.refuse = "set_option";
    client.setOption("s1", "model", "small");
    await until(() => client.problem("s1") !== "");
    await until(() => now(client) === "large");
  });
});

describe("the composer's lists", () => {
  it("asks for the commands again when the server says that they changed", async () => {
    const names = (client: AdeClient) => client.commands.get("s1")?.map(({ name }) => name);
    const named = (name: string) => [{ name, description: "", hint: null }];
    server.commands = named("one");
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    expect(names(client)).toBeUndefined();
    await client.commands.load("s1");
    expect(names(client)).toEqual(["one"]);
    server.commands = named("two");
    server.send({ type: "commands", sessionId: "s1" });
    await until(() => names(client)?.[0] === "two");
  });

  it("knows whom the agent can give work to, also on servers that answer later", async () => {
    const agent = { id: "codex", name: "Codex", models: [{ value: "g", name: "GPT" }] };
    server.names = { agents: [agent], servers: [{ machine: "a1", name: "", agents: false }, { machine: "b2", name: "mac-mini", agents: true }, { machine: "c3", name: "homelab", agents: true }] };
    server.there.set("b2", [agent]);
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    await client.names.load("s1");
    expect(client.names.get("s1")).toEqual({ ...server.names, there: new Map([["b2", [agent]], ["c3", null]]) });
    const asked = server.requests.length;
    await client.names.load("s1");
    expect(server.requests).toHaveLength(asked);
    await client.names.load("s1", Date.now() + 61_000);
    expect(server.requests).toHaveLength(asked + 3);

    const view = client.open("s1");
    const named = [{ text: "Codex", agent: "codex", server: "b2" }];
    expect(await client.prompt("s1", "ask @Codex", { named })).toEqual({ ok: true });
    expect(view.state.row(view.state.rowCount - 1)).toMatchObject({ type: "user", text: "ask @Codex", named });
  });

  it("has no names on a server that is too old, and asks again later", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const client = connect();
    client.open("s1");
    await caughtUp(client, "s1");
    await client.names.load("s1");
    expect(client.names.get("s1")).toBeUndefined();
    server.names = { agents: [], servers: [] };
    const asked = server.requests.length;
    await client.names.load("s1");
    expect(server.requests).toHaveLength(asked);
    await client.names.load("s1", Date.now() + 11_000);
    expect(client.names.get("s1")).toEqual({ agents: [], servers: [], there: new Map() });
  });

  it("sends the files of a message, and shows them in the chat", async () => {
    const client = connect();
    const view = client.open("s1");
    await caughtUp(client, "s1");
    expect(await client.prompt("s1", "see @a.ts", { files: ["a.ts"] })).toEqual({ ok: true });
    expect(view.state.row(view.state.rowCount - 1)).toMatchObject({ type: "user", text: "see @a.ts", files: ["a.ts"] });
    expect(await client.prompt("s1", "none")).toEqual({ ok: true });
    expect(view.state.row(view.state.rowCount - 1)).not.toHaveProperty("files");
  });
});

describe("signing in", () => {
  const terminalMethod: SignInMethod = { id: "cli", name: "Terminal", description: "", type: "terminal", command: ["agent", "login"], env: {}, refused: null };
  const agentMethod: SignInMethod = { ...terminalMethod, id: "web", type: "agent", command: [] };
  const choose: SignInState = { step: "choose", status: "signed_out", accounts: [], methods: [terminalMethod, agentMethod], canSignOut: false, error: null };
  const say = (state: SignInState, agent = "one") => server.send({ type: "sign_in", agent, state });
  const sent = (type: string) => server.received.filter((m) => m.type === type);
  const step = (client: AdeClient) => client.signIns.get("one")?.state.step;

  async function opened() {
    const client = connect();
    await until(() => client.connected);
    client.signIns.open("one");
    expect(step(client)).toBe("starting");
    say(choose);
    await until(() => step(client) === "choose");
    return client;
  }

  it("goes through a link to the end, and can then retry", async () => {
    const client = await opened();
    client.signIns.start("one", agentMethod);
    expect(client.signIns.get("one")).toMatchObject({ waiting: true, state: { step: "choose" } });
    say({ step: "working", methodId: "web", link: { id: "l1", url: "https://example.com/", message: "" } });
    await until(() => step(client) === "working");
    client.signIns.answerLink("one", "another", true);
    client.signIns.answerLink("one", "l1", true);
    say({ step: "done" });
    await until(() => step(client) === "done");
    client.signIns.close("one");
    client.open("s1");
    expect(client.retry("s1")).toBe(true);
    await until(() => sent("retry").length === 1);
    expect(sent("sign_in_start")).toEqual([{ type: "sign_in_start", agent: "one", methodId: "web" }]);
    expect(sent("sign_in_link")).toEqual([{ type: "sign_in_link", agent: "one", linkId: "l1", accept: true }]);
    // The server ended it already.
    expect(sent("sign_in_close")).toEqual([]);
  });

  it("never starts a refused method, or a terminal method without its terminal", async () => {
    const client = await opened();
    client.signIns.start("one", { ...agentMethod, refused: "It sets PATH" });
    client.signIns.start("one", terminalMethod);
    client.signIns.signOut("one");
    await until(() => sent("sign_out").length === 1);
    expect(sent("sign_in_start")).toEqual([]);
  });

  it("does not open its terminal again after a drop", async () => {
    const client = await opened();
    const got: string[] = [];
    const handlers = { data: (b: Uint8Array) => got.push(new TextDecoder().decode(b)), exit: vi.fn(), restarted: vi.fn() };
    const termId = client.terminals.adopt(80, 24, handlers);
    client.signIns.start("one", terminalMethod, { termId, cols: 80, rows: 24 });
    client.terminals.received(new Uint8Array([termId, 0, 0, 0, 104, 105]).buffer);
    client.terminals.input(termId, "x");
    await until(() => sent("term_input").length === 1);
    expect(got).toEqual(["hi"]);
    server.drop();
    await until(() => client.reconnects === 1);
    expect(client.signIns.get("one")!.state).toMatchObject({ step: "closed", error: expect.stringContaining("connection was lost") });
    client.terminals.close(termId);
    await client.loadAgents();
    expect([sent("term_open"), sent("term_close"), sent("sign_in_open").length, sent("sign_in_start").length]).toEqual([[], [], 1, 1]);
    expect(handlers.restarted).not.toHaveBeenCalled();
    client.signIns.open("one");
    expect(step(client)).toBe("starting");
  });

  it("does not mix up the last one with the next one", async () => {
    const client = await opened();
    client.signIns.close("one");
    client.signIns.open("one");
    say({ ...choose, error: "old" } as SignInState);
    say({ step: "closed", error: null });
    say({ step: "starting" });
    say({ ...choose, error: "new" } as SignInState);
    say(choose, "nobody asked");
    await until(() => step(client) === "choose");
    expect(client.signIns.get("one")!.state).toMatchObject({ error: "new" });
    expect(client.signIns.get("nobody asked")).toBeUndefined();
  });

  it("shows an error that is about it, and logs and saves nothing", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const factory = new IDBFactory();
    const cache = new IndexedDbCache("secret", factory);
    const client = connect({ cache });
    await until(() => client.connected);
    client.signIns.open("one");
    server.send({ type: "error", agent: "one", message: "secret-in-an-error" });
    await until(() => step(client) === "closed");
    expect(client.signIns.get("one")!.state).toEqual({ step: "closed", error: "secret-in-an-error" });
    client.signIns.open("one");
    say({ ...choose, accounts: ["secret-account"], error: "secret-reason" } as SignInState);
    await until(() => step(client) === "choose");
    client.signIns.close("one");
    server.send({ type: "error", agent: "one", message: "secret-that-came-late" });
    client.open("s1");
    await caughtUp(client, "s1");
    await client.save();
    expect(JSON.stringify([warn.mock.calls, await cache.rows("s1"), await cache.sessions()])).not.toContain("secret");
    warn.mockRestore();
  });

  it("gives an error to the sign-in that it is about", async () => {
    const client = await opened();
    const get = (agent: string) => client.signIns.get(agent)!;
    client.signIns.open("two");
    server.refuse = "sign_in_start";
    client.signIns.start("one", terminalMethod, { termId: 7, cols: 80, rows: 24 });
    await until(() => get("one").problem !== "");
    expect(get("one")).toMatchObject({ waiting: false, problem: "The agent is still working", state: { step: "choose" } });
    expect(get("two")).toMatchObject({ waiting: true, problem: "", state: { step: "starting" } });
    server.refuse = undefined;

    // About a terminal of an earlier attempt, or when nothing was asked: the user sees nothing new.
    client.signIns.start("one", terminalMethod, { termId: 8, cols: 80, rows: 24 });
    server.send({ type: "error", agent: "one", termId: 7, message: "old terminal" });
    server.send({ type: "error", agent: "three", message: "nobody asked" });
    say({ step: "starting" }, "two");
    await until(() => !get("two").waiting);
    expect(get("one")).toMatchObject({ waiting: true, problem: "" });
    say({ ...choose, error: "The login failed" } as SignInState);
    await until(() => !get("one").waiting);
    server.send({ type: "error", agent: "one", termId: 8, message: "too late" });
    say(choose, "two");
    await until(() => get("two").state.step === "choose");
    expect(get("one")).toMatchObject({ problem: "", state: { error: "The login failed" } });
    expect(client.signIns.get("three")).toBeUndefined();
  });

  it("says so without a connection", () => {
    const client = connect({ endpoint: () => new Promise(() => {}) });
    client.signIns.open("one");
    expect(step(client)).toBe("closed");
  });

  it("keeps the action of a notice", async () => {
    const client = connect();
    const view = client.open("s1");
    server.add("s1", { kind: "notice", rowId: "n", level: "error", text: "Not signed in", action: "sign_in" });
    await caughtUp(client, "s1");
    expect(view.state.row(30)).toMatchObject({ type: "notice", action: "sign_in" });
    expectSameRows(client, "s1");
  });
});

describe("new sessions", () => {
  it("makes one, or says why not", async () => {
    const client = connect();
    await until(() => client.connected);
    expect(client.agents()).toBeUndefined();
    await client.loadAgents();
    expect(client.agents()).toEqual([{ id: "claude", name: "Claude" }]);
    await expect(client.createSession({ agent: "claude", folder: "/none", text: "hi" })).rejects.toThrow("This folder does not exist");
    const session = await client.createSession({ agent: "claude", folder: "/work", text: "hi" });
    expect(client.sessions()[0]).toEqual(session);
    client.open(session.id);
    await caughtUp(client, session.id);
    expectSameRows(client, session.id);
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
    client.terminals.open(7, "shell", "s1", 80, 24, { data: (b) => got.push(new TextDecoder().decode(b)), exit: () => {}, restarted });
    client.terminals.received(new Uint8Array([7, 0, 0, 0, 104, 105]).buffer);
    client.terminals.received(new Uint8Array([8, 0, 0, 0, 110, 111]).buffer);
    expect(got).toEqual(["hi"]);
    await until(() => server.received.some((m) => m.type === "term_open"));
    server.drop();
    await until(() => client.reconnects === 1);
    expect(restarted).toHaveBeenCalledOnce();
    await until(() => server.received.filter((m) => m.type === "term_open").length === 2);
    expect(server.received.filter((m) => m.type === "term_open").every((m) => m.sessionId === "s1")).toBe(true);
  });
});

describe("a phone", () => {
  /** A connection with a cookie, and what the last connection said. */
  async function phone(options: Partial<ClientOptions> = {}) {
    const onSignedOut = vi.fn();
    const endpoint = vi.fn(async (_again: boolean) => ({ url: server.url, token: server.token }));
    const client = connect({ endpoint, onSignedOut, ...options });
    client.open("s1");
    await caughtUp(client, "s1");
    return { client, onSignedOut, endpoint };
  }

  it("says hello without a token, and uses the cookie for requests", async () => {
    const sent: unknown[] = [];
    const asked = vi.fn(async () => new Response("{}"));
    const client = connect({
      endpoint: async () => ({ url: "http://localhost:1" }), fetch: asked as unknown as typeof fetch,
      createSocket: () => {
        const socket = { send: (m: string) => sent.push(JSON.parse(m)), close: () => {}, readyState: 1 as const, binaryType: "blob" as BinaryType, onopen: null as any, onmessage: null, onclose: null, onerror: null };
        setTimeout(() => socket.onopen());
        return socket;
      },
    });
    await until(() => sent.length === 1);
    expect(sent).toEqual([{ type: "hello" }]);
    await client.loadAgents();
    expect(asked).toHaveBeenCalledWith("http://localhost:1/agents", expect.objectContaining({ credentials: "same-origin", headers: {} }));
  });

  it("connects at once after a sleep, and catches up by number", async () => {
    const { client, endpoint } = await phone();
    const rows = () => server.requests.filter((r) => r.includes("/rows")).length;
    const asked = rows();
    client.stop();
    await until(() => server.connections === 0);
    reply("s1", 40);
    client.restart();
    await caughtUp(client, "s1");
    // Also when the old connection still looks alive.
    client.restart();
    client.restart();
    reply("s1", 5);
    await until(() => client.connected);
    await caughtUp(client, "s1");
    expect(rows()).toBe(asked);
    expect(endpoint).not.toHaveBeenCalledWith(true);
    await until(() => server.connections === 1);
    expectSameRows(client, "s1");
  });

  it("checks at once that somebody got the answer", async () => {
    server.add("s1", { kind: "ask", rowId: "a", title: "Run", detail: "x", detailBytes: 1, options: [{ id: "y", name: "Yes", kind: "allow_once" }] });
    const { client } = await phone();
    await until(() => client.canAnswer("s1"));
    client.answer("s1", "a", "y");
    await until(() => server.received.at(-1)?.type === "ping");
  });

  it("says when the server can't be reached, and then asks why", async () => {
    const { client, endpoint } = await phone();
    await until(() => client.link() === "connected");
    endpoint.mockImplementation(async (again) => { if (again) throw new Error("no answer"); return { url: "http://127.0.0.1:1", token: "" }; });
    server.drop();
    await until(() => client.link() === "unreachable");
    await until(() => endpoint.mock.calls.some(([again]) => again));
    endpoint.mockImplementation(async () => ({ url: server.url, token: server.token }));
    await until(() => client.link() === "connected");
  });

  it("stops when the server closes with 4401, or when it is signed out at the next attempt", async () => {
    const { client, onSignedOut } = await phone();
    server.close(4401);
    await until(() => onSignedOut.mock.calls.length === 1);
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect([client.connected, server.connections]).toEqual([false, 0]);

    const second = vi.fn();
    connect({ endpoint: async () => { throw new SignedOut(); }, onSignedOut: second });
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect(second).toHaveBeenCalledTimes(1);
  });

  it("forgets everything, and can start again", async () => {
    const factory = new IDBFactory();
    const cache = new IndexedDbCache("phone", factory);
    const { client } = await phone({ cache });
    await client.save();
    expect(await cache.sessions()).toHaveLength(2);
    const sending = client.prompt("s1", "hello");
    await client.forget();
    await client.save();
    expect((await sending).ok).toBe(false);
    expect([await cache.sessions(), await cache.rows("s1"), client.sessions(), client.lastSeqs()]).toEqual([undefined, undefined, [], {}]);
    client.restart();
    client.open("s1");
    await caughtUp(client, "s1");
    expectSameRows(client, "s1");
  });

  it("opens its storage again after the system closed it", async () => {
    const factory = new IDBFactory();
    let db: IDBDatabase | undefined;
    const open = factory.open.bind(factory);
    factory.open = (...args) => {
      const request = open(...args);
      request.addEventListener("success", () => (db = request.result));
      return request;
    };
    const cache = new IndexedDbCache("closed", factory);
    await cache.saveSessions([server.session("s1")]);
    db!.close();
    expect(await cache.sessions()).toHaveLength(1);
  });
});

const image = (id: string): Image => ({ id, type: "image/png", width: 4, height: 3, bytes: 9, name: `${id}.png` });
const waits = (id: string, text: string, images: Image[] = []): Waiting => ({ id, text, images, when: "after_turn" });

describe("messages that wait", () => {
  async function working() {
    server.busy.add("s1");
    const client = connect();
    client.open("s1");
    await until(() => client.canAnswer("s1"));
    return client;
  }
  const sent = (type: string) => server.received.filter((m) => m.type === type);

  it("counts as sent once it waits, and is no row before the agent has it", async () => {
    const client = await working();
    const rows = server.rows("s1").length;
    expect(await client.prompt("s1", "next", { when: "after_turn" })).toEqual({ ok: true });
    const [message] = client.waiting("s1").messages;
    expect(message).toMatchObject({ text: "next", when: "after_turn" });
    expect(client.open("s1").state.rowCount).toBe(rows);
    // The same words again are another message.
    expect(await client.prompt("s1", "next")).toEqual({ ok: true });
    expect(client.waiting("s1").messages).toHaveLength(2);
    server.deliver("s1", message!.id);
    await caughtUp(client, "s1");
    expect(client.open("s1").state.rowCount).toBe(rows + 1);
  });

  it("stops and sends with one request", async () => {
    const client = await working();
    await client.prompt("s1", "now", { now: true });
    await until(() => sent("waiting_now").length === 1);
    await until(() => client.waiting("s1").messages.length === 0);
  });

  it("knows after a drop whether it waits", async () => {
    const client = await working();
    server.lose = "prompt";
    const lost = client.prompt("s1", "lost");
    await until(() => sent("prompt").length === 1);
    server.drop();
    expect(await lost).toMatchObject({ ok: false });
    server.lose = undefined;

    await until(() => client.canAnswer("s1"));
    server.lose = "prompt";
    const arrived = client.prompt("s1", "arrived");
    await until(() => sent("prompt").length === 2);
    server.wait("s1", [], false);
    server.drop();
    server.wait("s1", [waits("w9", "arrived")]);
    // By now something else can be true, so nothing more happens by itself.
    expect(await arrived).toEqual({ ok: true, late: true });
  });

  it("gives one back to change it, but not when the agent was faster", async () => {
    const client = await working();
    server.wait("s1", [waits("a", "first", [image("x")]), waits("b", "second")]);
    await until(() => client.waiting("s1").messages.length === 2);
    expect(await client.takeWaiting("s1", "a")).toMatchObject({ text: "first", images: [{ id: "x" }] });
    expect(client.waiting("s1").messages.map(({ id }) => id)).toEqual(["b"]);

    server.lose = "waiting_remove";
    const late = client.takeWaiting("s1", "b");
    await until(() => sent("waiting_remove").length === 2);
    server.deliver("s1", "b");
    expect(await late).toBeUndefined();
    expect(await client.takeWaiting("s1", "gone")).toBeUndefined();
  });
});

describe("turns", () => {
  const turn = (start: number, end: number | null, part: Partial<Turn> = {}): Turn => ({ start, end, startedAt: 1, endedAt: end === null ? null : 2, steps: 1, images: 0, keep: [start], ...part });

  it("are here with the first rows, and follow the server", async () => {
    server.turns.set("s1", [turn(0, 9)]);
    const client = connect({ cache: new IndexedDbCache("turns", new IDBFactory()) });
    const view = client.open("s1");
    await until(() => view.state.loaded);
    expect(view.turns.all).toEqual([turn(0, 9)]);
    await until(() => client.canAnswer("s1"));
    server.turn("s1", turn(10, null));
    server.turn("s1", turn(10, 20));
    server.turn("s1", turn(10, 20, { changed: true }));
    await until(() => view.turns.last?.changed === true);
    expect(view.turns.all).toHaveLength(2);
    const { version } = view.turns;
    server.drop();
    await until(() => client.reconnects === 1 && client.canAnswer("s1"));
    await until(() => server.requests.filter((path) => path.endsWith("/turns")).length === 3);
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(view.turns.version).toBe(version);
  });

  it("keeps the newer one when an answer comes late", () => {
    const turns = new Turns();
    const answer = turns.asking();
    turns.put(turn(5, 8));
    answer([turn(0, 4), turn(5, null)]);
    expect(turns.all).toEqual([turn(0, 4), turn(5, 8)]);
    const old = turns.asking();
    turns.asking()([turn(0, 4)]);
    old([]);
    expect(turns.all).toEqual([turn(0, 4)]);
  });

  it("asks only for rows that are not folded, and never forgets them", async () => {
    for (let i = 0; i < 1_200; i++) server.add("s3", { kind: "text_start", rowId: `r${i}` }, { kind: "text_end", rowId: `r${i}` });
    const client = connect({ maxRows: 200 });
    const view = client.open("s3");
    await until(() => view.state.loaded);
    const runs: [number, number][] = [[0, 2], [650, 651], [1_190, 1_200]];
    const all = () => runs.every(([from, to]) => { for (let i = from; i < to; i++) if (!view.state.row(i)) return false; return true; });
    await until(() => { client.need(view, 0, 1_200, runs); return all(); });
    const asked = server.requests.filter((path) => path.includes("s3/rows?start")).length;
    expect(asked).toBe(2);
    for (let i = 0; i < 10; i++) client.need(view, 0, 1_200, runs);
    server.add("s3", { kind: "text_start", rowId: "more" });
    await caughtUp(client, "s3");
    expect(all()).toBe(true);
    expect(server.requests.filter((path) => path.includes("s3/rows?start")).length).toBe(asked);
  });
});

describe("files and news", () => {
  it("reads an image as the type from the server's record", async () => {
    const client = connect();
    const data = Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47]), Buffer.alloc(40)]);
    const kept = server.keep("a.png", data)!;
    const blob = await client.image(kept);
    expect([blob.type, blob.size]).toEqual(["image/png", data.length]);
    await expect(client.image(image("nothing"))).rejects.toThrow("404");
  });
  it("says news about sessions while nothing is drawn", async () => {
    const client = connect({ visible: () => false });
    let news = 0;
    client.onSessionNews(() => news++);
    await until(() => news === 1);
    server.tell("s1", { title: "Another" });
    await until(() => news === 2);
    expect(client.sessions().find(({ id }) => id === "s1")?.title).toBe("Another");
  });
});

describe("connected apps", () => {
  const answers = (status: number, body: object) => connect({ fetch: async (input, init) => (String(input).includes("/tools") ? Response.json(body, { status }) : fetch(input, init)) });
  const wanted = { place: { url: "https://mcp.example.com/" }, fields: [] };
  it("says how to sign in, when the app says it", async () => {
    await expect(answers(403, { error: "This app wants a sign-in", code: "sign_in", browser: true, server: "login.example.com" }).addTool(wanted)).rejects.toMatchObject({ code: "sign_in", browser: true, server: "login.example.com", printed: "" });
  });
  it("takes nothing else for it", async () => {
    await expect(answers(403, { error: "no", code: "sign_in", browser: "yes", server: {}, printed: 1 }).addTool(wanted)).rejects.toMatchObject({ browser: false, server: undefined, printed: "" });
  });
  it("gives the last lines of a program", async () => {
    await expect(answers(422, { error: "no", code: "program", printed: "not found" }).addTool(wanted)).rejects.toMatchObject({ code: "program", printed: "not found" });
  });
});
