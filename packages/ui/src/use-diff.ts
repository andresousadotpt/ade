import type { Changes, Session } from "@ade/client";
import { useEffect, useRef, useState } from "react";
import { probe } from "./bench.ts";
import { client, entry, useConnected } from "./core.ts";
import { parseDiff, type DiffDoc } from "./diff-lines.ts";

/** Undefined: it loads. */
type State = { rev: number | undefined; doc: DiffDoc } | "no-git" | "failed" | undefined;

async function load(sessionId: string): Promise<State> {
  const live = client.sessions().find((s) => s.id === sessionId)?.live === true;
  // A made-up session has no folder. The speed test gives it a made-up change.
  if (probe && !live && !entry.phone) return { rev: undefined, doc: parseDiff(await client.home.diff()) };
  const changes: Changes = await client.changes(sessionId);
  return changes.git ? { rev: changes.rev, doc: parseDiff(changes.files, changes.more) } : "no-git";
}

/** The changes of a session. They are asked for again when something in its folder changed. */
export function useDiff(sessionId: string, session: Session | undefined): { state: State; again: () => void } {
  const connected = useConnected(sessionId);
  const [state, setState] = useState<State>();
  const [attempt, setAttempt] = useState(0);
  const rev = session?.changes?.rev;
  const shownRev = useRef<number>(undefined);
  useEffect(() => {
    if (shownRev.current !== undefined && shownRev.current === rev) return;
    let on = true;
    load(sessionId).then((next) => {
      if (!on) return;
      shownRev.current = typeof next === "object" ? next.rev : undefined;
      setState(next);
      // What is on screen stays when asking again fails.
    }, () => on && setState((old) => (typeof old === "object" ? old : "failed")));
    return () => void (on = false);
  }, [sessionId, rev, attempt, connected]);
  return { state, again: () => { setState(undefined); setAttempt(attempt + 1); } };
}
