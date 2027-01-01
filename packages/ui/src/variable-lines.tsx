import type { CommandRow, ProposalRow, Row, SecretRow } from "@ade/client";
import { useEffect, useState, useSyncExternalStore } from "react";
import { getNow, subscribeNow } from "./clock.ts";
import { client } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { outputs } from "./kept.ts";
import { proposalWords } from "./proposal-words.ts";
import { age } from "./session-list.ts";
import { readable, shorten } from "./tool-output.ts";
import { useAgentName } from "./use-card.ts";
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
  const key = `${sessionId}:${row.id}`;
  const [open, setOpen] = useState(() => outputs.has(key));
  const [output, setOutput] = useState(() => outputs.get(key));
  // Before its end, a command has no output.
  const ran = row.state !== "running" && row.ms !== null;
  useEffect(() => {
    if (!open || !ran || output !== undefined) return;
    let here = true;
    client.output(sessionId, row.id).then((text) => {
      const shown = shorten(readable(text));
      if (outputs.has(key)) outputs.set(key, shown);
      if (here) setOutput(shown);
    }, () => here && setOutput("[The output could not be loaded]"));
    return () => void (here = false);
  }, [open, ran, output, sessionId, row.id, key]);
  const { before, after, end, failed } = commandWords(row);
  if (row.state === "waiting") return <div className="tool-line variable-line" data-state="waiting"><Icon name="alert" /><span className="cut">{before}</span><Since row={row} waits /></div>;
  const toggle = () => {
    if (open) {
      outputs.delete(key);
      setOutput(undefined);
    } else outputs.set(key, undefined);
    setOpen(!open);
  };
  const command = showHidden(row.command).text;
  const rest = ran ? (output === undefined ? "Loading the output" : output === "" ? "[No output]" : output) : row.state === "running" ? "[The output is here when the command has ended]" : "";
  return (
    <>
      <button type="button" className="tool-line variable-line" data-state={row.state} aria-expanded={open} onClick={toggle}>
        <Icon name="terminal" />
        <span className="verb">{before}</span>
        <span className="target code-order">{command}</span>
        <span className="verb cut">{after}</span>
        <span className={`result ${row.state === "running" ? "running" : failed ? "failed" : ""}`}>{end}</span>
      </button>
      {open && <pre className="output code-order" data-testid="command-output">{`$ ${command}${rest && `\n${rest}`}`}</pre>}
    </>
  );
}

/** ADE wrote this to the agent, so it is no message of the user. */
export function FromAde({ sessionId, row }: { sessionId: string; row: Extract<Row, { type: "user" }> }) {
  const agent = useAgentName(sessionId);
  const words = showHidden(`ADE told ${agent}: ${row.text}`).text;
  return <div className="tool-line variable-line" title={words}><Icon name="bot" /><span className="cut">{words}</span><Since row={row} waits={false} /></div>;
}
