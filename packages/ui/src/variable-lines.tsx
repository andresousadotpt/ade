import type { CommandRow, ProposalRow, Row, SecretRow } from "@ade/client";
import { useSyncExternalStore } from "react";
import { getNow, subscribeNow } from "./clock.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { proposalWords } from "./proposal-words.ts";
import { age } from "./session-list.ts";
import { AwayCard } from "./away-card.tsx";
import { useAgentName } from "./use-card.ts";
import { useOutput } from "./use-output.ts";
import { commandWords, secretWords } from "./variables.ts";

// What the chat says about values and commands with secrets: one line each, which has the same height before and after the answer.

const time = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
const Since = ({ row, waits }: { row: Row; waits: boolean }) => {
  const words = useSyncExternalStore(subscribeNow, () => (waits ? age(row.ts, getNow()) : row.ts > 0 ? time.format(row.ts) : ""));
  return <span className="since">{words}</span>;
};

export function SecretLine({ row }: { row: SecretRow }) {
  const waits = row.state === "waiting";
  const words = secretWords(row);
  return (
    <div className="tool-line variable-line" data-state={row.state} title={waits ? undefined : words}>
      <Icon name="key" />
      <span className="cut">{words}</span>
      <Since row={row} waits={waits} />
    </div>
  );
}

export function ProposalLine({ row }: { row: ProposalRow }) {
  const waits = row.state === "waiting";
  const words = showHidden(proposalWords(row)).text;
  return (
    <div className="tool-line variable-line" data-state={row.state} title={waits ? undefined : words}>
      <Icon name={row.what === "request" ? "request" : "comment"} />
      <span className="cut">{words}</span>
      <Since row={row} waits={waits} />
    </div>
  );
}

export function CommandLine({ sessionId, row }: { sessionId: string; row: CommandRow }) {
  return row.server ? <AwayCard sessionId={sessionId} row={row} server={row.server} /> : <OwnCommand sessionId={sessionId} row={row} />;
}

function OwnCommand({ sessionId, row }: { sessionId: string; row: CommandRow }) {
  const { open, toggle, text } = useOutput(sessionId, row);
  const { before, after, end, failed } = commandWords(row);
  if (row.state === "waiting") return <div className="tool-line variable-line" data-state="waiting"><Icon name="alert" /><span className="cut">{before}</span><Since row={row} waits /></div>;
  return (
    <>
      <button type="button" className="tool-line variable-line" data-state={row.state} aria-expanded={open} onClick={toggle}>
        <Icon name={row.write === undefined ? "terminal" : "file"} />
        <span className="verb">{before}</span>
        <span className="target code-order">{showHidden(row.write ?? row.command).text}</span>
        {after && <span className="verb cut">{after}</span>}
        <span className={`result ${row.state === "running" ? "running" : failed ? "failed" : ""}`}>{end}</span>
      </button>
      {row.problem !== undefined && <p className="form-note error command-problem">{showHidden(row.problem).text}</p>}
      {open && <pre className="output code-order" data-testid="command-output">{text}</pre>}
    </>
  );
}

/** ADE wrote this to the agent, so it is no message of the user. */
export function FromAde({ sessionId, row }: { sessionId: string; row: Extract<Row, { type: "user" }> }) {
  const agent = useAgentName(sessionId);
  const words = showHidden(`ADE told ${agent}: ${row.text}`).text;
  return <div className="tool-line variable-line" title={words}><Icon name="bot" /><span className="cut">{words}</span><Since row={row} waits={false} /></div>;
}
