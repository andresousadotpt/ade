import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Fleet, type Cache, type CachedRows, type Machine, type Session } from "../src/index.ts";
import { FakeServer } from "./fake-server.ts";

// Attacks on the message `gone`, by a second reader. A hacked server of the group answers what it likes.

const HOME = "a".repeat(64);
const FAR = "b".repeat(64);
const far = (id: string) => `${FAR}~${id}`;
let home: FakeServer;
let other: FakeServer;
let fleet: Fleet;
const until = (check: () => boolean) => vi.waitFor(() => { if (!check()) throw new Error("not yet"); }, { timeout: 2_000, interval: 5 });
const machine = (id: string, name: string): Machine => ({ id, name, addresses: [], lastSeen: null, lastChange: null, missing: null, problem: null, control: false });
class Saved implements Cache {
  list: Session[] | undefined;
  readonly all = new Map<string, CachedRows>();
  readonly removed: string[] = [];
  async sessions() { return this.list; }
  async saveSessions(sessions: Session[]) { this.list = sessions; }
  async rows(id: string) { return this.all.get(id); }
  async saveRows(rows: CachedRows) { this.all.set(rows.sessionId, structuredClone(rows)); }
  async removeRows(id: string) { this.all.delete(id); this.removed.push(id); }
  async clear() { this.all.clear(); this.list = undefined; }
  async remove() { await this.clear(); }
}
let saved: Saved;
let savedThere: Saved;
const ids = () => fleet.sessions().map(({ id }) => id).sort();

beforeEach(async () => {
  [home, other] = [await new FakeServer().start(), await new FakeServer().start()];
  for (const server of [home, other]) for (const id of ["s1", "s2"]) server.add(id, { kind: "user", rowId: "u1", text: "hello" });
  home.shared = { me: HOME, machines: [machine(HOME, "This Mac"), machine(FAR, "hetzner-1")], door: null, removedBy: null };
  [saved, savedThere] = [new Saved(), new Saved()];
  fleet = new Fleet({
    endpoint: async () => ({ url: home.url, token: home.token }),
    other: async () => ({ url: other.url, token: other.token }),
    cache: saved,
    otherCache: () => savedThere,
    dropped: () => {},
    known: { get: () => undefined, set: () => {} },
    frameHost: { requestFrame: (run: () => void) => setTimeout(run, 4) as unknown as number, cancelFrame: (id: number) => clearTimeout(id) },
    random: () => 0,
  } as unknown as ConstructorParameters<typeof Fleet>[0]);
  fleet.start();
  await until(() => fleet.sessions().length === 4);
});
afterEach(async () => {
  fleet.stop();
  await Promise.all([home.stop(), other.stop()]);
});

it("a server can only make the app forget its own sessions", async () => {
  other.send({ type: "gone", sessionIds: ["s1", `~s1`, `${HOME}~s1`, far("s2"), "__proto__", ""] });
  await until(() => fleet.sessions().length === 3);
  expect(ids()).toEqual([far("s2"), "s1", "s2"].sort());
  expect([fleet.knows("s1"), fleet.knows("s2"), fleet.knows(far("s1")), fleet.knows(far("s2"))]).toEqual([true, true, false, true]);
  expect(saved.removed).toEqual([]);
  // One that says that it has none takes only its own away.
  other.send({ type: "ready", sessions: [] } as never);
  await until(() => fleet.sessions().length === 2);
  expect(ids()).toEqual(["s1", "s2"]);
});

it("a session that the server tells about again can be opened", async () => {
  // It was made while the list was on its way, so the list doesn't have it. Then the server tells about it.
  const session = home.session("s2");
  home.send({ type: "ready", sessions: [home.session("s1")] } as never);
  await until(() => !ids().includes("s2"));
  home.send({ type: "session", session });
  await until(() => ids().includes("s2"));
  expect(fleet.knows("s2"), "it is in the list, and the app says that the user deleted it").toBe(true);
});
