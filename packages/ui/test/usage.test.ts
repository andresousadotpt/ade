import { expect, test } from "vitest";
import type { Sum, Usage, Year } from "@ade/client";
import { addUp, addYears, axisOf, barLabel, bestFirst, COLORS, costWords, countWords, gapWords, giveColors, levelOf, mainCurrency, metricsOf, moneyWords, NONE, squaresOf, storyOf, timeWords, valueOf, yearsSince } from "../src/usage-words.ts";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const sum = (more: Partial<Sum>): Sum => ({ ...NONE, sessions: 1, turns: 1, ms: 1_000, ...more });
const dollars = (amount: number) => [{ currency: "USD", amount }];
/** A server with one bar for each of these, and one agent. */
function usage(agent: string, name: string, bars: [at: number, sum: Sum][], more: Partial<Usage> = {}): Usage {
  const total = bars.reduce((all, [, one]) => ({ ...all, sessions: all.sessions + 1, turns: all.turns + 1, ms: all.ms + one.ms }), { ...NONE });
  return { since: 1, total, bars: bars.map(([at, one]) => ({ at, total: one, agents: [{ agent, ...one }] })), agents: [{ id: agent, name, gaps: { tokens: 0, cost: 0 }, ...total }], projects: [], sessions: [], models: [], ...more };
}

test("the same agent on two servers is one, and a gap is not a zero", () => {
  const a = usage("claude", "Claude", [[0, sum({ costs: dollars(2), input: 5 })]], { since: 9, total: sum({ costs: dollars(2), input: 5 }) });
  const b = usage("mine", "Claude", [[0, sum({ ms: 3_000 })]], { since: 4, total: sum({ ms: 3_000 }) });
  const all = addUp([a, b]);
  expect(all.agents.map(({ name, turns }) => [name, turns])).toEqual([["Claude", 2]]);
  const both = sum({ sessions: 2, turns: 2, ms: 4_000, costs: dollars(2), input: 5 });
  expect(all.bars).toEqual([{ at: 0, total: both, agents: [{ name: "Claude", ...both }] }]);
  expect(all.total).toMatchObject({ input: 5, output: null, costs: dollars(2) });
  expect(all.since).toBe(4);
  // Adding up changes no answer.
  expect(a.total.costs).toEqual(dollars(2));
});

test("an agent that one server forgot has the name from another one", () => {
  const all = addUp([usage("codex", "codex", [[DAY, sum({})]]), usage("codex", "Codex", [[DAY, sum({})]])]);
  expect(all.agents.map(({ name, turns }) => [name, turns])).toEqual([["Codex", 2]]);
  expect(all.bars[0]!.agents).toHaveLength(1);
  expect(addUp([usage("codex", "codex", [])]).agents[0]!.name).toBe("codex");
});

test("a server that is away adds only the bars that still count", () => {
  const all = addUp([usage("a", "A", [[DAY, sum({})], [2 * DAY, sum({})]]), usage("b", "B", [[0, sum({})], [DAY, sum({})]])]);
  expect(all.bars.map(({ at, agents }) => [at, agents.map(({ name }) => name)])).toEqual([[DAY, ["A", "B"]], [2 * DAY, ["A"]]]);
  expect(addUp([])).toMatchObject({ bars: [], since: null, total: NONE });
});

test("currencies are never added up", () => {
  const all = addUp([usage("a", "A", [], { total: sum({ costs: dollars(3) }) }), usage("b", "B", [], { total: sum({ costs: [{ currency: "credits", amount: 12 }] }) })]);
  expect(costWords(all.total)).toBe("$3 and 12 credits");
  expect(mainCurrency(all.total)).toBe("credits");
  expect(valueOf(sum({ costs: dollars(3) }), "cost", "credits")).toBe(null);
  expect(costWords(sum({}))).toBe("Not reported");
});

test("numbers in words", () => {
  expect([0.004, 0.5, 12, 99.999, 197.4].map((amount) => moneyWords(amount, "USD"))).toEqual(["under $0.01", "$0.50", "$12", "$100.00", "$197"]);
  expect(moneyWords(3, "cre\u202edits")).not.toContain("\u202e");
  expect([0, 30_000, 59 * 60_000, HOUR, 46.2 * HOUR].map(timeWords)).toEqual(["0 min", "under 1 min", "59 min", "1 h", "46 h 12 min"]);
  expect([null, 0, 950, 350_412, 31_420_000].map(countWords)).toEqual(["Not reported", "0", "950", "350,412", "31.4 million"]);
});

test("only what is reported can be chosen, and the rest is said", () => {
  expect(metricsOf(addUp([usage("a", "A", [[0, sum({})]])]))).toEqual(["time"]);
  expect(metricsOf(addUp([usage("a", "A", [], { total: sum({ tokens: 1, costs: dollars(1) }) })]))).toEqual(["cost", "tokens", "time"]);
  const agent = (name: string, turns: number, tokens: number, cost: number) => ({ ...sum({ turns }), name, gaps: { tokens, cost } });
  expect(gapWords([agent("A", 9, 0, 0), agent("B", 9, 0, 9), agent("C", 9, 9, 9), agent("D", 9, 1, 0)])).toEqual(["B reports no cost.", "C reports no cost and no tokens.", "D reported no tokens for 1 of 9 turns."]);
});

test("an axis has even steps, and the highest bar fills it", () => {
  expect(axisOf(10.4, "cost")).toEqual({ top: 10.4, ticks: [0, 5, 10] });
  expect(axisOf(10, "cost")).toEqual({ top: 10, ticks: [0, 5, 10] });
  expect(axisOf(9.8, "cost").ticks).toEqual([0, 2.5, 5, 7.5]);
  expect(axisOf(101, "tokens").ticks).toEqual([0, 50, 100]);
  expect(axisOf(5, "tokens").ticks).toEqual([0, 2, 4]);
  expect(axisOf(50 * 60_000, "time").ticks).toEqual([0, 15, 30, 45].map((minutes) => minutes * 60_000));
  expect(axisOf(7 * HOUR, "time").ticks).toEqual([0, 2 * HOUR, 4 * HOUR, 6 * HOUR]);
  for (const metric of ["cost", "tokens", "time"] as const) for (let most = 0.001; most < 1e10; most *= 1.37) expect(axisOf(most, metric).ticks.length, `${metric} ${most}`).toBeLessThanOrEqual(6);
  for (const metric of ["cost", "tokens", "time"] as const) for (const most of [0, 0.003, 1, 7_777, 1e9]) expect(axisOf(most, metric).top).toBeGreaterThanOrEqual(most);
});

test("the last label is today, and no other one is close to it", () => {
  const labels = (count: number) => Array.from({ length: count }, (_, i) => barLabel(Array.from({ length: count }, (_, at) => ({ at: at * DAY })), i)).filter(Boolean);
  expect(labels(7)).toHaveLength(7);
  expect(labels(30)).toHaveLength(5);
  expect(labels(90)).toHaveLength(7);
  expect(labels(24).at(-1)).toBe("Now");
});

test("an agent keeps its colour", () => {
  const first = giveColors([], ["Claude", "Codex"]);
  expect(giveColors(first, ["New", "Codex"])).toEqual(["Claude", "Codex", "New"]);
  expect(giveColors([], Array.from({ length: 12 }, (_, i) => `${i}`))).toHaveLength(COLORS.length);
});

test("the biggest stands first, and what is not reported last", () => {
  const parts = [sum({ ms: 1 }), sum({ ms: 2, costs: dollars(0.1) }), sum({ ms: 3 })];
  expect(bestFirst(parts, "cost", "USD").map(({ ms }) => ms)).toEqual([2, 3, 1]);
});

const year = (more: Partial<Year>): Year => ({ since: 0, days: Array(365).fill(0), hours: Array(24).fill(0), months: Array(12).fill(0), sessions: 0, ms: 0, helpers: 0, agents: [], projects: [], ...more });
const at = (length: number, values: Record<number, number>): number[] => Array.from({ length }, (_, i) => values[i] ?? 0);

test("years of several servers add up", () => {
  const all = addYears([
    { server: "hetzner-1", year: year({ sessions: 3, days: at(365, { 0: 3 }), agents: [{ id: "a", name: "A", sessions: 3 }], projects: [{ id: "x", name: "acme-api", sessions: 3 }] }) },
    { server: "mac-mini", year: year({ sessions: 4, days: at(365, { 0: 1, 9: 3 }), agents: [{ id: "b", name: "B", sessions: 4 }], projects: [{ id: "y", name: "acme-api", sessions: 4 }] }) },
    { server: "homelab", year: year({}) },
  ]);
  expect([all.sessions, all.days[0], all.days[9]]).toEqual([7, 4, 3]);
  expect(all.projects).toEqual([{ id: "acme-api", name: "acme-api", sessions: 7 }]);
  expect(all.servers.map(({ name }) => name)).toEqual(["mac-mini", "hetzner-1"]);
});

test("the story of a year", () => {
  const now = new Date(2026, 11, 31, 12).getTime();
  // 1 January 2026 is a Thursday, and 13 October is day 285 from zero.
  const days = Array(365).fill(1);
  days.fill(0, 212, 228);
  days[285] = 11;
  const all = addYears([{ server: "a", year: year({ sessions: 359, days, hours: at(24, { 15: 9 }), months: at(12, { 9: 41 }), ms: HOUR, helpers: 2 }) }]);
  const story = storyOf(all, 2026, now);
  expect(story.title).toBe("359 sessions on 349 days");
  expect(story.about).toBe("October was your busiest month. In August you took 16 days off. Agents worked for 1 h.");
  expect(story.facts).toEqual([["Busiest day", "Tuesday 13 October, 11 sessions"], ["Busiest hour", "15:00 to 16:00"], ["Started by another agent", "2 sessions"]]);
  const squares = squaresOf(all, 2026, now);
  expect(squares[0]).toMatchObject({ row: 3, column: 0 });
  expect(squares[4]).toMatchObject({ row: 0, column: 1 });
});

test("days that nobody counted are not empty days", () => {
  const since = new Date(2026, 5, 10, 9).getTime();
  const now = new Date(2026, 6, 1, 12).getTime();
  const all = addYears([{ server: "a", year: year({ since, sessions: 1, days: at(365, { 160: 1 }), months: at(12, { 5: 1 }) }) }]);
  const known = squaresOf(all, 2026, now).filter(({ unknown }) => !unknown);
  expect([known[0]!.day, known.at(-1)!.day]).toEqual([160, 181]);
  // June and July are not whole, so nobody can say how many days were free.
  expect(storyOf(all, 2026, now).about).toBe("June was your busiest month.");
  expect(yearsSince(new Date(2024, 3, 1).getTime(), now)).toEqual([2026, 2025, 2024]);
  expect(yearsSince(null, now)).toEqual([]);
});

test("the shades of the days", () => {
  expect([0, 1, 2, 3, 4, 5, 6, 99].map(levelOf)).toEqual([0, 1, 2, 2, 3, 3, 4, 4]);
});
