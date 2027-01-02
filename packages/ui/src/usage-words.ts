import type { Count, Sum, Usage, Year } from "@ade/client";
import { showHidden } from "./hidden-characters.ts";
import { many } from "./schedule-words.ts";

// Adds up what several servers say about usage, and says it in words. What nobody reported stays a gap. See docs/usage.md.

export type Metric = "cost" | "tokens" | "time";
/** By its name, so that the same agent on two servers is one. */
type Named = { name: string } & Sum;
export type All = {
  since: number | null;
  total: Sum;
  bars: { at: number; /** A session with two agents counts once here. */ total: Sum; agents: Named[] }[];
  agents: (Named & { gaps: { tokens: number; cost: number } })[];
  projects: Named[];
  sessions: (Named & { id: string; agent: string })[];
  models: ({ name: string | null; chosen: boolean } & Sum)[];
};

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
/** More sessions than this are only in the sums. */
const MAX_SESSIONS = 100;
export const NOT_REPORTED = "Not reported";

const both = (a: number | null, b: number | null): number | null => (a === null ? b : b === null ? a : a + b);
export const NONE: Sum = { sessions: 0, turns: 0, ms: 0, input: null, cached: null, output: null, tokens: null, costs: [] };
export function addSums(a: Sum, b: Sum): Sum {
  const costs = a.costs.map((cost) => ({ ...cost }));
  for (const { currency, amount } of b.costs) {
    const same = costs.find((cost) => cost.currency === currency);
    if (same) same.amount += amount;
    else costs.push({ currency, amount });
  }
  return {
    sessions: a.sessions + b.sessions, turns: a.turns + b.turns, ms: a.ms + b.ms, costs,
    input: both(a.input, b.input), cached: both(a.cached, b.cached), output: both(a.output, b.output), tokens: both(a.tokens, b.tokens),
  };
}

const earliest = (times: (number | null)[]): number | null => times.reduce((first, time) => (first === null || (time !== null && time < first) ? time : first), null);
/** One line for each key, in the order in which they come. */
function group<T extends Sum>(parts: T[], key: (part: T) => string, join: (a: T, b: T) => T = (a, b) => ({ ...a, ...addSums(a, b) })): T[] {
  const found = new Map<string, T>();
  for (const part of parts) {
    const before = found.get(key(part));
    found.set(key(part), before ? join(before, part) : part);
  }
  return [...found.values()];
}
const ofName = ({ name }: { name: string }) => name;

/** A server that doesn't have an agent any more knows only its id. Another one can know the name. */
function namesOf(lists: readonly (readonly { id: string; name: string }[])[]): (one: { id: string; name: string }) => string {
  const known = new Map(lists.flat().filter(({ id, name }) => id !== name).map(({ id, name }) => [id, name]));
  return ({ id, name }) => (id === name ? (known.get(id) ?? id) : name);
}

/** What several servers say, as if it were one. A server that is away can have older bars, and only those of the newest answer are shown. */
export function addUp(parts: readonly Usage[]): All {
  const nameOf = namesOf(parts.map(({ agents }) => agents));
  const named = parts.map((part) => {
    const names = new Map(part.agents.map((agent) => [agent.id, nameOf(agent)]));
    const name = (id: string) => names.get(id) ?? id;
    return { bars: part.bars.map(({ at, total, agents }) => ({ at, total, agents: agents.map(({ agent, ...sum }) => ({ ...sum, name: name(agent) })) })), sessions: part.sessions.map((one) => ({ ...one, name: one.title, agent: name(one.agent) })) };
  });
  const frame = named.map(({ bars }) => bars).reduce((newest, bars) => ((bars.at(-1)?.at ?? 0) > (newest.at(-1)?.at ?? -1) ? bars : newest), []);
  return {
    since: earliest(parts.map(({ since }) => since)),
    total: parts.reduce((sum, { total }) => addSums(sum, total), NONE),
    bars: frame.map(({ at }) => {
      const same = named.flatMap(({ bars }) => bars.find((bar) => bar.at === at) ?? []);
      return { at, total: same.reduce((sum, { total }) => addSums(sum, total), NONE), agents: group(same.flatMap(({ agents }) => agents), ofName) };
    }),
    agents: group(parts.flatMap(({ agents }) => agents.map((agent) => ({ ...agent, name: nameOf(agent) }))), ofName, (a, b) => ({ ...a, ...addSums(a, b), gaps: { tokens: a.gaps.tokens + b.gaps.tokens, cost: a.gaps.cost + b.gaps.cost } })),
    projects: group(parts.flatMap(({ projects }) => projects), ofName),
    sessions: named.flatMap(({ sessions }) => sessions),
    models: group(parts.flatMap(({ models }) => models), ({ name, chosen }) => JSON.stringify([name, chosen])),
  };
}

// Numbers

/** The currency with the most, which is the one that the chart can show. */
export const mainCurrency = ({ costs }: Pick<Sum, "costs">): string | undefined => costs.reduce<Sum["costs"][number] | undefined>((most, cost) => (most && most.amount >= cost.amount ? most : cost), undefined)?.currency;
/** What a bar or a line is worth. Null: not reported. */
export function valueOf(sum: Sum, metric: Metric, currency: string | undefined): number | null {
  if (metric === "time") return sum.ms;
  if (metric === "tokens") return sum.tokens;
  return sum.costs.find((cost) => cost.currency === currency)?.amount ?? null;
}
export const bestFirst = <T extends Sum>(parts: readonly T[], metric: Metric, currency: string | undefined): T[] =>
  [...parts].sort((a, b) => (valueOf(b, metric, currency) ?? -1) - (valueOf(a, metric, currency) ?? -1) || b.ms - a.ms);
export const topSessions = (all: All, metric: Metric, currency: string | undefined): All["sessions"] => bestFirst(all.sessions, metric, currency).slice(0, MAX_SESSIONS);

export function moneyWords(amount: number, currency: string, exact = false): string {
  // Less than a cent is not nothing.
  const least = amount > 0 && amount < 0.01 ? "under " : "";
  const digits = exact || amount < 100 ? (Number.isInteger(amount) && !exact ? 0 : 2) : 0;
  const value = least ? 0.01 : amount;
  const options = { minimumFractionDigits: digits, maximumFractionDigits: digits };
  if (/^[A-Z]{3}$/.test(currency)) return least + new Intl.NumberFormat("en", { style: "currency", currency, ...options }).format(value).replace(/\u00a0/g, " ");
  return `${least}${value.toLocaleString("en", options)} ${showHidden(currency).text}`;
}
export const costWords = ({ costs }: Sum): string => (costs.length === 0 ? NOT_REPORTED : costs.map(({ currency, amount }) => moneyWords(amount, currency)).join(" and "));
const long = new Intl.NumberFormat("en", { notation: "compact", compactDisplay: "long", maximumFractionDigits: 1 });
const short = new Intl.NumberFormat("en", { notation: "compact", maximumFractionDigits: 1 });
export const countWords = (count: number | null): string => (count === null ? NOT_REPORTED : count < 1e6 ? count.toLocaleString("en") : long.format(count));
export function timeWords(ms: number): string {
  if (ms < MINUTE) return ms <= 0 ? "0 min" : "under 1 min";
  const minutes = Math.round(ms / MINUTE);
  const hours = Math.floor(minutes / 60);
  return [hours > 0 && `${hours.toLocaleString("en")} h`, minutes % 60 > 0 && `${minutes % 60} min`].filter(Boolean).join(" ");
}
/** Without what came from the cache. Null when an agent only says a total. */
export const newTokens = ({ input, output }: Sum): number | null => both(input, output);
export function metricWords(value: number | null, metric: Metric, currency: string | undefined): string {
  if (value === null) return NOT_REPORTED;
  return metric === "time" ? timeWords(value) : metric === "tokens" ? countWords(value) : moneyWords(value, currency!);
}

/** What there is to choose: nobody can look at a chart of gaps. */
export const metricsOf = ({ total }: All): Metric[] => [...(total.costs.length > 0 ? ["cost" as const] : []), ...(total.tokens !== null ? ["tokens" as const] : []), "time"];
export const METRICS: Record<Metric, { name: string; title: string; about: string }> = {
  cost: { name: "Cost", title: "at API prices", about: "What the agents say that these tokens cost at list prices. Not your bill." },
  tokens: { name: "Tokens", title: "tokens", about: "New and cached ones together." },
  time: { name: "Time", title: "of work", about: "From your message to the end of the work, without the time in which it waited for you." },
};

/** What is missing in the sums, for each agent. */
export function gapWords(agents: All["agents"]): string[] {
  return agents.flatMap(({ name, turns, gaps }) => {
    const who = showHidden(name).text;
    if (gaps.cost === turns && gaps.tokens === turns) return [`${who} reports no cost and no tokens.`];
    const of = (count: number, what: string) => (count === 0 ? [] : count === turns ? [`${who} reports no ${what}.`] : [`${who} reported no ${what} for ${count} of ${many(turns, "turn")}.`]);
    return [...of(gaps.cost, "cost"), ...of(gaps.tokens, "tokens")];
  });
}

// The chart

export type Axis = { top: number; ticks: number[] };
const STEPS = [1, 2, 2.5, 5, 10];
const MINUTE_STEPS = [1, 2, 5, 10, 15, 30, 60];
/** Even steps from zero. The highest bar fills the height, or the second step when that is higher. */
export function axisOf(most: number, metric: Metric): Axis {
  const half = Math.max(most, metric === "time" ? 2 * MINUTE : metric === "tokens" ? 2 : 0.02) / 2;
  const nice = (wanted: number) => {
    const unit = 10 ** Math.floor(Math.log10(wanted));
    return STEPS.findLast((step) => step * unit <= wanted * 1.000_001 && (metric === "cost" || Number.isInteger(step * unit)))! * unit;
  };
  const step = metric !== "time" ? nice(half) : half <= HOUR ? MINUTE_STEPS.findLast((minutes) => minutes * MINUTE <= half)! * MINUTE : nice(half / HOUR) * HOUR;
  const top = half * 2;
  return { top, ticks: Array.from({ length: Math.floor((top / step) * 1.000_001) + 1 }, (_, i) => step * i) };
}
export function tickWords(value: number, metric: Metric, currency: string | undefined): string {
  if (metric === "time") return value === 0 ? "0" : timeWords(value);
  return metric === "tokens" ? short.format(value) : moneyWords(value, currency!);
}

const dayOf = (at: number, options: Intl.DateTimeFormatOptions) => new Date(at).toLocaleDateString("en-GB", options);
const clockOf = (at: number) => new Date(at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
const EACH: Record<number, number> = { 24: 6, 7: 1, 30: 7, 90: 14 };
/** The words under a bar, or nothing. The last one is now. */
export function barLabel(bars: readonly { at: number }[], index: number): string {
  const each = EACH[bars.length] ?? Math.ceil(bars.length / 6);
  if (index === bars.length - 1) return bars.length === 24 ? "Now" : "Today";
  // One just before the last would stand in its words.
  if (index % each !== 0 || (each > 1 && bars.length - 1 - index < each / 2)) return "";
  return bars.length === 24 ? clockOf(bars[index]!.at) : dayOf(bars[index]!.at, { day: "numeric", month: "short" });
}
export const barWords = (at: number, hours: boolean): string => (hours ? `${dayOf(at, { weekday: "long" })} ${clockOf(at)} to ${clockOf(at + HOUR)}` : dayOf(at, { weekday: "long", day: "numeric", month: "long" }));

/** Eight colours that also look different to people who see some colours badly, in this order on #141414. The ninth agent gets none. */
export const COLORS = ["#e76624", "#338ced", "#00a888", "#d28e05", "#e24d8b", "#0aac23", "#9887ef", "#eb6263"] as const;
export const NO_COLOR = "#858585";
/** An agent keeps its colour, whatever else is on screen. New ones get the next. */
export function giveColors(known: readonly string[], agents: readonly string[]): string[] {
  return [...known, ...new Set(agents.filter((name) => !known.includes(name)))].slice(0, COLORS.length);
}

// The year

export type WholeYear = Omit<Year, "agents" | "projects"> & { agents: Count[]; projects: Count[]; servers: Count[] };
const sumOf = (lists: number[][]): number[] => lists[0]?.map((_, i) => lists.reduce((sum, list) => sum + (list[i] ?? 0), 0)) ?? [];
function counted(lists: Count[][]): Count[] {
  const found = new Map<string, Count>();
  for (const { name, sessions } of lists.flat()) found.set(name, { id: name, name, sessions: (found.get(name)?.sessions ?? 0) + sessions });
  return [...found.values()].sort((a, b) => b.sessions - a.sessions || a.name.localeCompare(b.name));
}
export function addYears(parts: readonly { server: string; year: Year }[]): WholeYear {
  const nameOf = namesOf(parts.map(({ year }) => year.agents));
  const years = parts.map(({ year }) => ({ ...year, agents: year.agents.map((agent) => ({ ...agent, name: nameOf(agent) })) }));
  const sum = (of: (year: Year) => number) => years.reduce((all, year) => all + of(year), 0);
  return {
    since: earliest(years.map(({ since }) => since)),
    days: sumOf(years.map(({ days }) => days)), hours: sumOf(years.map(({ hours }) => hours)), months: sumOf(years.map(({ months }) => months)),
    sessions: sum((year) => year.sessions), ms: sum((year) => year.ms), helpers: sum((year) => year.helpers),
    agents: counted(years.map(({ agents }) => agents)), projects: counted(years.map(({ projects }) => projects)),
    servers: counted(parts.map(({ server, year }) => (year.sessions > 0 ? [{ id: server, name: server, sessions: year.sessions }] : []))),
  };
}

export const LEVELS = [{ from: 0, words: "None" }, { from: 1, words: "1" }, { from: 2, words: "2 to 3" }, { from: 4, words: "4 to 5" }, { from: 6, words: "6 or more" }] as const;
export const levelOf = (sessions: number): number => LEVELS.findLastIndex(({ from }) => sessions >= from);
export type Square = { day: number; /** From Monday. */ row: number; column: number; sessions: number; /** Before ADE counted, or still to come. */ unknown: boolean };
export function squaresOf({ days, since }: Pick<Year, "days" | "since">, year: number, now: number): Square[] {
  const offset = (new Date(year, 0, 1).getDay() + 6) % 7;
  return days.map((sessions, day) => {
    const start = new Date(year, 0, day + 1).getTime();
    const end = new Date(year, 0, day + 2).getTime();
    return { day, row: (day + offset) % 7, column: Math.floor((day + offset) / 7), sessions, unknown: since === null || end <= since || start > now };
  });
}
/** A leap year that begins on a Sunday has one more than the others. */
export const columnsOf = (squares: readonly Square[]): number => (squares.at(-1)?.column ?? 0) + 1;
/** Where each month starts. */
export const monthColumns = (year: number, squares: readonly Square[]): { words: string; column: number }[] =>
  Array.from({ length: 12 }, (_, month) => ({ words: new Date(year, month, 1).toLocaleDateString("en-GB", { month: "short" }).slice(0, 3), column: squares[Math.round((Date.UTC(year, month, 1) - Date.UTC(year, 0, 1)) / DAY)]?.column ?? 0 }));

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
/** So few free days are nothing to tell. */
const MANY_FREE = 8;
const mostAt = (list: readonly number[]): number | undefined => (Math.max(0, ...list) === 0 ? undefined : list.indexOf(Math.max(...list)));
export type Story = { title: string; about: string; facts: [name: string, value: string][] };
export function storyOf(all: WholeYear, year: number, now: number): Story {
  const squares = squaresOf(all, year, now);
  const active = squares.filter(({ sessions }) => sessions > 0).length;
  const month = mostAt(all.months);
  const free = MONTHS.map((_, index) => {
    const of = squares.filter(({ day }) => new Date(year, 0, day + 1).getMonth() === index);
    return of.some(({ unknown }) => unknown) ? 0 : of.filter(({ sessions }) => sessions === 0).length;
  });
  const quiet = mostAt(free);
  const day = mostAt(all.days);
  const hour = mostAt(all.hours);
  const two = (hours: number) => `${String(hours).padStart(2, "0")}:00`;
  const facts: Story["facts"] = [];
  if (day !== undefined) facts.push(["Busiest day", `${new Date(year, 0, day + 1).toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long" }).replace(",", "")}, ${many(all.days[day]!, "session")}`]);
  if (hour !== undefined) facts.push(["Busiest hour", `${two(hour)} to ${two(hour + 1)}`]);
  // Three facts stand above the three lists.
  facts.push(all.helpers > 0 ? ["Started by another agent", many(all.helpers, "session")] : ["Time", timeWords(all.ms)]);
  return {
    title: `${many(all.sessions, "session")} on ${many(active, "day")}`,
    about: [month !== undefined && `${MONTHS[month]} was your busiest month.`, quiet !== undefined && free[quiet]! >= MANY_FREE && `In ${MONTHS[quiet]} you took ${free[quiet]} days off.`, all.helpers > 0 && `Agents worked for ${timeWords(all.ms)}.`].filter(Boolean).join(" "),
    facts,
  };
}
/** The newest first. */
export function yearsSince(since: number | null, now: number): number[] {
  if (since === null) return [];
  const last = new Date(now).getFullYear();
  return Array.from({ length: Math.max(1, last - new Date(since).getFullYear() + 1) }, (_, back) => last - back).slice(0, 10);
}
