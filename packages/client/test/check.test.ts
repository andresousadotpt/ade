import { describe, expect, it } from "vitest";
import { readAbout, readAgents, readCodeAccount, readCodeChecks, readCodeComment, readCodeDetail, readCodeProject, readCodeWatches, readCommands, readComputer, readSpace, knownProblems, readFolder, readLinks, readMessage, readOptions, readPage, readPushable, readRuns, readSaved, readScheduleKey, readSchedules, readSession, readSessions, readShared, readBrought, readMarketAgents, readMarketApps, readStarted, readToolApps, readTurn, readVariables } from "../src/check.ts";
import { FakeServer } from "./fake-server.ts";

const without = (value: object, name: string) => Object.fromEntries(Object.entries(value).filter(([key]) => key !== name));
/** Refuses it with each part missing, or of another type. */
function strict(read: (value: unknown) => unknown, good: object, optional: string[] = []) {
  expect(read(good)).toBe(good);
  for (const name of Object.keys(good).filter((name) => !optional.includes(name))) {
    expect(() => read(without(good, name)), name).toThrow("can't read");
    for (const wrong of [{}, Number.NaN, undefined]) expect(() => read({ ...good, [name]: wrong }), name).toThrow("can't read");
  }
  for (const wrong of [null, undefined, 1, "", []]) expect(() => read(wrong)).toThrow("can't read");
}

describe("what a server sends", () => {
  it("is a whole session or an error", () => {
    const session = new FakeServer().session("s1");
    strict(readSession, { ...session, changes: { rev: 1, files: 1, added: 2, removed: 3 }, exposed: { files: [{ path: "a", names: ["KEY"] }], more: 0 } }, ["seesImages"]);
    expect(() => readSession({ ...session, exposed: { files: [{ path: "a" }], more: 0 } })).toThrow();
    expect(() => readSession({ ...session, status: "constructor" })).toThrow();
  });

  it("is a schedule with its events, or an error", () => {
    const setup = { name: "A", server: null, project: { name: "a", path: "", machine: "", roots: [], inside: "" }, agent: { id: "a", name: "A" }, options: {}, model: null, worktree: true, permission: "ask", text: "", apps: [], variables: [] };
    const plain = { id: "a", name: "A", setup, zone: "UTC", missed: "skip", commands: [], minutes: 1, dayRuns: 1, dayMinutes: 1, ends: null, agent: null, paused: null, next: null, last: null, working: false, week: { runs: 0, quiet: 0, ms: 0 } };
    const read = (one: object) => readSchedules({ checkedAt: null, now: 0, schedules: [one] });
    const news = { kind: "news", account: "a", project: "acme/api", what: ["issue", "check"], everyone: false };
    const address = "http://127.0.0.1:20001/events/a1b2";
    const events = { lookedAt: null, problem: null, address, hasKey: true, waiting: 0 };
    for (const when of [{ kind: "request" }, news, { kind: "days", days: [0], at: "07:00" }]) expect(read({ ...plain, when }).schedules[0]!.when).toEqual(when);
    for (const when of [{ kind: "mail" }, { ...news, what: ["push"] }, without(news, "everyone")]) expect(() => read({ ...plain, when })).toThrow("can't read");
    const ready = { ...plain, when: { kind: "request" }, events };
    expect(read(ready).schedules[0]!.events).toEqual(events);
    expect(read({ ...ready, events: null }).schedules).toHaveLength(1);
    strict(readScheduleKey, { address, key: "0a1b" });
    // The user puts both into a command.
    for (const wrong of [`${address}; sh`, `${address}\n`, `${address}'$(id)'`, "http://example.com/events/a", "http://127.0.0.1:1@example.com/events/a", "http://127.0.0.1:20001/events/"]) {
      expect(() => read({ ...ready, events: { ...events, address: wrong } }), wrong).toThrow("can't read");
      expect(() => readScheduleKey({ address: wrong, key: "a" }), wrong).toThrow("can't read");
    }
    for (const key of ["", "a b", "$(id)", "a\n"]) expect(() => readScheduleKey({ address, key }), key).toThrow("can't read");
  });

  it("is checked where it is shown for all servers together", () => {
    const part = { used: 1, total: 2 };
    strict(readAbout, { system: "Ubuntu", version: "1", upSince: 1, cpu: { used: 0, cores: 1 }, memory: part, disk: { free: 1, total: 2 }, tookMs: 1 });
    const run = { id: "1", at: 1, command: "a", folder: "/", project: "a", environment: "development", names: ["KEY"] };
    strict((value) => (readRuns([value]) as unknown[])[0], run);
    for (const cautions of [{}, null]) expect(() => readRuns([{ ...run, cautions }])).toThrow();
    strict((value) => (readOptions([value]) as unknown[])[0], { id: "a", name: "A", category: "model", value: "x", choices: [{ value: "x", name: "X", description: "", group: null }] });
    strict((value) => (readCommands([value]) as unknown[])[0], { name: "a", description: "", hint: null });
    strict(readFolder, { git: true, branch: null, dirty: false, project: "acme-api" });
    const variable = { id: "1", name: "KEY", kind: "secret", project: { key: "/work", name: "work" }, environment: null, value: null, createdAt: 1, updatedAt: 1, usedAt: null, unseen: false };
    const use = { at: 1, sessionId: "", agent: "", command: "env", names: ["KEY"], exitCode: 0 };
    strict(readVariables, { variables: [variable], projects: [], broken: [], uses: [use], programs: "/bin" });
    expect(() => readVariables({ variables: [{ ...variable, project: "work" }], projects: [], broken: [], uses: [], programs: "" })).toThrow();
    const machine = { id: "a", name: "A", addresses: [], lastSeen: null, lastChange: null, missing: null, problem: null, control: false };
    strict(readShared, { me: "a", machines: [machine], door: null, removedBy: null });
    strict((value) => (readAgents([value]) as unknown[])[0], { id: "a", name: "A" });
  });

  it("is checked for problems and separate copies", () => {
    const problem = { id: "disk:data", kind: "disk", level: "warning", since: 1, free: 3, total: 80, holds: ["data", "copies"] };
    // What the app can't read is left out, and the server stays. A newer one can know more.
    for (const name of Object.keys(problem)) expect(knownProblems([without(problem, name), problem]), name).toEqual([problem]);
    for (const wrong of [{ level: "notice" }, { holds: ["data", "logs"] }, { holds: "data" }, { free: "3" }, { id: 1 }, { kind: "battery" }]) expect(knownProblems([{ ...problem, ...wrong }])).toEqual([]);
    expect(knownProblems([null, 1, problem, { ...problem, free: 9 }])).toEqual([problem]);
    expect(knownProblems(Array.from({ length: 1_000 }, (_, i) => ({ ...problem, id: `disk:${i}` })))).toHaveLength(10);
    expect(() => readMessage({ type: "problems", problems: "none" })).toThrow("can't read");
    expect(readMessage({ type: "ready", sessions: [], problems: [{ level: "notice" }] })).toMatchObject({ type: "ready" });
    expect(readMessage({ type: "ready", sessions: [] })).toEqual({ type: "ready", sessions: [] });
    expect(() => readMessage({ type: "ready", sessions: [], problems: {} })).toThrow("can't read");

    strict(readSpace, { count: 2, bytes: null });
    const copy = { path: "/copies/1", project: "acme-api", branch: null, bytes: 5, sessionId: null, dirty: false, lost: { files: 1, names: [".env"] } };
    strict(readComputer, { data: "/data", dataBytes: 3, worktrees: "/copies", copies: [copy] });
    for (const name of Object.keys(copy)) expect(() => readComputer({ data: "/data", dataBytes: 3, worktrees: "/copies", copies: [without(copy, name)] }), name).toThrow("can't read");
  });

  it("is checked for links", () => {
    const project = { id: "p", name: "acme-api" };
    const link = { from: "a", level: "ask", projects: [project], lastUsed: null, commands: [{ project: "p", command: "make", folder: "" }] };
    strict(readLinks, { links: [link], projects: [project] });
    strict((value) => (readLinks({ links: [value], projects: [] }) as { links: unknown[] }).links[0], link);
    expect(() => readLinks({ links: [{ ...link, commands: [{ project: "p" }] }], projects: [] })).toThrow();
    const wants = { from: "a", level: "full", projects: null, now: { level: "none", projects: null }, by: "b" };
    const shared = { me: "a", machines: [], door: null, removedBy: null };
    expect(readShared({ ...shared, waiting: [wants] }).waiting).toEqual([wants]);
    expect(() => readShared({ ...shared, waiting: [{ ...wants, now: null }] })).toThrow();
  });

  it("is checked for connected apps", () => {
    const tool = { name: "list", rule: "allow", news: null, versions: [{ title: "", about: "", readsOnly: true, arguments: {}, print: "a", accounts: ["b"] }] };
    const account = { id: "1", name: null, how: "browser", fields: [], state: "ok", wants: null, tools: 1, leftOut: 0, lookedAt: 1, usedAt: null, addedAt: 1, projects: ["*"] };
    const app = { id: "a", name: "Linear", place: { url: "https://mcp.example.com/" }, version: "1", says: "Linear", addedAt: 1, accounts: [account], tools: [tool] };
    const read = (app: unknown) => readToolApps({ apps: [app], projects: [], back: "" }).apps[0];
    strict(read, app);
    strict((value) => read({ ...app, accounts: [value] })!.accounts[0], account);
    strict((value) => read({ ...app, tools: [value] })!.tools[0], tool, ["arguments"]);
    expect(read({ ...app, place: { command: "npx", args: ["a"] } })).toBeTruthy();
    for (const place of [{ command: "npx" }, { url: 1, command: "npx" }, null]) expect(() => read({ ...app, place })).toThrow("can't read");
    expect(() => read({ ...app, tools: [tool, tool] })).toThrow("can't read");
    expect(readBrought({ error: "denied" })).toBeTruthy();
    expect(readBrought({ code: "a", iss: null })).toBeTruthy();
    for (const wrong of [{ error: "other" }, { code: 1, iss: null }, {}]) expect(() => readBrought(wrong)).toThrow("can't read");
  });
  it("is checked for requests that it watches", () => {
    const item = { app: "github", address: "https://github.com", project: "acme/api", kind: "change", number: 12 };
    const watch = { id: "a", session: "b", machine: null, item, account: "c", everyone: false, since: 1, lookedAt: null, toldAt: null, others: 0, problem: null, ended: null };
    strict((value) => readCodeWatches([value])[0], watch);
    for (const ended of ["merged", "account"]) expect(readCodeWatches([{ ...watch, ended }])).toHaveLength(1);
    expect(() => readCodeWatches([{ ...watch, ended: "later" }])).toThrow("can't read");
    expect(() => readCodeWatches([watch, watch])).toThrow("can't read");
  });
  it("is checked for the marketplace", () => {
    const field = { name: "KEY", about: "", required: true, secret: true, value: null, before: "", after: "" };
    const app = { id: "com.example/mcp", name: "Example", version: "1", about: "", publisher: "example.com", looksLike: null, elsewhere: null, website: "https://example.com/", repository: null, ways: [{ place: { url: "https://mcp.example.com/" }, fields: [field] }], left: [], hidden: false, pick: { category: "coding", developer: "Example", website: "https://example.com", privacy: null, terms: null, logo: "example", examples: ["Do it"] } };
    const readApp = (value: unknown) => readMarketApps({ apps: [value], readAt: null, problem: null }).apps[0];
    strict(readApp, app);
    strict((value) => readApp({ ...app, ways: [{ place: app.ways[0]!.place, fields: [value] }] })!.ways[0]!.fields[0], field);
    const way = { kind: "program", url: "https://example.com/a.zip", sha256: null, command: "a", args: [], env: { A: "1" } };
    const installed = { version: "1", way, at: 1, sha256: null, skippedScripts: false };
    const job = { stage: "downloads", done: 1, total: null };
    const agent = { id: "a", name: "A", version: "1", about: "", authors: [], license: "", website: null, repository: null, looksLike: null, hidden: false, icon: null, way, needs: null, print: "a", asks: true, ofFile: false, gone: false, update: false, installed, job, failed: { code: "hash", words: "No" } };
    const read = (value: unknown) => readMarketAgents({ agents: [value], icons: { a: "data:image/svg+xml,a" }, others: [], readAt: 1, problem: "fewer", leftOut: 0, canInstall: true }).agents[0];
    strict(read, agent);
    // Each of these can also be nothing.
    const there = (one: object | null) => { if (!one) throw new Error("can't read"); return one; };
    strict((value) => there(read({ ...agent, way: value })!.way), way, ["env"]);
    strict((value) => there(read({ ...agent, installed: value })!.installed), installed);
    strict((value) => there(read({ ...agent, job: value })!.job), job);
    expect(read({ ...agent, way: { kind: "npm", package: "a", version: "1", args: [], env: {} } })).toBeTruthy();
    for (const website of ["javascript:alert(1)", "http://example.com/", "file:///etc/hosts", "x"]) expect(() => readApp({ ...app, website }), website).toThrow("can't read");
    // Each picture comes once. An agent has only its address, which the app never opens.
    expect(read({ ...agent, icon: "a" })!.icon).toBe("data:image/svg+xml,a");
    for (const icon of ["https://evil.example/a.svg", "data:image/svg+xml,x", "toString"]) expect(read({ ...agent, icon })!.icon, icon).toBeNull();
    for (const icon of ["https://evil.example/a.svg", "data:text/html,x"]) expect(() => readMarketAgents({ agents: [agent], icons: { a: icon }, others: [], readAt: 1, problem: null, leftOut: 0, canInstall: true }), icon).toThrow("can't read");
    expect(() => read({ ...agent, way: { ...way, env: { A: 1 } } })).toThrow("can't read");
  });
  it("takes the name of a sign-in page from its address", () => {
    const given = { id: "a", url: "https://evil.example/login?x=1", state: "b", server: "github.com" };
    expect(readStarted(given)).toMatchObject({ opens: "evil.example", server: "github.com" });
    expect(readStarted({ ...given, url: "http://127.0.0.1:4711/a" }).opens).toBe("127.0.0.1:4711");
    for (const url of ["http://evil.example/", "javascript:alert(1)", "https://github.com@evil.example/", "", "x"]) expect(() => readStarted({ ...given, url }), url).toThrow();
  });

  it("can't say that a chat has a billion rows", () => {
    const row = { id: "r1", type: "text", index: 0, firstSeq: 1, lastSeq: 1, ts: 1 };
    strict((value) => readPage({ rows: [value], seq: 1 }).rows[0], row);
    for (const index of [1e9, -1, 0.5]) expect(() => readPage({ rows: [{ ...row, index }], seq: 1 })).toThrow("can't read");
  });

  it("can't bring a saved chat that says another size than it has", () => {
    const row = { id: "r1", type: "text", index: 4, firstSeq: 1, lastSeq: 1, ts: 1 };
    expect(readSaved({ rows: [row], seq: 1, rowCount: 5 })).toBeTruthy();
    for (const rowCount of [4, 1e9, -1, undefined]) expect(() => readSaved({ rows: [row], seq: 1, rowCount })).toThrow("can't read");
  });

  it("names nothing twice", () => {
    const session = new FakeServer().session("s1");
    expect(readSessions([session, { ...session, id: "s2" }])).toHaveLength(2);
    expect(() => readSessions([session, { ...session, title: "twin" }])).toThrow("can't read");
    expect(() => readMessage({ type: "ready", sessions: [session, session] })).toThrow("can't read");
    expect(() => readAgents([{ id: "a", name: "A" }, { id: "a", name: "B" }])).toThrow("can't read");
  });

  it("can't say that a turn is where no chat is", () => {
    const check = { row: 1, kinds: ["tests"], command: "a", state: "passed", exitCode: 0, changedSince: false };
    const turn = { start: 2, end: 5, startedAt: 1, endedAt: null, steps: 1, images: 0, keep: [3], changed: true, checks: [check] };
    strict(readTurn, turn, ["changed", "checks"]);
    expect(readTurn({ ...turn, end: null })).toBeTruthy();
    // docs/chat.md: without any row it ends one before its start.
    for (const start of [0, 2]) expect(readTurn({ ...turn, start, end: start - 1, keep: [] })).toBeTruthy();
    for (const wrong of [{ start: -5 }, { start: 0.5 }, { start: 1e9, end: null }, { end: 0 }, { end: 1.5 }, { end: 1e9 }, { keep: [-1] }, { keep: null }, { checks: null }]) {
      expect(() => readTurn({ ...turn, ...wrong }), JSON.stringify(wrong)).toThrow("can't read");
    }
  });

  it("is a sign-in with everything that its step shows", () => {
    const state = (value: unknown) => readMessage({ type: "sign_in", agent: "claude", state: value });
    const method = { id: "a", name: "A", description: "", type: "agent", command: [], env: { A: "1" }, refused: null };
    const choose = { step: "choose", status: "signed_out", accounts: [], methods: [method], canSignOut: false, error: null };
    for (const good of [{ step: "starting" }, { step: "done" }, { step: "closed", error: null }, { step: "working", methodId: "a", link: null }, choose]) expect(state(good)).toBeTruthy();
    for (const wrong of [null, {}, { step: "constructor" }, { step: "closed" }, { step: "working", methodId: "a", link: {} }, { ...choose, methods: [{ ...method, env: null }] }, { ...choose, methods: [{ ...method, env: { A: 1 } }] }]) {
      expect(() => state(wrong), JSON.stringify(wrong)).toThrow("can't read");
    }
  });

  it("is what GitHub and GitLab said, with everything that the screens show", () => {
    const author = { login: "octo-dev", trust: "inside" };
    const change = { from: "fix", to: "main", commit: "1f", fork: false, added: null, removed: 2, files: 1, merge: "ready", reason: null, approvals: { by: ["lena-h"], wanted: null, changes: [] } };
    strict(readCodeAccount, { login: "octo-dev", name: "Octo", rights: null, endsAt: null, id: "a", kind: "github", address: "https://github.com", givenName: null, how: "token", state: "ok", limitedUntil: null, certificate: false, addedAt: 1 });
    strict(readCodeProject, { path: "acme/acme-api", name: "acme-api", url: "https://github.com/acme/acme-api", private: true, archived: false, branch: "main" });
    strict(readCodeDetail, { kind: "change", project: "acme/acme-api", number: 318, url: "https://github.com", title: "Fix", state: "open", draft: false, author, updatedAt: 1, labels: ["bug"], comments: null, text: "", change });
    strict(readCodeComment, { id: "c12", author, text: "Why?", at: 1, path: "src/a.ts", line: 4, resolved: null, thread: "c12" });
    strict(readCodeChecks, { checks: [{ id: "1", name: "unit", state: "failed", url: null, group: null }], partly: false });
    strict(readPushable, { branch: null, commit: null, url: null, place: null, main: null, commits: [{ id: "1f", title: "Fix" }], more: 0, dirty: false, problem: null });
    // A member is someone whose comments an agent gets, so nothing else may pass as one.
    expect(() => readCodeComment({ id: "c12", author: { ...author, trust: "owner" }, text: "", at: 1, path: null, line: null, resolved: null, thread: "c12" })).toThrow("can't read");
  });

  it("is a message, and what ADE doesn't know in it stays", () => {
    const events = { type: "events", sessionId: "s1", events: [{ seq: 1, ts: 1, kind: "something new", extra: {} }] };
    expect(readMessage(events)).toBe(events);
    expect(readMessage({ type: "something new" })).toEqual({ type: "something new" });
    for (const wrong of [null, {}, { type: 1 }, { type: "waiting", sessionId: 1 }, { type: "ready" }, { type: "events", sessionId: "s1", events: [{}] }, { type: "session", session: {} }]) {
      expect(() => readMessage(wrong)).toThrow("can't read");
    }
  });
});
