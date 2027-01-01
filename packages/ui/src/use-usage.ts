import type { Server, Usage, Year } from "@ade/client";
import { useEffect, useMemo, useRef, useState } from "react";
import { client } from "./core.ts";
import { shown, words } from "./page.tsx";
import { serverName, span } from "./server-words.ts";

// Reads the usage of all servers. Each one counts for itself, in its own database. See docs/usage.md.

/** Whose days count. */
export const HERE = Intl.DateTimeFormat().resolvedOptions().timeZone;
export type Period = 1 | 7 | 30 | 90;
/** Of one server. `value` is the last one that it gave, and `at` when that was. `problem`: why there is no newer one. */
export type Answer<T> = { value?: T; at?: number; problem?: string };

/** The page can go away and come back, and then it shows at once what was known. */
let kept: ReadonlyMap<string, Answer<unknown>> = new Map();

function useAnswers<T>(servers: readonly Server[], what: string, read: (key: string) => Promise<T>): ReadonlyMap<string, Answer<T>> {
  const [, draw] = useState(0);
  const latest = useRef(read);
  latest.current = read;
  const ready = JSON.stringify(servers.filter(({ state }) => state === "ready").map(({ key }) => key));
  useEffect(() => {
    let on = true;
    const load = async (key: string) => {
      const next = await latest.current(key).then((value): Answer<unknown> => ({ value, at: Date.now() }), (error: unknown) => ({ problem: words(error) }));
      if (!on) return;
      // One that is away keeps its last answer.
      kept = new Map(kept).set(`${what} ${key}`, { ...("problem" in next ? (kept.get(`${what} ${key}`) ?? {}) : {}), ...next });
      draw((count) => count + 1);
    };
    const readAll = () => void (JSON.parse(ready) as string[]).forEach((key) => void load(key));
    if (what !== "") readAll();
    const timer = what === "" ? undefined : setInterval(readAll, 60_000);
    return () => {
      on = false;
      clearInterval(timer);
    };
  }, [what, ready]);
  const now = kept;
  return useMemo(() => new Map(servers.map(({ key }) => [key, (now.get(`${what} ${key}`) ?? {}) as Answer<T>])), [servers, what, now]);
}

export const useUsage = (servers: readonly Server[], days: Period): ReadonlyMap<string, Answer<Usage>> => useAnswers(servers, `days ${days}`, (key) => client.at(key).usage(HERE, days));
/** Without a year, this reads nothing. */
export const useYear = (servers: readonly Server[], year: number | undefined): ReadonlyMap<string, Answer<Year>> => useAnswers(servers, year === undefined ? "" : `year ${year}`, (key) => client.at(key).usageOfYear(HERE, year!));

/** What the numbers don't have, because a server gave no answer. */
export function awayNotes(servers: readonly Server[], answers: ReadonlyMap<string, Answer<unknown>>, now: number): string[] {
  return servers.flatMap((server) => {
    const { value, at, problem } = answers.get(server.key) ?? {};
    const away = server.state !== "ready" && server.state !== "connecting";
    if (!away && problem === undefined) return [];
    const why = away ? `${serverName(server)} can't be reached` : `${serverName(server)} gave no answer (${shown(problem!)})`;
    return [value === undefined ? `${why}, so its numbers are missing.` : `${why}. Its numbers are from ${span(at!, now)} ago.`];
  });
}
