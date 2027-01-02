import type { Session } from "@ade/client";

// What a session says about a limit that ended its turn. docs/chat.md is the contract.

const DAY = 24 * 60 * 60_000;
const clock = (at: number) => new Date(at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });

/** "14:30", "Mon 14:30" in the next days, and then "12 Jan, 14:30", with the year when it is another one. */
export function untilWords(at: number, now: number): string {
  const date = new Date(at);
  if (date.toDateString() === new Date(now).toDateString()) return clock(at);
  if (at > now && at - now < 6 * DAY) return `${date.toLocaleDateString("en-GB", { weekday: "short" })} ${clock(at)}`;
  const year = date.getFullYear() === new Date(now).getFullYear() ? undefined : "numeric";
  return `${date.toLocaleDateString("en-GB", { day: "numeric", month: "short", year })}, ${clock(at)}`;
}

/** The line above the message box. `at`: the user can let it go on then. */
export function limitWords({ until, waits }: NonNullable<Session["limit"]>, now: number): { text: string; at?: string } {
  if (until === null) return { text: "The agent didn't say when the limit ends" };
  const at = untilWords(until, now);
  if (waits) return { text: until > now ? `Continues at ${at}` : "The limit is over. It continues soon" };
  return until > now ? { text: `The limit ends at ${at}`, at } : { text: `The limit ended at ${at}` };
}
