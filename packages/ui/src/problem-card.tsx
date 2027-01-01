import type { CopiesSpace } from "@ade/client";
import { useEffect, useRef, useState } from "react";
import { client } from "./core.ts";
import { Icon } from "./icons.tsx";
import { holdsCopies, problemWords, type Found, type Way } from "./problems.ts";
import { space } from "./settings-pages.ts";
import { dismissProblem } from "./use-problems.ts";
import "./problems.css";

// The card about the problems of servers, from the mockup 43. The phone app has the same one.

const WAYS: [Way, string][] = [["clears", "Until it clears"], ["hour", "For 1 hour"], ["tomorrow", "Until tomorrow"]];

/** `openCopies` shows the separate copies of a server. A phone has no list of them. */
export function ProblemCards({ found, openCopies }: { found: Found[]; openCopies?: (server: string) => void }) {
  return <div className="problems" data-testid="problems">{found.map((one) => <ProblemCard key={JSON.stringify([one.server.key, one.problem.id])} one={one} openCopies={openCopies} />)}</div>;
}

function ProblemCard({ one, openCopies }: { one: Found; openCopies: ((server: string) => void) | undefined }) {
  const { server, problem } = one;
  const [asks, setAsks] = useState(false);
  const first = useRef<HTMLButtonElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const asked = useRef(false);
  const { title, about } = problemWords(one);
  const copies = holdsCopies(one);
  useEffect(() => {
    if (asks) first.current!.focus();
    else if (asked.current) button.current!.focus();
    asked.current = asks;
  }, [asks]);
  return (
    <section className={`server-problem is-${problem.level}`} data-testid="problem" data-name={server.name} data-level={problem.level} aria-label={title}>
      <div className="problem-head">
        <Icon name="alert" />
        <div>
          <h3>{title}</h3>
          <p>{about}</p>
        </div>
      </div>
      {copies && <Space server={server.key} />}
      {copies && !openCopies && <p className="problem-note">You can delete copies in ADE on a computer, in Servers.</p>}
      {asks ? (
        <div className="problem-ways" role="group" aria-label="Dismiss it">
          <p>Dismiss it</p>
          {WAYS.map(([way, words], index) => <button key={way} ref={index === 0 ? first : undefined} type="button" className="secondary" data-testid="problem-way" data-value={way} onClick={() => dismissProblem(one, way)}>{words}</button>)}
          <button type="button" className="quiet-button" data-testid="problem-back" onClick={() => setAsks(false)}>Back</button>
        </div>
      ) : (
        <div className="problem-actions">
          <button ref={button} type="button" className={openCopies ? "quiet-button" : "secondary"} data-testid="problem-dismiss" onClick={() => setAsks(true)}>Dismiss</button>
          {copies && openCopies && <button type="button" className="primary" data-testid="problem-copies" onClick={() => openCopies(server.key)}>See the copies</button>}
        </div>
      )}
    </section>
  );
}

/** Counted only now, because it takes the server some time. */
function Space({ server }: { server: string }) {
  const [answer, setAnswer] = useState<CopiesSpace | "failed">();
  useEffect(() => {
    let on = true;
    client.at(server).copiesSpace().then((next) => on && setAnswer(next), () => on && setAnswer("failed"));
    return () => {
      on = false;
    };
  }, [server]);
  const words = answer === undefined ? "Counting" : answer === "failed" ? "Not known now" : answer.count === 0 ? "There are none" : answer.bytes === null ? "Counting took too long" : space(answer.bytes);
  return <p className="problem-space"><Icon name="branch" /><span>Separate copies use</span><small role="status" data-testid="problem-space">{words}</small></p>;
}
