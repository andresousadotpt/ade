import type { PlanEntry } from "@ade/client";
import { memo, useState, useSyncExternalStore } from "react";
import { client } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { stepWords } from "./plan-words.ts";

const STATES = { pending: { icon: "circle", words: "Not started" }, in_progress: { icon: "running", words: "In progress" }, completed: { icon: "check", words: "Done" } } as const;

export function PlanList({ entries }: { entries: PlanEntry[] }) {
  return (
    <ol className="plan-list">
      {entries.map(({ text, status }, i) => (
        <li key={i} data-status={status}>
          <Icon name={STATES[status].icon} size={14} />
          <span>{showHidden(text).text}<span className="only-read">. {STATES[status].words}</span></span>
        </li>
      ))}
    </ol>
  );
}

/** While the agent works: where it is in its plan. A click shows all of it. */
export const PlanLine = memo(function PlanLine({ sessionId }: { sessionId: string }) {
  const entries = useSyncExternalStore(client.onFrame, () => client.plan(sessionId));
  const working = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId)?.status !== "done");
  const [open, setOpen] = useState(false);
  if (!working || !entries || entries.length === 0) return null;
  return (
    <section className="plan-now" aria-label="Plan">
      <button type="button" className="plan-line" data-testid="plan" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="steps" />
        <span className="cut">{showHidden(stepWords(entries)).text}</span>
        <Icon name={open ? "down" : "right"} />
      </button>
      {open && <PlanList entries={entries} />}
    </section>
  );
});
