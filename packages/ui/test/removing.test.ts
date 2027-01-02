import { readSchedules, type Agent, type Scheduled, type Session, type Shared, type SharedItem, type ToolApp, type Variable } from "@ade/client";
import { describe, expect, it } from "vitest";
import { codeHostOf } from "../src/backup-names.ts";
import { behindOf, oldRulesWords } from "../src/behind-words.ts";
import { activeOf, appsOf, changedIn, firstFit, isDone, movedSchedule, onlyHere, secretsOf, isTrusted, keptSchedules, mergedCutOff, moreAgents, moreApps, readCutOff, readKnown, taskWords, stepsLeft, stepsOf, usedAgents, type CutOff } from "../src/cut-off-words.ts";
import { couldWords } from "../src/server-links.ts";

// What follows when a computer goes, as docs/removing.md says it.

const setup = { name: "Fix CI", server: { machine: "h", name: "hetzner-1" }, project: { name: "acme-api", path: "/work/acme-api", machine: "h", roots: ["1"], inside: "" }, agent: { id: "a", name: "Agent" }, options: { model: "b" }, model: "B", worktree: true, permission: "edits", text: "Look at CI", apps: null, variables: ["TOKEN"] } as const;
const schedule = { id: "s1", name: "New failures", setup, when: { kind: "hours", every: 2, minute: 0 }, zone: "Europe/Lisbon", missed: "skip", commands: [{ command: "pnpm test", names: ["TOKEN"] }], minutes: 30, dayRuns: 12, dayMinutes: 120, ends: 9, agent: "a", paused: null, next: 5, last: null, working: false, week: { runs: 1, quiet: 1, ms: 1 } } as unknown as Scheduled;
const schedulesIn = (value: unknown) => readSchedules({ checkedAt: null, now: 0, schedules: value }).schedules;
const list: CutOff = { id: "k", me: "here", name: "hetzner-1", at: 1, tailscale: false, links: 0, agents: [], apps: [], more: 0, secrets: [], unnamed: 0, schedules: [], leftOut: 0, lost: { sessions: 0, files: 0 }, done: [] };
const joined = (names: string[]) => names.join(", ");

describe("a schedule that goes to another server", () => {
  it("keeps what it may do, and leaves the old server behind", () => {
    const moved = movedSchedule(schedule, false);
    expect(moved).toMatchObject({ name: "New failures", when: schedule.when, minutes: 30, dayRuns: 12, dayMinutes: 120, ends: 9, commands: schedule.commands });
    expect(moved.setup).toMatchObject({ server: null, permission: "edits", text: "Look at CI", project: setup.project });
    for (const own of ["id", "agent", "paused", "last", "week"]) expect(moved).not.toHaveProperty(own);
  });
  it("brings no rights from a lost one", () => {
    const moved = movedSchedule(schedule, true);
    expect([moved.commands, moved.setup.permission, moved.setup.apps]).toEqual([[], "ask", []]);
  });
  it("goes to a server that has all of it, and not to this computer when there is another", () => {
    const servers = ["", "h", "m"].map((key) => ({ key }));
    const fits = (...all: [string, string[]][]) => new Map(all.map(([key, missing]) => [key, { missing, folder: null, agent: null }]));
    expect(firstFit(servers, fits(["", []], ["h", ["no agent"]], ["m", []]))).toBe("m");
    expect(firstFit(servers, fits(["", []], ["h", ["no agent"]]))).toBe("");
    expect(firstFit(servers, fits(["h", ["no agent"]]))).toBeNull();
    expect(firstFit([], fits())).toBeNull();
  });
  it("is one with times to come", () => {
    expect(activeOf([schedule, { ...schedule, id: "s2", paused: "you" }, { ...schedule, id: "s3", paused: "ended" }]).map(({ id }) => id)).toEqual(["s1"]);
    expect(activeOf(undefined)).toEqual([]);
  });
});

describe("what to cut off", () => {
  it("is only the trust for a server that was never used", () => {
    expect(stepsOf(list, joined)).toEqual([{ id: "trust", kind: "trust", name: "Stop trusting it", about: "Removes its key" }]);
  });
  it("has a row for everything that was there", () => {
    const full: CutOff = { ...list, tailscale: true, links: 2, agents: [{ id: "a", name: "Agent", icon: null }], apps: [{ id: "g", name: "GitHub", url: "https://github.com/mcp", accounts: ["work", ""] }, { id: "s", name: "Sentry", url: null, accounts: [""] }], secrets: ["A", "B"], unnamed: 3 };
    const steps = stepsOf(full, joined);
    expect(steps.map(({ kind, about }) => [kind, about])).toEqual([
      ["tailscale", "Ends its connections"], ["trust", "Removes its key and 2 links"], ["agent", "Was used there. End it in your account"],
      ["app", "Was connected there as work. End it in your account"], ["app", "Was connected there. End it in your account"], ["variables", "It still knows A, B, and 3 more without a name here"],
    ]);
    expect(stepsOf({ ...list, links: 1, unnamed: 1 }, joined).map(({ about }) => about)).toEqual(["Removes its key and 1 link", "It still knows 1 without a name here"]);
    // Nobody can tick the trust: it is done when the computer is out of the group.
    const ticked = { ...full, done: ["trust", "agent a"] };
    expect(isDone(steps[1]!, ticked, true)).toBe(false);
    expect([stepsLeft(steps, ticked, true), stepsLeft(steps, ticked, false)]).toEqual([5, 4]);
  });
  it("names the agents that can be signed in, and the accounts without their secrets", () => {
    const agent = (id: string, last: unknown) => ({ id, name: id, last }) as unknown as Agent;
    expect(usedAgents([agent("used", { how: "signed_in" }), agent("old", undefined), agent("never", null), agent("out", { how: "signed_out" })]).map(({ id }) => id)).toEqual(["used", "old"]);
    const key = ["made", "up"].join("-");
    const app = (id: string, place: object, ...accounts: object[]) => ({ id, name: id, place, accounts }) as unknown as ToolApp;
    const apps = appsOf([app("web", { url: `https://mcp.example.com/mcp?key=${key}#${key}` }, { how: "token", name: "work" }), app("program", { command: "npx" }, { how: "token", name: null }), app("open", { url: "https://open.example.com" }, { how: "none", name: null })]);
    expect(apps).toEqual([{ id: "web", name: "web", url: "https://mcp.example.com", accounts: ["work"] }, { id: "program", name: "program", url: null, accounts: [""] }]);
    expect(JSON.stringify(apps)).not.toContain(key);
    // An address of the Marketplace is public.
    const url = "https://mcp.example.com/mcp";
    expect(appsOf([app("web", { url }, { how: "token", name: "work" }), app("odd", { url: "no address" }, { how: "token", name: null })], (one) => one === url).map((one) => one.url)).toEqual([url, null]);
  });
  it("has room for a list, whatever a server says", () => {
    const long = "x".repeat(1_000_000);
    const agents = Array.from({ length: 40 }, (_, i) => ({ id: `a${i}`, name: long, icon: long, last: { how: "answered" } })) as unknown as Agent[];
    const apps = Array.from({ length: 40 }, (_, i) => ({ id: `p${i}`, name: long, place: { command: "npx" }, accounts: Array.from({ length: 40 }, () => ({ how: "token", name: long })) })) as unknown as ToolApp[];
    expect([moreAgents(agents), moreApps(apps), moreAgents(undefined)]).toEqual([10, 10, 0]);
    expect(JSON.stringify([usedAgents(agents), appsOf(apps)]).length).toBeLessThan(60_000);
    // A very long schedule doesn't push out the others, and the list says that one is missing.
    const kept = keptSchedules([{ ...schedule, id: "long", name: long }, schedule]);
    expect([kept.leftOut, kept.schedules.map(({ id, commands, setup: { apps: own } }) => [id, commands, own])]).toEqual([1, [["s1", [], []]]]);
    expect(stepsOf({ ...list, more: 10 }, joined).map(({ name }) => name)).toEqual(["Stop trusting it", "10 more agents and apps"]);
  });
  it("is made again while the computer is trusted, and keeps what was done", () => {
    const github = { id: "g", name: "GitHub", url: null, accounts: ["work"] };
    const before: CutOff = { ...list, links: 2, apps: [github], secrets: ["A"], done: ["agent a"], schedules: [schedule] };
    const now: CutOff = { ...list, at: 2, apps: [{ ...github, accounts: ["home"] }, { ...github, id: "s", name: "Sentry" }], secrets: ["B"] };
    expect(mergedCutOff(before, now)).toEqual({ ...now, links: 2, secrets: ["B", "A"], done: ["agent a"] });
  });
  it("doesn't say that it is done when this computer was the one that left", () => {
    const shared = (me: string, ...ids: string[]) => ({ me, machines: ids.map((id) => ({ id })) }) as unknown as Shared;
    expect([isTrusted(list, undefined), isTrusted(list, shared("here", "here", "k")), isTrusted(list, shared("here", "here")), isTrusted(list, shared("new", "new"))]).toEqual([true, true, false, undefined]);
    const [trust] = stepsOf(list, joined);
    expect([isDone(trust!, list, undefined), isDone(trust!, { ...list, done: ["trust"] }, undefined)]).toEqual([false, true]);
  });
  it("says how much of a task is not in the line", () => {
    expect([taskWords("\n Look at CI \n\n\nand say\nwhat is new"), taskWords("Look"), taskWords(" \n")]).toEqual([{ first: "Look at CI", more: "and 2 more lines" }, { first: "Look", more: "" }, { first: "It has no task", more: "" }]);
  });
  it("keeps the name of a secret, and nothing of a plain value", () => {
    const variable = (name: string, kind: string, value: string | null) => ({ id: name, name, kind, value, project: null }) as unknown as Variable;
    expect(secretsOf([variable("TOKEN", "secret", null), variable("PORT", "plain", "3000")])).toEqual([{ id: "TOKEN", name: "TOKEN" }]);
  });
  it("counts the sessions with changes", () => {
    const session = (files: number | null) => ({ changes: files === null ? null : { files } }) as unknown as Session;
    expect(changedIn([session(3), session(0), session(null), session(1)])).toEqual({ sessions: 2, files: 4 });
  });
  it("comes back as it was saved, whatever somebody wrote there", () => {
    const full: CutOff = { ...list, tailscale: true, links: 2, agents: [{ id: "a", name: "Agent", icon: null }], apps: [{ id: "g", name: "GitHub", url: null, accounts: ["work"] }], secrets: ["A"], unnamed: 1, schedules: [schedule], lost: { sessions: 1, files: 2 }, done: ["agent a"] };
    expect(readCutOff(JSON.stringify(full), schedulesIn)).toEqual(full);
    for (const odd of [null, "", "{", "3", "{}", '"x"', "null", "[]", '{"id":3}', '{"id":""}']) expect(readCutOff(odd, schedulesIn), String(odd)).toBeUndefined();
    const half = readCutOff(JSON.stringify({ id: "k", links: -1, agents: [{ id: 3 }], apps: "x", secrets: ["A", 1], schedules: [{ name: "x" }], lost: [], done: {}, tailscale: "yes" }), schedulesIn);
    expect(half).toEqual({ ...list, me: "", name: "A computer", at: 0 });
    const known = { schedules: [schedule], leftOut: 1, apps: [], more: 2, secrets: [{ id: "1", name: "TOKEN" }] };
    expect(readKnown(JSON.stringify(known), schedulesIn)).toEqual(known);
    expect(readKnown('{"schedules":"no","apps":[{}],"secrets":[{"id":1}],"more":-1}', schedulesIn)).toEqual({ schedules: [], leftOut: 0, apps: [], more: 0, secrets: [] });
    for (const odd of ["[1]", "3", null]) expect(readKnown(odd, schedulesIn)).toBeUndefined();
  });
});

it("one computer without a backup can lose the settings, when there are some", () => {
  const shared = (count: number, ...items: [string, unknown][]) => ({ machines: Array.from({ length: count }, () => ({})), items: items.map(([item, content]) => ({ item, content })) }) as unknown as Shared;
  const backup = (more: object = {}) => ({ has: { settings: 1, variables: 0, others: 0 }, fileAt: null, repository: null, ...more }) as Parameters<typeof onlyHere>[1];
  const edits: [string, unknown] = ["setting/edits", "never"];
  expect(onlyHere(shared(1, edits), backup())).toBe(true);
  expect(onlyHere(shared(1, ["setup/1", {}]), backup())).toBe(true);
  expect(onlyHere(shared(1), backup({ has: { settings: 0, variables: 1, others: 0 } }))).toBe(true);
  // Nothing to lose, another copy, a backup, or nobody knows it yet.
  for (const [all, saved] of [[shared(1, ["machine/a", {}], ["setting/edits", null]), backup()], [shared(2, edits), backup()], [shared(1, edits), backup({ fileAt: 1 })], [shared(1, edits), backup({ repository: {} })], [shared(1, edits), undefined], [undefined, backup()]] as const) expect(onlyHere(all, saved)).toBe(false);
});

it("says what another computer hasn't heard of", () => {
  const names = { machine: (id: string) => ({ h: "hetzner-1", m: "mac-mini" })[id] ?? id, title: ({ item }: Pick<SharedItem, "item">) => `title of ${item}` };
  const behind = ["access/h/m", "access/m/h", "machine/m", "setting/edits", "variable/1/a", "variable/1/b", "variable/2/a", "later/x"];
  const found = behindOf({ id: "h", behind, missing: 9 }, [], names)!;
  expect(found).toEqual({ links: 1, lines: ["What agents on mac-mini may do on hetzner-1", "What agents on hetzner-1 may do on mac-mini", "title of setting/edits", "mac-mini: its name, or whether it is in the group", "2 variables", "1 other change"] });
  expect([oldRulesWords(found), oldRulesWords({ links: 2, lines: [] }), oldRulesWords({ links: 0, lines: [] })]).toEqual(["Still uses the old permissions for 1 link", "Still uses the old permissions for 2 links", ""]);
  expect([behindOf({ id: "h", behind, missing: 0 }, [], names), behindOf({ id: "h", missing: 3 }, [], names), behindOf({ id: "h", behind: null, missing: null }, [], names)]).toEqual([null, null, null]);
});

it("shows a logo only for the two sites themselves", () => {
  const urls = ["https://github.com/acme/settings.git", "git@github.com:acme/settings.git", "ssh://git@gitlab.com/acme/x", "https://GitHub.com/acme/x", "https://github.com.example.com/x", "https://example.com/github.com/x", "git@example.com:github.com/x", "https://github.com@example.com/x", "/home/github.com/x", ""];
  expect(urls.map(codeHostOf)).toEqual(["github", "github", "gitlab", "github", ...Array.from({ length: 6 }, () => undefined)]);
});

it("says what more access would mean", () => {
  const could = (level: Parameters<typeof couldWords>[0]["level"], projects: { id: string; name: string }[] | null = null) => couldWords({ level, projects }, "hetzner-1", "This Mac");
  expect(could("full")).toBe("Agents on hetzner-1 could run commands on This Mac without asking you. That is as good as a login there.");
  expect(could("edit", [{ id: "a", name: "acme-api" }])).toBe("Agents on hetzner-1 could change files on This Mac without asking you, in these projects.");
  expect(could("ask")).toContain("You approve commands and file changes");
  expect(could("auto")).toContain("as good as a login");
});
