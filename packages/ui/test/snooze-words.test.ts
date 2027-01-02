import type { Session } from "@ade/client";
import { expect, test } from "vitest";
import { foldHelpers } from "../src/helper-words.ts";
import { newsOf } from "../src/news.ts";
import { canSnooze, groupSessions, nextWaiting, statusOf } from "../src/session-list.ts";
import { fieldTime, laters, ownTime } from "../src/snooze-words.ts";

/** In January 2027, where the 4th is a Monday. */
const at = (day: number, hour: number, minute = 0) => new Date(2027, 0, day, hour, minute).getTime();
const named = (now: number) => laters(now).map(({ id, until }) => [id, fieldTime(until).slice(8)]);
const session = (more: Partial<Session> = {}) => ({ id: "a", title: "", project: "", agent: "", branch: null, status: "done", statusAt: 5, waiting: null, settled: false, snoozed: null, live: true, ...more }) as Session;

test("offers only times that make sense now", () => {
  expect(named(at(4, 12))).toEqual([["hour", "04T13:00"], ["evening", "04T18:00"], ["tomorrow", "05T09:00"], ["week", "11T09:00"]]);
  expect(named(at(4, 17, 30)).map(([id]) => id)).toEqual(["hour", "tomorrow", "week"]);
  // Tomorrow is Monday
  expect(named(at(10, 12)).map(([id]) => id)).toEqual(["hour", "evening", "tomorrow"]);
  expect(named(at(9, 12)).at(-1)).toEqual(["week", "11T09:00"]);
});

test("takes an own time only when it can be one", () => {
  const now = at(4, 12);
  expect(ownTime("2027-01-04T12:30", now)).toEqual({ until: at(4, 12, 30) });
  expect(ownTime("", now)).toEqual({ problem: "Choose a day and a time" });
  expect(ownTime("2027-01-04T12:00", now)).toEqual({ problem: "This time is over" });
  expect(ownTime("2029-01-04T12:00", now)).toEqual({ problem: "At most one year" });
});

test("a snoozed session has its own group and needs nobody", () => {
  const now = at(4, 12);
  const later = session({ id: "b", snoozed: { until: at(5, 9), since: now }, status: "needs_you", waiting: "approval" });
  const first = session({ snoozed: { until: at(4, 18), since: now }, status: "running" });
  const groups = groupSessions([later, first, session({ id: "c", settled: true, snoozed: { until: at(4, 18), since: now } })]);
  expect(groups.snoozed.map(({ id }) => id)).toEqual(["a", "b"]);
  expect(groups.settled).toHaveLength(1);
  expect(nextWaiting([later, first], undefined)).toBeUndefined();
  expect([first, later].map((one) => statusOf(one, now).words)).toEqual(["Until 18:00", "Until Tue 09:00"]);
  expect([session(), session({ settled: true }), session({ asker: "b" }), session({ snoozed: undefined })].map(canSnooze)).toEqual([true, false, false, false]);
});

test("a helper that needs the user later brings it back", () => {
  const helper = (statusAt: number) => session({ id: "b", asker: "a", status: "needs_you", waiting: "approval", statusAt });
  const shown = (statusAt: number) => foldHelpers([session({ snoozed: { until: 100, since: 50 } }), helper(statusAt)], []).sessions[0]!;
  expect(shown(60)).toMatchObject({ snoozed: null, status: "needs_you" });
  expect(shown(40).snoozed).not.toBeNull();
});

test("is quiet until it is back", () => {
  const now = at(4, 12);
  const slept = (until: number, more: Partial<Session> = {}) => session({ snoozed: { until, since: 1 }, ...more });
  const later = at(5, 9);
  expect(newsOf(slept(later, { status: "running" }), slept(later), now)).toBeUndefined();
  expect(newsOf(slept(now), session(), now)).toBe("back");
  expect(newsOf(slept(now, { status: "running" }), session({ status: "running" }), now)).toBe("back");
  expect(newsOf(slept(later), session(), now)).toBeUndefined();
  const asks = { status: "needs_you", waiting: "question" } as const;
  expect(newsOf(slept(now, asks), session(asks), now)).toBe("question");
  expect(newsOf(slept(later, { status: "running" }), session(asks), now)).toBe("question");
});
