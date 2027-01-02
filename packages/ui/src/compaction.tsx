import type { Compaction, Row } from "@ade/client";
import { useEffect, useState } from "react";
import { client } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { duration } from "./folds.ts";
import { Icon } from "./icons.tsx";
import { outputs } from "./kept.ts";
import { Markdown } from "./markdown.tsx";
import { endWords, sizeWords } from "./compaction-words.ts";
import { shorten } from "./tool-output.ts";

export type CompactionRow = Extract<Row, { type: "tool" }> & { compaction: Compaction };

/** The agent makes the context of its model smaller, or did. From the mockup 44, and docs/chat.md is the contract. */
export function CompactionLine({ sessionId, row }: { sessionId: string; row: CompactionRow }) {
  return row.state === "running" ? <Compacting since={row.ts} /> : <Compacted sessionId={sessionId} row={row} />;
}

function Compacting({ since }: { since: number }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1_000);
    return () => clearInterval(timer);
  }, []);
  return <div className="compacting" role="status" data-testid="compacting"><Icon name="running" /><span className="words">Compacting context</span><span className="since" aria-hidden>{duration(Math.max(0, now - since))}</span></div>;
}

function Compacted({ sessionId, row }: { sessionId: string; row: CompactionRow }) {
  const key = `${sessionId}:${row.id}`;
  const [open, setOpen] = useState(() => outputs.has(key));
  const [summary, setSummary] = useState(() => outputs.get(key));
  const { outputBytes } = row;
  useEffect(() => {
    // More of it can come after the first look.
    if (!open) return;
    let here = true;
    client.output(sessionId, row.id).then((text) => {
      const shown = shorten(text);
      if (outputs.has(key)) outputs.set(key, shown);
      if (here) setSummary(shown);
    }, () => here && setSummary((before) => before ?? `${row.preview}\n\n[The rest could not be loaded]`));
    return () => void (here = false);
  }, [open, outputBytes, sessionId, row.id, key]);
  const toggle = () => {
    if (open) outputs.delete(key);
    else outputs.set(key, undefined);
    setOpen(!open);
  };
  const end = endWords(row);
  const sizes = sizeWords(row.compaction);
  return (
    <div className="compaction-place">
      <div className="compaction" data-testid="compaction" data-state={end.state}>
        <span className={end.state}><Icon name={end.icon} />{end.words}</span>
        {(sizes || outputBytes > 0) && (
          <span className="more">
            {sizes && <span className="sizes">{sizes}</span>}
            {outputBytes > 0 && <button type="button" data-testid="summary-toggle" aria-expanded={open} onClick={toggle}>{open ? "Hide summary" : "Show summary"}</button>}
          </span>
        )}
      </div>
      {end.why && <p className="compaction-why">{showHidden(end.why).text}</p>}
      {open && outputBytes > 0 && <div className="output summary" data-testid="summary" role="region" aria-label="Summary">{summary === undefined ? <p>Loading the summary</p> : <Markdown text={summary} />}</div>}
    </div>
  );
}
