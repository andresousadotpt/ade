import type { CodeHostKind, FromNews, NewsKind, Run, RunState, Scheduled, Setup, StartsWhen, Times } from "@ade/client";
import { showHidden } from "./hidden-characters.ts";
import type { IconName } from "./icons.tsx";

// What the page Schedules says. docs/schedules.md is the contract.

const shown = (text: string) => showHidden(text).text;
const MINUTE = 60_000;
export const DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"] as const;
/** What a schedule can have, and the server has the same limits. */
export const LIMITS = { minutes: 240, dayRuns: 96, dayMinutes: 1_440 } as const;
export const EVERY = [1, 2, 3, 4, 6, 8, 12] as const;

export const many = (count: number, one: string): string => `${count.toLocaleString("en")} ${one}${count === 1 ? "" : "s"}`;

const time = (at: number) => new Date(at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
/** Days between two moments on the calendar of this computer. */
function daysApart(at: number, now: number): number {
  const midnight = (moment: number) => new Date(moment).setHours(0, 0, 0, 0);
  return Math.round((midnight(at) - midnight(now)) / (1_440 * MINUTE));
}
const date = (at: number, now: number) => new Date(at).toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short", ...(Math.abs(at - now) > 300 * 1_440 * MINUTE ? { year: "numeric" } : {}) }).replace(",", "");
const dayWords = (at: number, now: number): string => ({ [-1]: "Yesterday", 0: "Today", 1: "Tomorrow" })[daysApart(at, now)] ?? date(at, now);

/** "Today 14:00", "Tomorrow 07:00" or "Mon 4 Jan 07:00", on the clock of this computer. */
export const momentWords = (at: number, now: number): string => `${dayWords(at, now)} ${time(at)}`;
/** The same for a time that comes. Without a day, it is today. */
export const nextWords = (at: number, now: number): string => (daysApart(at, now) === 0 ? time(at) : momentWords(at, now));
/** `asks`: each use of a tool waits for a yes, whatever the page of the app says. */
export const appsWords = ({ apps }: Setup, asks = false): string => asks ? (apps?.length === 0 ? "No apps" : `${apps === null ? "All apps of the project" : `${many(apps.length, "app")} of the setup`}, and each use of a tool asks first`) : (apps === null ? "All apps of the project, as the page of each app says" : apps.length === 0 ? "No apps" : `${many(apps.length, "app")} of the setup, as the page of each app says`);
export const endWords = (at: number | null): string => (at === null ? "Never" : new Date(at).toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric" }));

/** Something starts it that happens, and no time. */
export const isEvent = (when: StartsWhen): when is Exclude<StartsWhen, Times> => when.kind === "news" || when.kind === "request";
export const NEWS: readonly NewsKind[] = ["issue", "change", "comment", "check"];
/** `host`: where it is, when that is known. */
export const newsName = (what: NewsKind, host?: CodeHostKind): string => ({ issue: "new issues", change: host === "gitlab" ? "new merge requests" : host ? "new pull requests" : "new pull or merge requests", comment: "new comments", check: "failed checks" })[what];
function newsWords({ what }: FromNews, host?: CodeHostKind): string {
  const names = NEWS.filter((one) => what.includes(one)).map((one) => newsName(one, host));
  return names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;
}
/** What a request has to bring for this task: a value for each name in double braces, such as {{head.ref}}. */
export function sampleOf(task: string): string {
  const sample: Record<string, unknown> = Object.create(null);
  for (const [, name] of task.matchAll(/\{\{\s*([\w.-]{1,100})\s*\}\}/g)) {
    const path = name!.split(".");
    const last = path.pop()!;
    let at = sample;
    for (const one of path) at = (typeof at[one] === "object" ? at[one] : (at[one] = Object.create(null))) as Record<string, unknown>;
    at[last] ??= "value";
  }
  return JSON.stringify(sample);
}

const WEEK = "0,1,2,3,4";
/** Another server can say a day that no week has. */
const sorted = (days: readonly number[]) => [...new Set(days)].filter((day) => DAYS[day] !== undefined).sort((a, b) => a - b);
/** In the list: "weekdays", "daily", "Mondays", "every 2 hours". */
export function shortTimes(when: StartsWhen, host?: CodeHostKind): string {
  if (when.kind === "news") return newsWords(when, host);
  if (when.kind === "request") return "on a request";
  if (when.kind === "hours") return when.every === 1 ? "every hour" : `every ${when.every} hours`;
  const days = sorted(when.days);
  if (days.length === 7) return "daily";
  if (days.join() === WEEK) return "weekdays";
  return days.length === 1 ? `${DAYS[days[0]!]}s` : days.map((day) => DAYS[day]!.slice(0, 3)).join(", ");
}
/** The whole of it. `zone` counts when it is another one than here. */
export function timesWords(when: StartsWhen, zone: string, here: string, host?: CodeHostKind): string {
  if (when.kind === "news") return `On ${newsWords(when, host)} in ${shown(when.project)}`;
  if (when.kind === "request") return "On a request to its server";
  const there = zone === here ? "" : ` (${shown(zone)})`;
  if (when.kind === "hours") {
    const minute = when.minute === 0 ? "" : `, ${many(when.minute, "minute")} past the hour`;
    return `${when.every === 1 ? "Every hour" : `Every ${when.every} hours`}${minute}${there}`;
  }
  const days = sorted(when.days);
  const names = days.length === 7 ? "Every day" : days.join() === WEEK ? "Weekdays" : days.length === 1 ? `${DAYS[days[0]!]}s` : days.map((day) => DAYS[day]!.slice(0, 3)).join(", ");
  return `${names} at ${shown(when.at)}${there}`;
}
export function headWords(one: Scheduled, here: string, now: number, host?: CodeHostKind): string {
  const times = timesWords(one.when, one.zone, here, host);
  if (one.next === null) return times;
  const apart = daysApart(one.next, now);
  return `${times}, next ${apart === 0 ? "at" : apart === 1 ? "tomorrow at" : `on ${date(one.next, now)} at`} ${time(one.next)}`;
}

export type Mark = { words: string; icon: IconName; tone: "" | "running" | "needs_you" | "error" };
export const RESULTS: Record<RunState, Mark> = {
  working: { words: "Running", icon: "running", tone: "running" },
  nothing_new: { words: "Nothing new", icon: "check", tone: "" },
  news: { words: "Has news", icon: "bell", tone: "running" },
  needs_you: { words: "Needs you", icon: "alert", tone: "needs_you" },
  failed: { words: "Failed", icon: "alert", tone: "error" },
  skipped: { words: "Skipped", icon: "clock", tone: "" },
  missed: { words: "Missed", icon: "clock", tone: "" },
  refused: { words: "Refused", icon: "shield", tone: "" },
};
const PAUSED = { you: "Paused", failures: "Paused after 3 bad runs", ended: "Ended" } as const;

/** Whether the user still has to look after its last run. `waits`: what the session of that run says, when it is known. */
export const needsYou = ({ last, working }: Scheduled, waits: boolean | undefined): boolean => !working && last?.state === "needs_you" && waits !== false;
export function markOf(one: Scheduled, waits: boolean | undefined): Mark {
  if (one.working) return RESULTS.working;
  if (one.paused) return { words: PAUSED[one.paused], icon: "pause", tone: "" };
  if (one.last?.state === "needs_you" && waits === false) return { words: "You looked after it", icon: "check", tone: "" };
  return one.last ? RESULTS[one.last.state] : { words: "Not run yet", icon: "clock", tone: "" };
}

export const took = (ms: number): string => (ms < MINUTE ? "under 1 min" : `${Math.round(ms / MINUTE).toLocaleString("en")} min`);

/** One line of the history: a run, or several in a row that found nothing. The newest is first. */
export type Line = { runs: Run[] };
export function foldRuns(runs: readonly Run[]): Line[] {
  const lines: Line[] = [];
  for (const run of runs) {
    const last = lines.at(-1);
    if (run.state === "nothing_new" && last?.runs[0]!.state === "nothing_new") last.runs.push(run);
    else lines.push({ runs: [run] });
  }
  return lines;
}
/** "Today 04:00 to 08:00" */
export function spanWords({ runs }: Line, now: number): string {
  const [newest, oldest] = [runs[0]!.planned, runs.at(-1)!.planned];
  if (runs.length === 1) return momentWords(newest, now);
  return `${momentWords(oldest, now)} to ${daysApart(oldest, now) === daysApart(newest, now) ? time(newest) : momentWords(newest, now)}`;
}
export function aboutRun({ state, note, ms, byHand, about, count }: Run): string {
  const told = shown(note).replace(/[.\s]+$/, "");
  return [about && shown(about), state === "refused" ? `Refused. ${told || "ADE did not take it"}` : told || RESULTS[state].words, state === "refused" && count > 1 && `${count.toLocaleString("en")} times`, ms !== null && ms > 0 && `Took ${took(ms)}`, byHand && "You started it"].filter(Boolean).join(". ");
}
export function weekWords({ week: { runs, quiet, ms } }: Scheduled): string {
  if (runs === 0) return "";
  const calm = quiet === 0 ? "" : runs === 1 ? " It found nothing new." : ` ${quiet === runs ? "All" : quiet.toLocaleString("en")} of them found nothing new.`;
  return `${many(runs, "run")} in the last 7 days.${calm} ${runs === 1 ? "It" : "They"} worked for ${took(ms)}${runs === 1 ? "" : " in total"}.`;
}
export const limitWords = ({ minutes, dayRuns, dayMinutes }: Pick<Scheduled, "minutes" | "dayRuns" | "dayMinutes">): string =>
  `A run may take ${many(minutes, "minute")}. At most ${many(dayRuns, "run")} and ${many(dayMinutes, "minute")} of work in a day.`;
export const pausesWords = (when: StartsWhen): string => `It pauses by itself after 3 runs in a row that failed${isEvent(when) ? "" : " or needed you"}.`;
