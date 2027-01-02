import type { FromNews, Run, Scheduled, Session } from "@ade/client";
import { describe, expect, it } from "vitest";
import { aboutRun, foldRuns, headWords, markOf, momentWords, needsYou, nextWords, pausesWords, sampleOf, shortTimes, spanWords, timesWords, weekWords } from "../src/schedule-words.ts";
import { movedSchedule, staysWords } from "../src/cut-off-words.ts";
import { groupSessions, needsUser, statusOf } from "../src/session-list.ts";

const NOW = new Date(2027, 0, 6, 13, 0).getTime(); // A Wednesday
const at = (day: number, hour: number, minute = 0) => new Date(2027, 0, day, hour, minute).getTime();
const run = (more: Partial<Run>): Run => ({ id: 1, planned: at(6, 12), byHand: false, state: "news", ms: 180_000, session: "s", note: "2 tests started failing", count: 0, wanted: null, ...more });
const one = (more: Partial<Scheduled>): Scheduled => ({
  id: "a", agent: "codex", name: "New failures on main", when: { kind: "hours", every: 2, minute: 0 }, zone: "UTC", missed: "skip", commands: [], minutes: 30, dayRuns: 24, dayMinutes: 60, ends: null,
  paused: null, next: at(6, 14), last: null, working: false, week: { runs: 0, quiet: 0, ms: 0 }, setup: {} as Scheduled["setup"], ...more,
});

describe("the times of a schedule", () => {
  it("should be short in the list", () => {
    const days = (...days: number[]) => shortTimes({ kind: "days", days, at: "07:00" });
    expect([days(0, 1, 2, 3, 4), days(6, 5, 4, 3, 2, 1, 0), days(0), days(2, 0)]).toEqual(["weekdays", "daily", "Mondays", "Mon, Wed"]);
    expect([1, 2].map((every) => shortTimes({ kind: "hours", every, minute: 0 }))).toEqual(["every hour", "every 2 hours"]);
  });
  it("should say the zone only when it is another one", () => {
    const when = { kind: "days", days: [0, 1, 2, 3, 4], at: "07:00" } as const;
    expect(timesWords({ ...when, days: [...when.days] }, "UTC", "UTC")).toBe("Weekdays at 07:00");
    expect(timesWords({ ...when, days: [...when.days] }, "Asia/Tokyo", "UTC")).toBe("Weekdays at 07:00 (Asia/Tokyo)");
    expect(timesWords({ kind: "hours", every: 2, minute: 15 }, "UTC", "UTC")).toBe("Every 2 hours, 15 minutes past the hour");
  });
  it("should say when it is next", () => {
    expect(headWords(one({}), "UTC", NOW)).toBe("Every 2 hours, next at 14:00");
    expect(headWords(one({ next: at(7, 2) }), "UTC", NOW)).toBe("Every 2 hours, next tomorrow at 02:00");
    expect(headWords(one({ next: at(11, 7) }), "UTC", NOW)).toBe("Every 2 hours, next on Mon 11 Jan at 07:00");
    expect(headWords(one({ next: null }), "UTC", NOW)).toBe("Every 2 hours");
    expect([nextWords(at(6, 14), NOW), nextWords(at(7, 7), NOW), momentWords(at(5, 22), NOW), momentWords(at(1, 9, 5), NOW)]).toEqual(["14:00", "Tomorrow 07:00", "Yesterday 22:00", "Fri 1 Jan 09:05"]);
  });
});

describe("a schedule that an event starts", () => {
  const news: FromNews = { kind: "news", account: "a", project: "acme/storefront", what: ["check", "issue"], everyone: false };
  it("should say what starts it", () => {
    expect(shortTimes(news)).toBe("new issues and failed checks");
    expect(shortTimes({ ...news, what: ["issue", "change", "comment", "check"] }, "gitlab")).toBe("new issues, new merge requests, new comments and failed checks");
    expect([shortTimes({ ...news, what: ["change"] }, "github"), shortTimes({ ...news, what: ["change"] })]).toEqual(["new pull requests", "new pull or merge requests"]);
    expect(headWords(one({ when: news, next: null, zone: "Asia/Tokyo" }), "UTC", NOW)).toBe("On new issues and failed checks in acme/storefront");
    expect(headWords(one({ when: { ...news, project: "a\u202eb" }, next: null }), "UTC", NOW)).not.toContain("\u202e");
    expect([shortTimes({ kind: "request" }), timesWords({ kind: "request" }, "UTC", "UTC")]).toEqual(["on a request", "On a request to its server"]);
  });
  it("should not pause because it asks", () => {
    expect([pausesWords(news), pausesWords(one({}).when)]).toEqual(["It pauses by itself after 3 runs in a row that failed.", "It pauses by itself after 3 runs in a row that failed or needed you."]);
  });
  it("should name the event, and say what was refused and how often", () => {
    const about = "Issue acme/storefront#94, by mira-k";
    expect(aboutRun(run({ about }))).toBe(`${about}. 2 tests started failing. Took 3 min`);
    expect(aboutRun(run({ state: "refused", note: "Its key was wrong", about: null, ms: null, count: 1 }))).toBe("Refused. Its key was wrong");
    expect(aboutRun(run({ state: "refused", note: "Its key was wrong", ms: null, count: 1_200 }))).toBe("Refused. Its key was wrong. 1,200 times");
    expect(aboutRun(run({ about: "a\u202eb" }))).not.toContain("\u202e");
  });
  it("should make an example with all that the task needs", () => {
    expect(sampleOf("Say hello")).toBe("{}");
    expect(JSON.parse(sampleOf("Look at {{ branch }} and {{pull_request.head.ref}}, {{pull_request.number}}, {{not a name}}"))).toEqual({ branch: "value", pull_request: { head: { ref: "value" }, number: "value" } });
    expect(sampleOf("{{a'b}} {{$(id)}} {{__proto__.x}}")).toBe('{"__proto__":{"x":"value"}}');
  });
  it("should stay where its account is, and lose its rights with a computer that is lost", () => {
    expect(staysWords({ when: news })).toContain("with an account of its own computer");
    expect([staysWords({ when: { kind: "request" } }), staysWords(one({}))]).toEqual([undefined, undefined]);
    const lost = movedSchedule(one({ when: { kind: "request" }, setup: { text: "Look", permission: "edits", apps: null } as Scheduled["setup"] }), true);
    expect(lost).toMatchObject({ when: { kind: "request" }, commands: [], setup: { permission: "ask", apps: [] } });
  });
});

describe("the state of a schedule", () => {
  it("should be that of its last run, unless it works or is paused", () => {
    expect(markOf(one({}), undefined).words).toBe("Not run yet");
    expect(markOf(one({ last: run({}) }), undefined).words).toBe("Has news");
    expect(markOf(one({ last: run({}), working: true }), undefined).words).toBe("Running");
    expect(markOf(one({ last: run({ state: "failed" }), paused: "failures" }), undefined)).toMatchObject({ words: "Paused after 3 bad runs", tone: "" });
    expect(markOf(one({ paused: "ended" }), undefined).words).toBe("Ended");
  });
  it("should need the user until they wrote in the session", () => {
    const waits = one({ last: run({ state: "needs_you" }) });
    expect([needsYou(waits, true), needsYou(waits, undefined), needsYou(waits, false)]).toEqual([true, true, false]);
    expect(markOf(waits, true).words).toBe("Needs you");
    expect(markOf(waits, false).words).toBe("You looked after it");
    expect(needsYou({ ...waits, working: true }, true)).toBe(false);
  });
});

describe("the history of a schedule", () => {
  const quiet = (id: number, hour: number) => run({ id, planned: at(6, hour), state: "nothing_new", note: "" });
  it("should have one line for what found nothing several times in a row", () => {
    const lines = foldRuns([quiet(6, 12), run({ id: 5, planned: at(6, 10) }), quiet(4, 8), quiet(3, 6), quiet(2, 4), run({ id: 1, state: "skipped" })]);
    expect(lines.map(({ runs }) => runs.length)).toEqual([1, 1, 3, 1]);
    expect(spanWords(lines[2]!, NOW)).toBe("Today 04:00 to 08:00");
    expect(spanWords({ runs: [quiet(2, 2), { ...quiet(1, 0), planned: at(5, 22) }] }, NOW)).toBe("Yesterday 22:00 to Today 02:00");
    expect(spanWords(lines[0]!, NOW)).toBe("Today 12:00");
  });
  it("should say what a run found and how long it took", () => {
    expect(aboutRun(run({}))).toBe("2 tests started failing. Took 3 min");
    expect(aboutRun(run({ state: "nothing_new", note: "", ms: 20_000, byHand: true }))).toBe("Nothing new. Took under 1 min. You started it");
    expect(aboutRun(run({ state: "skipped", note: "The last run was still working.", ms: null }))).toBe("The last run was still working");
    expect(aboutRun(run({ note: "a\u202eb", ms: null }))).not.toContain("\u202e");
  });
  it("should count the week", () => {
    expect(weekWords(one({}))).toBe("");
    expect(weekWords(one({ week: { runs: 42, quiet: 40, ms: 360_000 } }))).toBe("42 runs in the last 7 days. 40 of them found nothing new. They worked for 6 min in total.");
    expect(weekWords(one({ week: { runs: 1, quiet: 1, ms: 10 } }))).toBe("1 run in the last 7 days. It found nothing new. It worked for under 1 min.");
    expect(weekWords(one({ week: { runs: 2, quiet: 2, ms: 120_000 } }))).toContain("All of them found nothing new.");
  });
});

describe("a session of a schedule", () => {
  const session = (waits: boolean, more: Partial<Session> = {}) => ({ id: "s", status: "done", settled: false, statusAt: NOW, schedule: { id: "a", name: "A", over: true, waits }, ...more }) as Session;
  it("should stand under Needs you while it waits", () => {
    expect([needsUser(session(true)), needsUser(session(false)), needsUser(session(true, { status: "running" }))]).toEqual([true, false, false]);
    expect(statusOf(session(true), NOW).words).toContain("Needs you");
    const groups = groupSessions([session(true)]);
    expect(groups.needs_you).toHaveLength(1);
    expect(groupSessions([session(true, { settled: true })]).settled).toHaveLength(1);
  });
});
