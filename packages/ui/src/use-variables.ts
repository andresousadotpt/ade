import type { Server, Shared, TerminalRun, Variable, Variables } from "@ade/client";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { choicesOf, spread, type Names } from "./all-variables.ts";
import { client, useSelf } from "./core.ts";
import { shown, words } from "./page.tsx";
import type { Book } from "./save-variables.ts";

// Reads the variables of all servers, and again when something changes.

/** What the servers said since the app started. Nobody can say the names of a server that is gone. */
const names = new Map<string, Pick<Variable, "name" | "kind">>();

type By<T> = ReadonlyMap<string, T>;
const withOne = <T>(all: By<T>, key: string, value: T): By<T> => new Map(all).set(key, value);
const without = <T>(all: By<T>, key: string): By<T> => (all.has(key) ? new Map([...all].filter(([one]) => one !== key)) : all);

/** The maps are by the key of the server. */
export type Known = Book & { names: Names; allowed: By<TerminalRun[]>; problems: By<string>; /** Why the list of the computers could not be read. */ unread: string; load: () => void };

export function useAllVariables(servers: Server[]): Known {
  const [answers, setAnswers] = useState<By<Variables>>(new Map());
  const [allowed, setAllowed] = useState<By<TerminalRun[]>>(new Map());
  const [problems, setProblems] = useState<By<string>>(new Map());
  const [shared, setShared] = useState<Shared>();
  const [unread, setUnread] = useState("");
  const readShared = useRef(() => {});
  const turns = useRef(new Map<string, number>());
  /** Takes an answer, unless a later one was asked for in the meantime. */
  const ask = useCallback(<T>(what: string, answer: Promise<T>, take: (answer: T) => void, fail: (problem: string) => void) => {
    const mine = (turns.current.get(what) ?? 0) + 1;
    turns.current.set(what, mine);
    const isLast = () => turns.current.get(what) === mine;
    answer.then((next) => { if (isLast()) take(next); }, (error: unknown) => { if (isLast()) fail(words(error)); });
  }, []);
  const readVariables = useCallback((key: string) => ask(`variables ${key}`, client.at(key).variables(), (next) => {
    // Another server can't change what an id was called before. This computer can.
    for (const { id, name, kind } of next.variables) if (key === "" || !names.has(id)) names.set(id, { name: shown(name), kind });
    setAnswers((all) => withOne(all, key, next));
    setProblems((all) => without(all, key));
  }, (problem) => setProblems((all) => withOne(all, key, problem))), [ask]);

  // One that is away keeps its last answer, and is asked again when it is back.
  const ready = JSON.stringify(servers.filter(({ state }) => state === "ready").map(({ key }) => key));
  const load = useCallback(() => (JSON.parse(ready) as string[]).forEach(readVariables), [ready, readVariables]);
  const again = useCallback(() => { load(); readShared.current(); }, [load]);
  useEffect(() => {
    load();
    const stops = (JSON.parse(ready) as string[]).flatMap((key) => {
      const from = client.at(key);
      const readRuns = () => ask(`runs ${key}`, from.runs(), (next) => setAllowed((all) => withOne(all, key, next.allowed)), (problem) => console.warn("runs", problem));
      readRuns();
      return [from.onVariables(() => readVariables(key)), from.onRuns(readRuns)];
    });
    return () => stops.forEach((stop) => stop());
  }, [ready, load, readVariables, ask]);

  const atHome = useSelf().state === "ready";
  useEffect(() => {
    const read = () => ask("shared", client.home.shared(), (next) => { setShared(next); setUnread(""); }, setUnread);
    readShared.current = read;
    if (atHome) read();
    return client.home.onShared(read);
  }, [atHome, ask]);
  useEffect(() => () => turns.current.clear(), []);

  const book = useMemo((): Book => ({ servers, answers, shared, all: spread(servers, answers, shared), choices: choicesOf(servers, answers) }), [servers, answers, shared]);
  return { ...book, names, allowed, problems, unread, load: again };
}
