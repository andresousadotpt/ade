import type { Run, Scheduled, Schedules, Server } from "@ade/client";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { client } from "./core.ts";
import { words } from "./page.tsx";

// Reads the schedules of all servers, and again when something changes. Each one lives on its own server.

export type At = { server: Server; one: Scheduled };
/** Of one server. `problem`: why it could not be read. An older server has no schedules. */
export type Answer = Partial<Schedules> & { /** On the clock of this computer. */ at: number; problem?: string };

/** The page can go away and come back, and then it shows at once what was known. */
let kept: ReadonlyMap<string, Answer> = new Map();

export function useSchedules(servers: Server[]): { all: At[]; answers: ReadonlyMap<string, Answer>; loaded: boolean; load: (key: string) => Promise<void> } {
  const [answers, setAnswers] = useState(kept);
  const turns = useRef(new Map<string, number>());
  const load = useCallback(async (key: string) => {
    const turn = (turns.current.get(key) ?? 0) + 1;
    turns.current.set(key, turn);
    const next = await client.at(key).schedules().catch((error: unknown) => ({ problem: words(error) }));
    if (turns.current.get(key) !== turn) return;
    // One that is away keeps its last answer.
    kept = new Map(kept).set(key, { ...("problem" in next ? kept.get(key) : {}), at: Date.now(), ...next, ...("problem" in next ? {} : { problem: undefined }) } as Answer);
    setAnswers(kept);
  }, []);
  const ready = JSON.stringify(servers.filter(({ state }) => state === "ready").map(({ key }) => key));
  useEffect(() => {
    const keys = JSON.parse(ready) as string[];
    const readAll = () => keys.forEach((key) => void load(key));
    readAll();
    const stops = keys.map((key) => client.at(key).onShared(() => void load(key)));
    // A timer that stands still says nothing by itself.
    const timer = setInterval(readAll, 60_000);
    return () => {
      clearInterval(timer);
      stops.forEach((stop) => stop());
    };
  }, [ready, load]);
  const all = useMemo(() => servers.flatMap((server) => (answers.get(server.key)?.schedules ?? []).map((one) => ({ server, one }))), [servers, answers]);
  return { all, answers, loaded: servers.some(({ key }) => answers.has(key)), load };
}

/** The newest first. Undefined until they are here. `version`: something that changes when there is a new one. */
export function useRuns(server: string, id: string, version: unknown): { runs: Run[] | undefined; problem: string } {
  const [known, setKnown] = useState<{ of: string; runs: Run[] }>();
  const [problem, setProblem] = useState("");
  const of = `${server} ${id}`;
  useEffect(() => {
    let on = true;
    client.at(server).runsOf(id).then((runs) => {
      if (!on) return;
      setKnown({ of, runs });
      setProblem("");
    }, (error: unknown) => on && setProblem(words(error)));
    return () => void (on = false);
  }, [of, version]);
  return { runs: known?.of === of ? known.runs : undefined, problem };
}
