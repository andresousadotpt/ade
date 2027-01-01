import type { Server, ToolApp, ToolApps } from "@ade/client";
import { useCallback, useEffect, useRef, useState } from "react";
import { client } from "./core.ts";
import { words } from "./page.tsx";

// Reads the connected apps of all servers, and again when something changes.

export type ServerApps = { server: Server; apps: ToolApp[]; projects: ToolApps["projects"] };
/** The maps are by the key of the server. */
export type KnownApps = { all: ServerApps[]; problems: { server: Server; words: string }[]; load: (key: string) => void };

export function useToolApps(servers: Server[]): KnownApps {
  const [answers, setAnswers] = useState<ReadonlyMap<string, ToolApps>>(new Map());
  const [problems, setProblems] = useState<ReadonlyMap<string, string>>(new Map());
  const turns = useRef(new Map<string, number>());
  const load = useCallback((key: string) => {
    const mine = (turns.current.get(key) ?? 0) + 1;
    turns.current.set(key, mine);
    const isLast = () => turns.current.get(key) === mine;
    client.at(key).toolApps().then((next) => {
      if (!isLast()) return;
      setAnswers((all) => new Map(all).set(key, next));
      setProblems((all) => new Map([...all].filter(([one]) => one !== key)));
    }, (error: unknown) => { if (isLast()) setProblems((all) => new Map(all).set(key, words(error))); });
  }, []);
  // One that is away keeps its last answer, and is asked again when it is back.
  const ready = JSON.stringify(servers.filter(({ state }) => state === "ready").map(({ key }) => key));
  useEffect(() => {
    const stops = (JSON.parse(ready) as string[]).map((key) => {
      load(key);
      return client.at(key).onTools(() => load(key));
    });
    return () => stops.forEach((stop) => stop());
  }, [ready, load]);
  useEffect(() => () => turns.current.clear(), []);
  return {
    all: servers.flatMap((server) => { const answer = answers.get(server.key); return answer ? [{ server, apps: answer.apps, projects: answer.projects }] : []; }),
    problems: servers.flatMap((server) => { const said = problems.get(server.key); return said === undefined || server.state !== "ready" ? [] : [{ server, words: said }]; }),
    load,
  };
}
