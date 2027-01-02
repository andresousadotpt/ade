import type { CommandRow, Row, Server, Session, Tailnet } from "@ade/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

// Attacks on the page of a server, by the one who reviewed it. docs/servers.md is the contract.

const held = vi.hoisted(() => {
  const none = new Proxy(() => {}, { get: (_, name) => (name === Symbol.toPrimitive ? () => "" : none), apply: () => none }) as never;
  Object.assign(globalThis, { indexedDB: { open: () => ({}) }, innerWidth: 1400, window: { ade: { bench: false, version: "1", setup: () => ({ role: "server", step: "done", fixed: false }) }, addEventListener() {}, matchMedia: () => none }, document: none, localStorage: { getItem: () => null, setItem() {} } });
  return { servers: [] as unknown[], sessions: [] as unknown[], effects: [] as string[] };
});
// Drawn as text, without a browser. What an effect depends on is written down.
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useSyncExternalStore: (_: unknown, get: () => unknown) => get(),
  useEffect: (_: unknown, on?: unknown[]) => void held.effects.push(JSON.stringify(on ?? "always")),
}));
vi.mock("../src/core.ts", () => {
  const nothing = () => () => {};
  const later = () => new Promise(() => {});
  const client = { onFrame: nothing, requestFrame() {}, shared: () => undefined, servers: () => held.servers, self: () => held.servers[0], server: () => undefined, agents: () => undefined, at: () => ({ onShared: nothing, shared: later }), of: () => ({ openRows: later }), subscribeAgents: nothing, subscribeSessions: nothing, subscribeServers: nothing, subscribeRequests: nothing, subscribeConnected: nothing, onRuns: nothing, sessions: () => held.sessions, home: { agents: () => undefined, tailnet: later, backup: later, onShared: nothing } };
  return { client, useServers: () => held.servers, useSelf: () => held.servers[0], useConnected: () => true, useAgentsVersion: () => 0, serverByKey: () => undefined };
});
vi.mock("../src/app.ts", () => ({ isMac: false, computer: "This Mac", openServers() {}, openAdd() {}, closeServers() {}, newSessionOn() {}, openSession() {}, openSignIn() {}, agentName: (id: string) => id }));

const Servers = (await import("../src/servers.tsx")).default;
const { forwardCommand, isDirect, wantWords } = await import("../src/server-words.ts");
const { judge } = await import("../src/checks.ts");

const server = (addresses: string[], host: string | null = null): Server => ({ key: "h", id: "h", name: "hetzner-1", state: "ready", lastSeen: null, machine: { id: "h", name: "hetzner-1", addresses, host, lastSeen: 1, lastChange: 1, missing: 0, problem: null, control: true } });

describe("what waits", () => {
  it("is not the title of the agent in the place of the command", () => {
    // What the server makes of {command: 7} with the title "pnpm test". A list of words is a command. See describe.rs.
    const detail = 'pnpm test\n\n{\n  "command": 7\n}';
    expect(wantWords({ type: "ask", title: "Run a command that ADE can't read", detail } as Row)).not.toContain("wants to run pnpm test");
  });
  it("is asked for again when something else waits", () => {
    const session = { id: "s1", title: "Fix", project: "acme-api", agent: "fake", status: "needs_you", waiting: "approval", statusAt: 1, updatedAt: 1, lastSeq: 10, rowCount: 3, settled: false, live: true } as unknown as Session;
    held.servers = [{ key: "", id: "home", name: "This Mac", state: "ready", lastSeen: null, machine: undefined }];
    const effects = (one: Session) => {
      held.effects = [];
      held.sessions = [one];
      const html = renderToStaticMarkup(<Servers page="all" />);
      expect(html).toContain('data-testid="waiting"');
      return held.effects.join("\n");
    };
    // The first was answered, or a second one came. The status is the same as before, and so is the time of it.
    expect(effects({ ...session, statusAt: 2 })).not.toBe(effects(session)); // this way of looking works
    expect(effects({ ...session, lastSeq: 12, rowCount: 4, updatedAt: 2 })).not.toBe(effects(session));
  });
});

describe("the way to a server", () => {
  // The server says its own addresses, and the app uses the first one that answers. This one is the second.
  const both = server(["http://hetzner-1.example.ts.net:1", "http://192.0.2.7:41830"]);
  const tailnet: Tailnet = { state: "ready", machines: [{ name: "hetzner-1", address: "hetzner-1.example.ts.net", system: "Linux", online: true, direct: true }] };
  it("is only called direct when the address in use is known", () => {
    expect(isDirect(both, tailnet)).toBeUndefined();
  });
});

describe("the copied command", () => {
  const command = (host: string | null, address = "http://hetzner-1.example.ts.net:41830") => forwardCommand(server([address], host), 3000);
  it("goes where the user's own ssh went, or nowhere", () => {
    for (const host of ["ssh -p 2222 -i ~/.ssh/work ade@hetzner-1", "ssh -J bastion,inner ade@hetzner-1", "ade@[2001:db8::1]"]) expect.soft(command(host), host).toContain(host.replace(/^.* /, "").replace(/[[\]]/g, "").split("@")[0]! + "@");
  });
  it("has no option of ssh from another server in it", () => {
    expect(command(null, "http://-Fconfig:41830") ?? "").not.toMatch(/ -fconfig/i);
  });
});

it("a program that is missing there is no failed test", () => {
  const row = (exitCode: number) => ({ state: "done", exitCode, check: { kinds: ["tests"], passes: true, fails: true } }) as CommandRow;
  expect(judge(row(1))?.title).toBe("Tests failed");
  for (const code of [126, 127]) expect.soft(judge(row(code)), String(code)).toBeUndefined();
});
