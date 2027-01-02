// The times that a session can be snoozed until. docs/sessions.md is the contract.

const at = (now: number, days: number, hour: number): number => {
  const date = new Date(now);
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() + days, hour).getTime();
};
const HOUR = 60 * 60_000;
export const LONGEST = 366 * 24 * HOUR;

export type Later = { id: "hour" | "evening" | "tomorrow" | "week"; name: string; until: number };

/** In the time zone of this computer. Without those that make no sense now. */
export function laters(now: number): Later[] {
  const weekday = new Date(now).getDay();
  const evening = at(now, 0, 18);
  const tomorrow = at(now, 1, 9);
  const week = at(now, (8 - weekday) % 7 || 7, 9);
  return [
    { id: "hour", name: "One hour", until: now + HOUR },
    ...(evening - now > HOUR ? [{ id: "evening" as const, name: "This evening", until: evening }] : []),
    { id: "tomorrow", name: "Tomorrow morning", until: tomorrow },
    ...(week !== tomorrow ? [{ id: "week" as const, name: "Next week", until: week }] : []),
  ];
}

const two = (number: number) => String(number).padStart(2, "0");
/** What a field for a time takes: "2027-01-04T09:00". */
export function fieldTime(time: number): string {
  const date = new Date(time);
  return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}T${two(date.getHours())}:${two(date.getMinutes())}`;
}

/** The time in the field, or why it can't be one. */
export function ownTime(text: string, now: number): { until: number } | { problem: string } {
  const until = new Date(text).getTime();
  if (Number.isNaN(until)) return { problem: "Choose a day and a time" };
  if (until <= now) return { problem: "This time is over" };
  return until - now > LONGEST ? { problem: "At most one year" } : { until };
}
