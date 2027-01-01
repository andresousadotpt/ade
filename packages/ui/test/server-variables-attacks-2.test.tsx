import type { Server, Shared, Variable, Variables } from "@ade/client";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";

// Variations of server-variables-attacks.test.tsx. Each one asserts what docs/server-variables.md promises.

const given: unknown[] = [];
let answer: unknown[] = [];
vi.mock("../src/core.ts", async (original) => ({
  ...(await original<object>()),
  client: { subscribeConnected() {}, subscribeSessions() {}, home: { giveBoxes: (boxes: unknown[]) => { given.push(...boxes); return Promise.resolve(); } }, at: () => ({ sealVariable: () => Promise.resolve(answer) }) },
}));
vi.mock("../src/seal.ts", async (original) => ({ ...(await original<object>()), seal: () => Promise.resolve("sealed") }));
vi.mock("../src/app.ts", () => ({ isMac: false }));
vi.hoisted(() => {
  const none = new Proxy(() => {}, { get: (_, name) => (name === Symbol.toPrimitive ? () => "" : none), apply: () => none }) as never;
  Object.assign(globalThis, { indexedDB: { open: () => ({}) }, window: { ade: { bench: false, setup: () => ({ role: "server", step: "done", fixed: true }) }, addEventListener() {}, matchMedia: () => none }, document: none, localStorage: { getItem: () => null, setItem() {} } });
});
const { choiceOf, choicesOf, idFor, lostServers, spread, thereAlready } = await import("../src/all-variables.ts");
const { passOn } = await import("../src/save-variables.ts");
const { VariableDialogs } = await import("../src/variable-dialogs.tsx");

const server = (key: string, name: string, state: Server["state"] = "ready"): Server => ({ key, id: key || "home", name, state, lastSeen: null, machine: undefined });
const [home, hetzner, evil, mini] = [server("", "This Mac"), server("h", "hetzner-1"), server("e", "homelab"), server("m", "mac-mini", "offline")];
const made = (id: string, name: string, more: Partial<Variable> = {}): Variable => ({ id, name, kind: "secret", project: null, environment: null, value: null, createdAt: 1, updatedAt: 1, usedAt: null, unseen: false, ...more });
const said = (variables: Variable[], projects: Variables["projects"] = []): Variables => ({ variables, projects, broken: [], uses: [], programs: "" });
const group = (more: object): Shared => ({ me: "home", machines: ["home", "h", "e", "m"].map((id) => ({ id, recipient: `age1pq${id}` })), items: [], waiting: [], door: null, removedBy: null, ...more }) as unknown as Shared;
const bookOf = (servers: Server[], answers: Map<string, Variables>, shared: Shared) => ({ servers, answers, shared, all: spread(servers, answers, shared), choices: choicesOf(servers, answers) });
beforeEach(() => void (given.length = 0));
const box = (machine: string, at: number, since: number | null = null) => ({ id: "1", machine, at, since, claimed: false });

it("doesn't say Replaced while an offline server is about to get the old value", () => {
  // homelab was removed at 100. This Mac gave the old value to mac-mini at 150, and got a new one at 160.
  const shared = group({ removed: [{ id: "old", name: "homelab", at: 100 }], variables: [box("old", 50), box("m", 150, 50), box("home", 160)] });
  const all = spread([home, mini], new Map([["", said([made("1", "TOKEN", { updatedAt: 160 })])]]), shared);
  expect(lostServers(all, shared, new Map())[0]!.secrets[0]!.replaced).toBe(false);
});

it("doesn't say Replaced for a moved value when only this computer is left", () => {
  const shared = group({ removed: [{ id: "old", name: "homelab", at: 100 }], variables: [box("old", 50), box("home", 150, 50)] });
  const all = spread([home], new Map([["", said([made("1", "TOKEN", { updatedAt: 150 })])]]), shared);
  expect(lostServers(all, shared, new Map())[0]!.secrets[0]!.replaced).toBe(false);
});

it("doesn't take a far age from a holder", async () => {
  const book = bookOf([home, hetzner, evil], new Map([["e", said([made("1", "TOKEN", { updatedAt: 9e15 })])]]), group({}));
  answer = [{ id: "1", machine: "home", sealed: "a box" }];
  await passOn(book, book.all[0]!.on[0]!, [{ server: home, project: null }]);
  expect((given[0] as { since: number }).since).toBeLessThanOrEqual(Date.now());
});

it("keeps an id for one project", () => {
  // homelab, which the user chose, says that the id of hetzner's TOKEN for storefront is its TOKEN for acme-api.
  const at = (name: string) => ({ key: `/${name}`, name });
  const projects = [at("acme-api"), at("storefront")];
  const book = bookOf([home, hetzner, evil], new Map([["h", said([made("1", "TOKEN", { project: at("storefront") })], projects)], ["e", said([made("1", "TOKEN", { project: at("acme-api") })], projects)]]), group({ variables: [box("h", 1), box("e", 2)] }));
  const acme = book.choices.find(({ name }) => name === "acme-api")!;
  const there = thereAlready(book.all, "TOKEN", acme, null, ["h", "e"]);
  expect([...there.keys()]).toEqual(["e"]);
  expect(idFor(book.all, there, "TOKEN", "acme-api", null)).not.toBe("1");
});

it("doesn't let another holder choose the project of a secret", () => {
  const [acme, store] = [{ key: "/acme", name: "acme-api" }, { key: "/store", name: "storefront" }];
  const book = bookOf([home, evil, hetzner], new Map([
    ["", said([made("1", "TOKEN", { project: acme })], [store, acme])],
    // The path of one project with the name of the other.
    ["e", said([made("1", "TOKEN", { project: { key: "/e/store", name: "acme-api" } })], [{ key: "/e/store", name: "storefront" }])],
    ["h", said([], [acme, store])],
  ]), group({ variables: [box("home", 1), { ...box("e", 2), claimed: true }] }));
  expect(book.all).toHaveLength(1);
  expect(choiceOf(book.choices, book.all[0]!)!.name).toBe("acme-api");
});

it("tells names apart that only look different in the code", () => {
  const has = said([made("1", "TOKEN")]);
  for (const name of ["hetzner-1".replace("e", "\u0435"), "mac  mini"]) {
    const other = { ...hetzner, name: name.includes("mac") ? "mac mini" : "hetzner-1" };
    const book = bookOf([home, other, { ...evil, name }], new Map([["h", has], ["e", has]]), group({ variables: [box("h", 1), box("e", 2)] }));
    const html = renderToStaticMarkup(<VariableDialogs open={{ do: "change", variable: book.all[0]! }} book={book} first={null} close={() => {}} finish={() => {}} />);
    expect.soft(html.match(/tick-key/g), name).toHaveLength(2);
  }
});

it("warns about a server that claims a variable and doesn't say its name", () => {
  const book = bookOf([home, evil], new Map([["", said([made("1", "TOKEN")])], ["e", said([])]]), group({ variables: [box("home", 1), { ...box("e", 2), claimed: true }] }));
  const html = renderToStaticMarkup(<VariableDialogs open={{ do: "change", variable: book.all[0]! }} book={book} first={null} close={() => {}} finish={() => {}} />);
  const row = html.split("<li").find((one) => one.includes('data-name="homelab"')) ?? "";
  expect(row).toContain("Only this server itself says");
});
