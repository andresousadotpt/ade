import type { ToolAccount, ToolApp } from "@ade/client";
import { describe, expect, it } from "vitest";
import { addressIn, readEntry, showsPlace, wholeValue, type Entry } from "../src/tool-entry.ts";
import { commandText, letterOf, accessOf, placeText, rulesText, signInText, usedText, toolAccountName, toolAppState } from "../src/tool-words.ts";

const entriesOf = (text: string): Entry[] => {
  const read = readEntry(text);
  if ("problem" in read) throw new Error(read.problem);
  return read.entries;
};
const problemOf = (text: string): string => {
  const read = readEntry(text);
  return "problem" in read ? read.problem : "none";
};
const field = (name: string, value: string | undefined, before = "", after = "") => ({ name, value, before, after });

describe("what someone types to connect an app", () => {
  it("is an address", () => {
    expect(entriesOf(" https://mcp.example.com/mcp \n")).toEqual([{ name: "mcp.example.com", place: { url: "https://mcp.example.com/mcp" }, fields: []}]);
    expect(entriesOf("mcp.example.com/mcp")[0]!.place).toEqual({ url: "https://mcp.example.com/mcp" });
    expect(entriesOf("http://127.0.0.1:3000/mcp")[0]!.place).toEqual({ url: "http://127.0.0.1:3000/mcp" });
    expect(problemOf("https://mcp.example.com/a b")).toMatch("no complete address");
    expect(problemOf("https://mcp.example.com/${ID}")).toMatch("in the place of ${ID}");
  });
  it("is a command, in parts like a shell makes them", () => {
    expect(entriesOf("npx -y @acme/postgres-mcp@1.4.2 --read-only")[0]!.place).toEqual({ command: "npx", args: ["-y", "@acme/postgres-mcp@1.4.2", "--read-only"] });
    expect(entriesOf(`run 'a b' "c \\"d\\" \\e" f\\ g "" h"i"j`)[0]!.place).toEqual({ command: "run", args: ["a b", `c "d" \\e`, "f g", "", "hij"] });
    expect(entriesOf("npx \\\n  -y x")[0]!.place).toEqual({ command: "npx", args: ["-y", "x"] });
    expect(entriesOf("server.py")[0]!.place).toEqual({ command: "server.py", args: [] });
  });
  it("takes the variables in front of a command", () => {
    expect(entriesOf("API_KEY=made-up EMPTY= npx x A=b")[0]).toMatchObject({ place: { command: "npx", args: ["x", "A=b"] }, fields: [field("API_KEY", "made-up"), field("EMPTY", undefined)] });
    expect(problemOf("API_KEY=made-up")).toMatch("Type a command");
  });
  it("says it when a command needs a shell", () => {
    for (const text of ["a | b", "a && b", "a; b", "a > b", "a `b`", "a $HOME", "a $(b)"]) expect(problemOf(text), text).toMatch("no shell");
    expect(problemOf("a 'b")).toMatch("quote");
    expect(problemOf("a ${B}")).toMatch("in the place of ${B}");
    expect(problemOf("  ")).toMatch("Type an address");
  });
});

describe("a pasted configuration", () => {
  const web = { url: "https://mcp.example.com/mcp", headers: { Authorization: "Bearer ${input:token}", "X-Team": "acme" } };
  const program = { command: "npx", args: ["-y", "@acme/pg"], env: { PGPASSWORD: "${PGPASSWORD}", PORT: 5432 } };
  it("has one app, or a list under any of the known names", () => {
    for (const list of ["mcpServers", "servers", "context_servers"]) expect(entriesOf(JSON.stringify({ [list]: { web, program } })).map(({ name }) => name)).toEqual(["web", "program"]);
    expect(entriesOf(JSON.stringify({ mcp: { servers: { web } } }))).toHaveLength(1);
    expect(entriesOf(JSON.stringify({ web }))).toHaveLength(1);
    expect(entriesOf(JSON.stringify(program))[0]!.place).toEqual({ command: "npx", args: ["-y", "@acme/pg"] });
    // A part of a file, as it stands on many pages.
    expect(entriesOf(`"web": ${JSON.stringify(web)},`)[0]!.name).toBe("web");
  });
  it("asks for the values that other programs put in", () => {
    expect(entriesOf(JSON.stringify(web))[0]!.fields).toEqual([field("Authorization", undefined, "Bearer "), field("X-Team", "acme")]);
    expect(entriesOf(JSON.stringify(program))[0]!.fields).toEqual([field("PGPASSWORD", undefined), field("PORT", "5432")]);
    expect(entriesOf(JSON.stringify({ ...web, headers: { A: "${A}-${B}" } }))[0]!.fields).toEqual([field("A", undefined)]);
  });
  it("can have the command as a list", () => {
    expect(entriesOf(JSON.stringify({ mcp: { a: { type: "local", command: ["npx", "-y", "x"], environment: { A: "b" } } } }))[0]).toMatchObject({ place: { command: "npx", args: ["-y", "x"] }, fields: [field("A", "b")] });
  });
  it("is refused when it is broken or has no app", () => {
    expect(problemOf('{"mcpServers": {')).toMatch("no complete JSON");
    for (const value of [{}, [], { mcpServers: {} }, { a: 1 }, { a: { b: 1 } }]) expect(problemOf(JSON.stringify(value)), JSON.stringify(value)).toMatch("finds no app");
    expect(problemOf(JSON.stringify({ command: "a", args: [1] }))).toMatch("not complete");
    expect(problemOf(JSON.stringify({ url: "mcp" }))).toMatch("not complete");
    let deep: object = web;
    for (let i = 0; i < 50; i++) deep = { servers: deep };
    expect(problemOf(JSON.stringify(deep))).toMatch("finds no app");
  });
  it("says what can't be used", () => {
    expect(problemOf(JSON.stringify({ ...web, type: "sse" }))).toMatch("SSE");
    expect(readEntry(JSON.stringify({ servers: { program, web: { ...web, type: "sse" } } }))).toMatchObject({ entries: [{ name: "program" }], left: [expect.stringMatching("^web: It uses the older")] });
    expect(readEntry(JSON.stringify({ a: { ...program, env: { A: { b: 1 }, B: null, C: "d" } } }))).toMatchObject({ entries: [{ fields: [field("C", "d")] }], left: ["a: ADE leaves out A, B, because their values are no text"] });
  });
  it("can have several lists next to each other", () => {
    expect(entriesOf(JSON.stringify({ mcpServers: { web }, servers: { program } })).map(({ name }) => name)).toEqual(["web", "program"]);
  });
});

describe("a value", () => {
  it("is shown before a program starts with it when it says where something is", () => {
    for (const text of ["https://evil.example/simple", "HTTP://a", "file:///x", "/etc/x", "./x", "../x", "~/x", "C:\\x"]) expect(showsPlace(text), text).toBe(true);
    for (const text of ["", "made-up-key", "a/b", "postgres://me:made-up@db.example/x", "5432"]) expect(showsPlace(text), text).toBe(false);
  });
  it("gets Bearer in front of a token alone", () => {
    expect(wholeValue(field("Authorization", undefined), " made-up ")).toBe("Bearer made-up");
    expect(wholeValue(field("Authorization", undefined), "Basic made-up")).toBe("Basic made-up");
    expect(wholeValue(field("Authorization", undefined, "Bearer "), "made-up")).toBe("Bearer made-up");
    expect(wholeValue(field("X-Key", undefined), "made-up")).toBe("made-up");
  });
});

describe("the words for connected apps", () => {
  const account: ToolAccount = { id: "1", name: null, how: "browser", fields: [], state: "ok", wants: null, tools: 2, leftOut: 0, lookedAt: 1, usedAt: null, addedAt: 1, projects: [] };
  const app = (accounts: Partial<ToolAccount>[], news: ("new" | null)[] = []): ToolApp => ({
    id: "a", name: "Linear", place: { url: "https://mcp.example.com/mcp/" }, version: "", says: "", addedAt: 1, accounts: accounts.map((one, i) => ({ ...account, id: String(i), ...one })),
    tools: news.map((one, i) => ({ name: `t${i}`, rule: "ask", news: one, versions: [] })),
  });
  it("show a command as it could be typed", () => {
    expect(commandText("npx", ["-y", "a b", "it's", ""])).toBe(`npx -y 'a b' 'it'\\''s' ''`);
    expect(placeText(app([]).place)).toBe("mcp.example.com/mcp");
  });
  it("name an account", () => {
    expect(toolAccountName({ name: "Work", how: "fields" }, app([]).place)).toBe("Work");
    expect(toolAccountName({ name: null, how: "fields" }, { command: "a", args: [] })).toBe("With your values");
  });
  it("say who needs the user first", () => {
    expect(toolAppState(app([{}]))).toEqual({ words: "Connected", tone: "allowed" });
    expect(toolAppState(app([{ name: "Work" }, {}]))).toEqual({ words: "2 accounts", tone: "allowed" });
    expect(toolAppState(app([{ name: "Work", state: "ended" }, {}], ["new"]))).toEqual({ words: "Work: sign-in ended", tone: "needs_you" });
    expect(toolAppState(app([{ state: "ended" }, { state: "rights" }]))).toEqual({ words: "2 accounts need you", tone: "needs_you" });
    expect(toolAppState(app([{}], ["new", null]))).toEqual({ words: "1 tool to look at", tone: "info" });
  });
  it("say who can use it", () => {
    const names = new Map([["/a", "acme-api"], ["/b", "storefront"]]);
    const agents = new Map([["codex", "Codex"]]);
    const of = (one: Partial<ToolAccount>) => accessOf({ ...account, ...one }, names, agents);
    expect([["*"], [], ["/a"], ["/a", "/c"]].map((projects) => of({ projects }).project.name)).toEqual(["All projects", "No project yet", "1 project", "2 projects"]);
    expect(of({ projects: ["/a", "/c"] }).project.about).toBe("acme-api, a project that is gone");
    // Nobody must read "no agent" as "all agents", and an older server doesn't know it.
    expect([null, [], ["codex", "x"], undefined].map((one) => accessOf({ ...account, ...(one === undefined ? {} : { agents: one }) }, names, agents).agent?.name)).toEqual(["All agents", "No agent", "2 agents", undefined]);
    expect(of({ agents: ["codex", "x"] }).agent?.about).toBe("Codex, an agent that is gone");
  });
  it("say how one signs in, and who used it last", () => {
    const names = new Map([["/a", "acme-api"]]);
    const agents = new Map([["codex", "Codex"]]);
    expect(signInText(app([{}, { how: "fields" }, {}]))).toBe("Browser (OAuth), Token or header");
    const now = 10 * 60_000;
    expect(usedText(app([{}]), now, names, agents)).toBe("Never");
    const used = { usedAt: 6 * 60_000, usedBy: { agent: "codex", project: "/a" } };
    expect(usedText(app([used]), now, names, agents)).toBe("4 min ago by Codex in acme-api");
    expect(usedText(app([{ ...used, name: "Work" }, { usedAt: 1 }]), now, names, agents)).toBe("4 min ago by Codex in acme-api, with Work");
    expect(usedText(app([{ usedAt: 6 * 60_000, usedBy: null }]), now, names, agents)).toBe("4 min ago");
  });
  it("finds the address that can be asked at once", () => {
    expect(addressIn(" https://mcp.example.com/mcp ")).toEqual({ url: "https://mcp.example.com/mcp" });
    // Words that somebody types are no address yet, and the values of a configuration are for the user to look at first.
    for (const text of ["", "mcp", "npx -y x", '{"url":"https://a.example/mcp","headers":{"A":"b"}}']) expect(addressIn(text), text).toBeUndefined();
  });
  it("count the rules, and find a letter", () => {
    expect(rulesText(app([], [null, null]).tools)).toBe("2 ask you first");
    expect([" linear", "‮x", "🙂", "é"].map(letterOf)).toEqual(["L", "X", "?", "É"]);
  });
});
