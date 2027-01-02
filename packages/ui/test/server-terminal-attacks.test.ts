import { expect, it, vi } from "vitest";

// Attacks on the terminal of a server, by the one who reviewed it. docs/servers.md is the contract.

const held = vi.hoisted(() => {
  const none = new Proxy(() => {}, { get: (_, name) => (name === Symbol.toPrimitive ? () => "" : none), apply: () => none }) as never;
  Object.assign(globalThis, { indexedDB: { open: () => ({}) }, innerWidth: 1400, requestAnimationFrame() {}, window: { ade: { bench: false, version: "1", setup: () => ({ role: "server", step: "done", fixed: false }) }, addEventListener() {}, matchMedia: () => none }, document: none, localStorage: { getItem: () => null, setItem() {}, removeItem() {} } });
  return { here: new Set(["", "h"]), frame: (_: unknown) => {}, next: 1, none };
});
vi.mock("../src/core.ts", () => {
  const nothing = () => () => {};
  const keyOf = (id: string) => id.slice(0, Math.max(0, id.indexOf("~")));
  const client = {
    connected: false, requestFrame() {}, onFrame: (listener: typeof held.frame) => ((held.frame = listener), () => {}), sessions: () => [], servers: () => [...held.here].map((key) => ({ key })),
    has: (key: string) => held.here.has(key), knows: (id: string) => held.here.has(keyOf(id)), server: (key: string) => (held.here.has(key) ? {} : undefined), of: () => ({ terminals: { nextId: () => held.next++ } }),
    subscribeAgents: nothing, subscribeSessions: nothing, subscribeServers: nothing, subscribeRequests: nothing, subscribeConnected: nothing, onRuns: nothing, home: { agents: () => undefined },
  };
  return { client, frameStore: () => ({ subscribe: nothing, get: () => 0 }), entry: {}, list: {}, forgetSession() {}, showSession() {}, updateList() {}, useServers: () => [], useConnected: () => true };
});
for (const panel of ["agents", "diff", "terminals", "sign-in", "side-chat"]) vi.doMock(`../src/${panel}.tsx`, () => ({ default: () => null }));

it("a server that comes back can have a terminal again", async () => {
  const { getScreen, loadPanels, openServerTerminal } = await import("../src/app.ts");
  await loadPanels();
  const draw = () => {
    held.frame({ sessionId: "", rows: [] });
    return getScreen().terminals.map(({ sessionId }) => sessionId);
  };
  openServerTerminal("h");
  expect(draw()).toEqual(["h~"]);
  held.here.delete("h"); // removed from the group
  expect(draw()).toEqual([]);
  held.here.add("h"); // and added once more
  draw();
  openServerTerminal("h");
  expect(draw()).toEqual(["h~"]);
});
