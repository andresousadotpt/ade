import type { CommandRow, OnServer, SentCode } from "@ade/client";
import { useEffect, useState, type ReactNode } from "react";
import { entry, client, useServers } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon, type IconName } from "./icons.tsx";
import { serverName } from "./server-words.ts";
import { useOutput } from "./use-output.ts";
import { taskWords, leftWords } from "./task-words.ts";
import { duration } from "./folds.ts";

const shown = (text: string) => showHidden(text).text;

/** What an agent does on another server: how far it is, and how it ended. From the mockup 22. */
export function AwayCard({ sessionId, row, server }: { sessionId: string; row: CommandRow; server: OnServer }) {
  const { open, toggle, text } = useOutput(sessionId, row);
  const there = useServers().find(({ id }) => id === server.machine);
  const runs = row.state === "running";
  const { title, steps } = taskWords(row, server);
  // On a phone, its card can't be answered.
  const session = !entry.phone && server.session !== null && there && there.state === "ready" ? `${there.key}${there.key === "" ? "" : "~"}${server.session}` : undefined;
  return (
    <section className="away-card" data-testid="away-card" data-state={row.problem === undefined ? row.state : "problem"} data-stage={server.stage} aria-label={title}>
      <header>
        <h3>{title}</h3>
        {runs && <><Clock since={row.ts} /><button type="button" className="secondary" data-testid="away-stop" title="Stops this, and the agent" onClick={() => client.stopTurn(sessionId)}>Stop</button></>}
      </header>
      <ul>
        {steps.map(({ icon, tone, words, code, side }) => (
          <Step key={words} icon={icon} tone={tone} side={side}>{words}{code !== undefined && <> <span className="code-order away-command">{shown(code)}</span></>}</Step>
        ))}
        {row.code && row.code.leftOut.length > 0 && <Left code={row.code} />}
      </ul>
      {(server.stage === "waits" && runs || !runs && row.state !== "refused") && (
        <footer>
          {server.stage === "waits" && runs && (session && entry.openSession
            ? <button type="button" className="secondary" data-testid="away-open" onClick={() => entry.openSession!(session)}>Look at it on {serverName(there)}</button>
            : <p className="form-note">Open ADE on {shown(server.name)} to answer</p>)}
          {!runs && (row.ms !== null || row.write !== undefined) && <button type="button" className="away-output" data-testid="away-output" aria-expanded={open} onClick={toggle}><Icon name={open ? "down" : "right"} size={14} />{row.write === undefined ? "Output" : "Text"}</button>}
        </footer>
      )}
      {open && !runs && <pre className="output code-order" data-testid="command-output">{text}</pre>}
    </section>
  );
}

function Step({ icon, tone, side, children }: { icon: IconName; tone: string; side?: string; children: ReactNode }) {
  return <li className={tone}><Icon name={icon} /><span>{children}</span>{side && <small>{side}</small>}</li>;
}
const Left = ({ code }: { code: SentCode }) => <Step icon="lock" tone="" side="They look like secrets">{leftWords(code)}</Step>;

/** Only this is drawn again each second, and only while the card is on screen. */
export function Clock({ since }: { since: number }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1_000);
    return () => clearInterval(timer);
  }, []);
  return <span className="since">{since > 0 && now > since ? duration(now - since) : ""}</span>;
}
