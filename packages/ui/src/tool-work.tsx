import { CodeError } from "@ade/client";
import { useEffect, useRef, useState } from "react";
import { shown, words } from "./page.tsx";

// What the dialogs of connected apps do with the server, one thing at a time.

/** What comes back after the dialog went away, or after something else began, counts no more. */
export function useWork() {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<{ words: string; printed: string }>({ words: "", printed: "" });
  const turn = useRef(0);
  useEffect(() => () => void turn.current++, []);
  const say = (said: string) => setProblem({ words: said, printed: "" });
  const run = <T,>(work: Promise<T>, then: (answer: T) => void, failed?: (error: unknown) => boolean) => {
    const mine = ++turn.current;
    say("");
    setBusy(true);
    work.then((answer) => { if (mine === turn.current) { setBusy(false); then(answer); } }, (error: unknown) => {
      if (mine !== turn.current) return;
      setBusy(false);
      if (!failed?.(error)) setProblem({ words: words(error), printed: error instanceof CodeError ? error.printed : "" });
    });
  };
  const forget = () => { turn.current++; setBusy(false); say(""); };
  return { busy, problem, say, run, forget };
}

export const Problem = ({ of: { words: said, printed } }: { of: { words: string; printed: string } }) => (
  <div role="alert" className="tool-alert">
    {said && <p className="dialog-error" data-testid="tool-problem">{shown(said)}</p>}
    {printed && <><p className="form-note">The last that it printed:</p><pre className="tool-printed code-order" data-testid="tool-printed" tabIndex={0}>{shown(printed)}</pre></>}
  </div>
);
