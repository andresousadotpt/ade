import type { Session } from "@ade/client";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";

// Attacks on the names of several models, by the one who reviewed it. docs/several-models.md is the contract.

const held = vi.hoisted(() => {
  const none = new Proxy(() => {}, { get: (_, name) => (name === Symbol.toPrimitive ? () => "" : none), apply: () => none }) as never;
  Object.assign(globalThis, { indexedDB: { open: () => ({}) }, innerWidth: 1400, window: { ade: { bench: false, version: "1", setup: () => ({ role: "server", step: "done", fixed: false }) }, addEventListener() {}, matchMedia: () => none }, document: none, localStorage: { getItem: () => null, setItem() {} } });
  return { sessions: [] as unknown[] };
});
// Drawn as text, without a browser.
vi.mock("react", async (original) => ({ ...(await original<typeof import("react")>()), useSyncExternalStore: (_: unknown, get: () => unknown) => get() }));
vi.mock("../src/core.ts", () => {
  const nothing = () => () => {};
  const server = { key: "", id: "home", name: "This Mac", state: "ready", lastSeen: null, machine: undefined };
  const client = { onFrame: nothing, requestFrame() {}, shared: () => undefined, servers: () => [server], server: () => undefined, agents: () => undefined, subscribeAgents: nothing, subscribeSessions: nothing, subscribeServers: nothing, subscribeConnected: nothing, sessions: () => held.sessions };
  return { client, entry: {}, useServers: () => [server], useServer: () => server, useConnected: () => true, useAgentsVersion: () => 0, agentName: (id: string) => id };
});
vi.mock("../src/app.ts", () => ({ isMac: false, openSession() {}, openChanges() {}, openCompare() {} }));

const { SeveralRow } = await import("../src/session-row.tsx");
const SeveralPage = (await import("../src/several-page.tsx")).default;
const { foldSeveral, modelNames } = await import("../src/several.ts");

const one = (at: number, model: string | null, more: object = {}) =>
  ({ id: `s${at}`, title: "x", project: "acme-api", agent: "fake", status: "done", settled: false, live: true, statusAt: at, updatedAt: at, model, several: { id: "g", title: "Fix \u202ethe login", base: "4f2c1ab", at }, ...more }) as unknown as Session;

/** The name that stands in the line and in the column of each, by the id of the session. */
const drawn = (sessions: Session[]) => {
  held.sessions = sessions;
  const group = [...foldSeveral(sessions).groups.values()][0]!;
  const row = renderToStaticMarkup(<SeveralRow group={group} open={false} openId={undefined} pick={() => {}} compare={() => {}} />);
  const page = renderToStaticMarkup(<SeveralPage group="g" />);
  const lines = Object.fromEntries([...row.matchAll(/data-testid="several-one" data-value="(s\d)".*?<span class="cut">(.*?)<\/span>/gs)].map(([, id, name]) => [id, name]));
  const columns = Object.fromEntries([...page.matchAll(/data-testid="compare-one" data-value="(s\d)".*?<h2>(.*?)<\/h2>/gs)].map(([, id, name]) => [id, name]));
  return { row, page, lines, columns };
};

it("shows each name at its own session", () => {
  const names = { s0: "Opus", s1: "Kimi" };
  const { lines, columns, row, page } = drawn([one(0, "Opus"), one(1, "Kimi")]);
  expect([lines, columns]).toEqual([names, names]);
  // The title is plain text, with what is hidden made visible.
  for (const html of [row, page]) expect(html).toContain("Fix &lt;U+202E&gt;the login");
});

it("doesn't let the name of one model stand at another one", () => {
  // The server takes over the current model of an agent as it is when it isn't in the list of models.
  const { lines, columns } = drawn([one(0, "Small\nOpus"), one(1, "Kimi")]);
  expect([lines.s1, columns.s1]).toEqual(["Kimi", "Kimi"]);
});

it("gives no two models the same name", () => {
  const names = modelNames([one(0, "Opus"), one(1, "Opus"), one(2, "Opus (1)")], () => "");
  expect(new Set(names).size, names.join(", ")).toBe(3);
});
