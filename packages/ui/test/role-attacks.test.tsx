/// <reference types="node" />
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Machine, Server, Shared, Variable, Variables } from "@ade/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Daemon } from "../../../apps/desktop/src/daemon.ts";
import { SetupFile } from "../../../apps/desktop/src/role.ts";

// Attacks on the role of a computer, by the one who reviewed it. docs/first-run.md is the contract.

const held = vi.hoisted(() => {
  const none = new Proxy(() => {}, { get: (_, name) => (name === Symbol.toPrimitive ? () => "" : none), apply: () => none }) as never;
  Object.assign(globalThis, { indexedDB: { open: () => ({}) }, innerWidth: 1400, window: { ade: { bench: false, version: "1", setup: () => ({ role: "server", step: "done", fixed: false }) }, addEventListener() {}, matchMedia: () => none }, document: none, localStorage: { getItem: () => null, setItem() {} } });
  return { shared: undefined as unknown, servers: [] as unknown[], none };
});
// Drawn as text, without a browser.
vi.mock("react", async (original) => ({ ...(await original<typeof import("react")>()), useSyncExternalStore: (_: unknown, get: () => unknown) => get() }));
vi.mock("../src/core.ts", () => {
  const nothing = () => () => {};
  const empty: never[] = [];
  const client = { onFrame: nothing, requestFrame() {}, shared: () => held.shared, servers: () => held.servers, self: () => held.servers[0], server: () => undefined, at: () => ({ onShared: nothing, shared: () => new Promise(() => {}) }), subscribeAgents: nothing, subscribeSessions: nothing, subscribeServers: nothing, subscribeRequests: nothing, subscribeConnected: nothing, onRuns: nothing, sessions: () => empty, home: { agents: () => undefined, tailnet: () => new Promise(() => {}), backup: () => new Promise(() => {}), onShared: nothing } };
  return { client, useServers: () => held.servers, useSelf: () => held.servers[0], useConnected: () => true, useAgentsVersion: () => 0, serverByKey: () => undefined };
});
vi.mock("../src/app.ts", () => ({ isMac: false, computer: "This Mac", openServers() {}, openAdd() {}, closeServers() {}, newSessionOn() {}, openSession() {}, openSignIn() {}, agentName: (id: string) => id }));

const Servers = (await import("../src/servers.tsx")).default;
const { spread, choicesOf, onlyAway, lostServers } = await import("../src/all-variables.ts");
const { VariableDialogs } = await import("../src/variable-dialogs.tsx");

const machine = (id: string, name: string, client: boolean): Machine => ({ id, name, addresses: [], lastSeen: 1, lastChange: 1, missing: 0, problem: null, control: true, client, recipient: "age1pq" });
const home: Server = { key: "", id: "home", name: "This Mac", state: "ready", lastSeen: null, machine: machine("home", "This Mac", false) };
const hetzner: Server = { key: "h", id: "h", name: "hetzner-1", state: "ready", lastSeen: null, machine: machine("h", "hetzner-1", false) };
const evil = machine("e", "homelab", true);

describe("a machine of the group that calls itself a client", () => {
  beforeEach(() => {
    held.servers = [home, hetzner]; // what Fleet makes of the group
    held.shared = { me: "home", door: 1, removedBy: null, machines: [home.machine, hetzner.machine, evil], variables: [{ id: "1", machine: "home", at: 1 }, { id: "1", machine: "e", at: 1, since: 1, claimed: false }, { id: "2", machine: "e", at: 1, since: 1, claimed: false }], removed: [] } as unknown as Shared;
  });

  it("can be removed from the group somewhere in the app", () => {
    const pages = (["all", "shared", "environment", { server: "" }, { server: "h", copies: 1 }] as const).map((page) => renderToStaticMarkup(<Servers page={page} />));
    // The check itself works: an ordinary server has its button, in its settings.
    expect(pages[4]).toContain("server-remove");
    const near = pages.flatMap((html) => html.split("<li").filter((row) => row.includes("homelab")));
    expect(near.length, "it is shown").toBeGreaterThan(0);
    expect(near.some((row) => /Remove|remove/.test(row)), near.join("\n")).toBe(true);
  });

  it("still counts as a holder of a secret", () => {
    const secret: Variable = { id: "1", name: "TOKEN", kind: "secret", project: null, environment: null, value: null, createdAt: 1, updatedAt: 1, usedAt: null, unseen: false };
    const answers = new Map<string, Variables>([["", { variables: [secret], projects: [], broken: [], uses: [], programs: "" }], ["h", { variables: [], projects: [], broken: [], uses: [], programs: "" }]]);
    const servers = held.servers as Server[], shared = held.shared as Shared;
    const all = spread(servers, answers, shared);
    const html = renderToStaticMarkup(<VariableDialogs open={{ do: "remove", variable: all[0]! }} book={{ servers, answers, shared, all, choices: choicesOf(servers, answers) }} first={null} close={() => {}} finish={() => {}} />);
    // "Delete: from all servers". It keeps the value, and nothing says so.
    expect.soft(html).toContain("homelab");
    // And one that only it has is not even counted.
    expect.soft([...onlyAway(servers, all, shared).map(({ server }) => server.name), ...lostServers(all, shared, new Map()).map(({ name }) => name)]).toContain("homelab");
  });
});

describe("the files and the server of the desktop shell", () => {
  let folder: string;
  beforeEach(() => void (folder = mkdtempSync(join(tmpdir(), "ade-role-attacks-"))));
  afterEach(() => rmSync(folder, { recursive: true, force: true }));

  it("asks again when computer.json can't be read, and doesn't stop the app", () => {
    mkdirSync(join(folder, "computer.json"));
    expect(() => new SetupFile(join(folder, "computer.json"), folder)).not.toThrow();
  });
  it("the same without the right to read it", () => {
    writeFileSync(join(folder, "computer.json"), '{"role":"client","step":"done"}');
    chmodSync(join(folder, "computer.json"), 0);
    expect(new SetupFile(join(folder, "computer.json"), folder).now()).toEqual({ role: null, step: "role" });
  });
  it("doesn't turn a client into a server when computer.json is lost", () => {
    const file = join(folder, "computer.json");
    const first = new SetupFile(file, folder);
    first.setRole("client");
    writeFileSync(join(folder, "ade.sqlite3"), ""); // the helper made it
    rmSync(file);
    expect(new SetupFile(file, folder).now().role).not.toBe("server");
  });

  const program = (body: string) => {
    const file = join(folder, "program");
    writeFileSync(file, `#!/bin/bash\nlog=${join(folder, "log")}\n${body}`, { mode: 0o755 });
    return new Daemon({ client: false, program: file, data: join(folder, "data"), agents: undefined, worktrees: folder, phones: undefined, servers: undefined, machinePort: "0", bench: false });
  };
  const log = () => { try { return readFileSync(join(folder, "log"), "utf8").trim().split("\n"); } catch { return []; } };
  /** Starts, takes a moment to end, and writes both down. */
  const HONEST = `case "$*" in *--client*) r=client;; *) r=server;; esac
echo "start $r" >> $log
trap 'sleep 0.3; echo "end $r" >> $log; exit 0' TERM
echo '{"ready":true,"port":1,"token":"t"}'
while :; do sleep 0.02; done`;

  it("never has two servers at once, whatever the order of the changes", async () => {
    const daemon = program(HONEST);
    await daemon.endpoint();
    await Promise.all([true, false, true, true, false, true].map((client) => daemon.setClient(client)));
    await daemon.stop();
    let runs = 0;
    for (const line of log()) { runs += line.startsWith("start") ? 1 : -1; expect(runs, log().join()).toBeLessThan(2); expect(runs).toBeGreaterThanOrEqual(0); }
    expect(log().filter((line) => line.startsWith("start")).at(-1)).toBe("start client");
    expect(runs).toBe(0);
  }, 20_000);

  it("has one server after a crash and a change at the same time", async () => {
    const daemon = program(`${HONEST.replace("trap", `[ "$r" = server ] && { echo '{"ready":true,"port":1,"token":"t"}'; sleep 0.1; echo "end $r" >> $log; exit 1; }\ntrap`)}`);
    await daemon.endpoint();
    await new Promise((go) => setTimeout(go, 500)); // it crashed, and waits for its second try
    await daemon.setClient(true);
    await new Promise((go) => setTimeout(go, 1_500));
    expect(log()).toEqual(["start server", "end server", "start client"]);
    await daemon.stop();
  }, 20_000);

  it("doesn't say that a role runs when its server could not start", async () => {
    const daemon = program(`case "$*" in *--client*) exit 1;; esac\n${HONEST}`);
    await daemon.endpoint();
    await expect(daemon.setClient(true)).rejects.toThrow();
    // The user presses the button once more.
    await expect(daemon.setClient(true)).rejects.toThrow();
    await daemon.stop();
  }, 20_000);

  it("waits for the old server when the app is closed during a change", async () => {
    const daemon = program(HONEST);
    await daemon.endpoint();
    const change = daemon.setClient(true).catch(() => {});
    await new Promise((go) => setTimeout(go, 50));
    await daemon.stop();
    expect(log()).toContain("end server");
    await change;
    expect(log().filter((line) => line.startsWith("start")).length).toBe(1);
  }, 20_000);
});
