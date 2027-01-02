import type { Machine, Server, Shared, Variable, Variables } from "@ade/client";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

// The second look at computers that only control others. docs/first-run.md is the contract.

const held = vi.hoisted(() => {
  const none = new Proxy(() => {}, { get: (_, name) => (name === Symbol.toPrimitive ? () => "" : none), apply: () => none }) as never;
  Object.assign(globalThis, { indexedDB: { open: () => ({}) }, innerWidth: 1400, window: { ade: { bench: false, version: "1", setup: () => ({ role: "server", step: "done", fixed: false }) }, addEventListener() {}, matchMedia: () => none }, document: none, localStorage: { getItem: () => null, setItem() {} } });
  return { shared: undefined as unknown, servers: [] as unknown[] };
});
vi.mock("react", async (original) => ({ ...(await original<typeof import("react")>()), useSyncExternalStore: (_: unknown, get: () => unknown) => get() }));
vi.mock("../src/core.ts", () => {
  const nothing = () => () => {};
  const empty: never[] = [];
  const client = { onFrame: nothing, requestFrame() {}, shared: () => held.shared, servers: () => held.servers, self: () => held.servers[0], server: () => undefined, at: () => ({ onShared: nothing, shared: () => new Promise(() => {}) }), subscribeAgents: nothing, subscribeSessions: nothing, subscribeServers: nothing, subscribeRequests: nothing, subscribeConnected: nothing, onRuns: nothing, sessions: () => empty, home: { agents: () => undefined, tailnet: () => new Promise(() => {}), backup: () => new Promise(() => {}), onShared: nothing } };
  return { client, useServers: () => held.servers, useSelf: () => held.servers[0], useConnected: () => true, useAgentsVersion: () => 0, serverByKey: () => undefined };
});
vi.mock("../src/app.ts", () => ({ isMac: false, computer: "This Mac", openServers() {}, openAdd() {}, closeServers() {}, newSessionOn() {}, openSession() {}, openSignIn() {}, agentName: (id: string) => id }));

const Servers = (await import("../src/servers.tsx")).default;
const { spread, choicesOf, onlyAway, onWords, lostServers } = await import("../src/all-variables.ts");
const { VariableDialogs } = await import("../src/variable-dialogs.tsx");

const machine = (id: string, name: string, client: boolean): Machine => ({ id, name, addresses: [], lastSeen: 1, lastChange: 1, missing: 0, problem: null, control: false, client, recipient: "age1pq" });
const home: Server = { key: "", id: "home", name: "This Mac", state: "ready", lastSeen: null, machine: machine("home", "This Mac", false) };
const hetzner: Server = { key: "h", id: "h", name: "hetzner-1", state: "ready", lastSeen: null, machine: machine("h", "hetzner-1", false) };
const token: Variable = { id: "1", name: "TOKEN", kind: "secret", project: null, environment: null, value: null, createdAt: 1, updatedAt: 1, usedAt: null, unseen: false, valueAt: 200 } as Variable;
const said = (variables: Variable[]): Variables => ({ variables, projects: [], broken: [], uses: [], programs: "" });
const box = (id: string, machine: string, since = 1) => ({ id, machine, at: since, since, claimed: false });
const group = (machines: Machine[], variables: ReturnType<typeof box>[], removed: Shared["removed"] = []) => ({ me: "home", door: 1, removedBy: null, machines, items: [], waiting: [], variables, removed }) as unknown as Shared;

describe("computers that only control others, once more", () => {
  beforeEach(() => void (held.servers = [home]));

  it("says Replaced after every server has a new value, also when a client keeps the old one", () => {
    const laptop = machine("l", "laptop", true);
    // homelab was removed at 100. Then every server got a new value, at 200. A client can't get one.
    const shared = group([home.machine!, hetzner.machine!, laptop], [box("1", "home", 200), box("1", "h", 200), box("1", "l", 50), box("1", "old", 50)], [{ id: "old", name: "homelab", at: 100 }]);
    const servers = [home, hetzner];
    const all = spread(servers, new Map([["", said([token])], ["h", said([token])]]), shared);
    expect(lostServers(all, shared, new Map())[0]!.secrets.map(({ replaced }) => replaced)).toEqual([true]);
  });

  it("tells two clients with one name apart before one is removed", () => {
    held.shared = group([home.machine!, machine("aaaa1111bbbb2222", "laptop", true), machine("cccc3333dddd4444", "laptop", true)], []);
    const html = renderToStaticMarkup(<Servers page="shared" />);
    const rows = html.split("<li").filter((row) => row.includes("copy-remove"));
    expect(rows.length).toBe(2);
    expect(rows[0]!.includes("aaaa 1111") && rows[1]!.includes("cccc 3333"), rows.join("\n")).toBe(true);
  });

  it("names this computer when it is a client itself, and lets it lose the variable", () => {
    const self = { ...machine("home", "This Mac", true) };
    const servers = [hetzner];
    const shared = group([self, hetzner.machine!], [box("1", "home"), box("1", "h"), box("2", "home")]);
    const answers = new Map([["h", said([token])]]);
    const all = spread(servers, answers, shared);
    expect(onWords(all[0]!, servers)).toBe("on hetzner-1 and This Mac");
    expect(onlyAway(servers, all, shared).map(({ server, count }) => [server.name, count])).toEqual([["This Mac", 1]]);
    const html = renderToStaticMarkup(<VariableDialogs open={{ do: "remove", variable: all[0]! }} book={{ servers, answers, shared, all, choices: choicesOf(servers, answers) }} first={null} close={() => {}} finish={() => {}} />);
    expect(html).toContain("It goes away on hetzner-1 and This Mac");
  });

  it("doesn't promise that a client loses it, because this app can't know that", () => {
    const shared = group([home.machine!, machine("l", "laptop", true)], [box("1", "home"), box("1", "l")]);
    const answers = new Map([["", said([token])]]);
    const all = spread([home], answers, shared);
    const html = renderToStaticMarkup(<VariableDialogs open={{ do: "remove", variable: all[0]! }} book={{ servers: [home], answers, shared, all, choices: choicesOf([home], answers) }} first={null} close={() => {}} finish={() => {}} />);
    expect(html).not.toContain("It goes away on This Mac and laptop.");
  });
});
