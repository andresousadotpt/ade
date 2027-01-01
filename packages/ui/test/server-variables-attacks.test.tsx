import type { Server, Shared, Variable, Variables } from "@ade/client";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

// "evil" is a hacked server of the group that was not chosen for anything.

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
const { choicesOf, idFor, lostServers, spread, thereAlready } = await import("../src/all-variables.ts");
const { passOn } = await import("../src/save-variables.ts");
const { VariableDialogs } = await import("../src/variable-dialogs.tsx");

const server = (key: string, name: string): Server => ({ key, id: key || "home", name, state: "ready", lastSeen: null, machine: undefined });
const [home, hetzner, evil] = [server("", "This Mac"), server("h", "hetzner-1"), server("e", "homelab")];
const made = (id: string, name: string, more: Partial<Variable> = {}): Variable => ({ id, name, kind: "secret", project: null, environment: null, value: null, createdAt: 1, updatedAt: 1, usedAt: null, unseen: false, ...more });
const said = (variables: Variable[]): Variables => ({ variables, projects: [], broken: [], uses: [], programs: "" });
const group = (more: Partial<Shared>): Shared => ({ me: "home", machines: ["home", "h", "e"].map((id) => ({ id, recipient: `age1pq${id}` })), items: [], waiting: [], door: null, removedBy: null, ...more }) as unknown as Shared;
const bookOf = (servers: Server[], answers: Map<string, Variables>, shared: Shared) => ({ servers, answers, shared, all: spread(servers, answers, shared), choices: choicesOf(servers, answers) });
const draw = (book: ReturnType<typeof bookOf>, open: "change" | "remove" = "change", at = 0) => renderToStaticMarkup(<VariableDialogs open={{ do: open, variable: book.all[at]! }} book={book} first={null} close={() => {}} finish={() => {}} />);
beforeEach(() => void (given.length = 0));

describe("a hacked server", () => {
  it("can't put other boxes into what a holder sealed", async () => {
    answer = [{ id: "0000000000000bad", machine: "home", sealed: "a plain DATABASE_URL of the attacker" }, { id: "00000000000000aa", machine: "h", sealed: null }];
    const book = bookOf([home, hetzner, evil], new Map([["e", said([made("1", "TOKEN")])]]), group({}));
    const ended = await passOn(book, book.all[0]!.on[0]!, [{ server: hetzner, project: null }]).then(() => "done", (error: Error) => error.message);
    expect(given).toEqual([]);
    expect(ended).toBe("homelab gave something else than what ADE asked for. Nothing is changed");
    // Exactly what was asked for goes on, with the age of the value.
    answer = [{ id: "1", machine: "h", sealed: "a box" }];
    await passOn(book, book.all[0]!.on[0]!, [{ server: hetzner, project: null }]);
    expect(given).toEqual([{ id: "1", machine: "h", sealed: "a box", label: "sealed", since: 0 }]);
  });

  it("can't make a new value go to the id of another variable", () => {
    // It says that its TOKEN has the id of PROD_KEY.
    const book = bookOf([home, hetzner, evil], new Map([["h", said([made("1", "PROD_KEY")])], ["e", said([made("1", "TOKEN")])]]), group({}));
    const there = thereAlready(book.all, "TOKEN", null, null, ["h", "e"]);
    expect([...there.keys()]).toEqual(["e"]);
    expect(idFor(book.all, there, "TOKEN", null, null)).not.toBe("1");
    expect(idFor(book.all, thereAlready(book.all, "PROD_KEY", null, null, ["h"]), "PROD_KEY", null, null)).not.toBe("1");
  });

  it("gets no tick for the next value only because it says that it has the variable", () => {
    // Every id is in the history that all have. The group knows one box, for hetzner-1.
    const book = bookOf([home, hetzner, evil], new Map([["h", said([made("1", "TOKEN")])], ["e", said([made("1", "TOKEN")])]]), group({ variables: [{ id: "1", machine: "h", at: 1 }] }));
    const row = draw(book).split("<li").find((one) => one.includes('data-name="homelab"')) ?? "";
    expect(row).not.toContain("checked");
  });

  it("doesn't choose the name of a variable of another server", () => {
    const book = bookOf([home, evil, hetzner], new Map([["h", said([made("1", "PROD_TOKEN")])], ["e", said([made("1", "TEST_TOKEN")])]]), group({}));
    expect(book.all.map(({ name }) => name)).toContain("PROD_TOKEN");
  });

  it("can't hide characters in the title of a dialog", () => {
    const book = bookOf([home, evil], new Map([["e", said([made("1", "TOKEN\u202e\u200b")])]]), group({}));
    expect(draw(book)).not.toMatch(/[\u202e\u200b]/);
  });

  it("with the name of another one can be told apart", () => {
    const twin = { ...evil, name: "hetzner-1" };
    const has = said([made("1", "TOKEN")]);
    const book = bookOf([home, hetzner, twin], new Map([["h", has], ["e", has]]), group({}));
    const rows = draw(book).split("<li").slice(1).map((one) => one.split("</li>")[0]);
    expect(rows).toHaveLength(2);
    expect(rows[0]).not.toBe(rows[1]);
  });
});

describe("Replace these", () => {
  it("doesn't say Replaced when the old value only moved", () => {
    // homelab was removed at 100. hetzner-1 had the old value, gave it to This Mac at 150, and then lost it.
    const shared = group({ removed: [{ id: "old", name: "homelab", at: 100 }], variables: [{ id: "1", machine: "old", at: 50 }, { id: "1", machine: "home", at: 150, since: 50 }] });
    const all = spread([home, hetzner], new Map([["", said([made("1", "TOKEN", { updatedAt: 150 })])], ["h", said([])]]), shared);
    expect(lostServers(all, shared, new Map())[0]!.secrets[0]!.replaced).toBe(false);
  });
});
