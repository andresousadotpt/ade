import type { QuestionRow } from "@ade/client";
import { memo, useSyncExternalStore } from "react";
import { answerWords } from "./answers.ts";
import { client, entry, list } from "./core.ts";
import { duration, workWords, type Fold } from "./folds.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { counts } from "./session-list.ts";

/** One line for the work of a finished turn. */
export const FoldLine = memo(function FoldLine({ fold: { turn, open } }: { fold: Fold }) {
  return (
    <button type="button" className="fold-line" data-testid="fold" aria-expanded={open} onClick={() => list.toggleTurn(turn.start)}>
      <Icon name={open ? "down" : "right"} />
      <span>Worked for {duration((turn.endedAt ?? turn.startedAt) - turn.startedAt)}</span>
      <span className="since">{workWords(turn)}</span>
    </button>
  );
});

/** What the turn changed, from Git and not from the words of the agent. */
export const Result = memo(function Result({ sessionId }: { sessionId: string }) {
  const changes = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId)?.changes);
  if (!changes || changes.files === 0) return null;
  const { seeChanges } = entry;
  return (
    <div className="card result" data-testid="result">
      <strong>{changes.files === 1 ? "1 file changed" : `${changes.files.toLocaleString("en")} files changed`}</strong>
      <span className="counts">{counts(changes)}</span>
      {seeChanges && <button type="button" className="secondary" data-testid="see-changes" onClick={seeChanges}>See changes</button>}
    </div>
  );
});

const time = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });

/** An answered question in a turn that is folded: one line with the answer. */
export function Chosen({ row }: { row: QuestionRow }) {
  const answers = row.fields.map((field) => showHidden(answerWords(field, row.content?.[field.key])).text).filter(Boolean);
  const words = row.state === "answered" ? `You chose: ${answers.join(", ")}` : row.state === "declined" ? "You let the agent decide" : "The question was cancelled";
  return (
    <div className="chosen" title={showHidden(row.message || row.fields.map(({ title }) => title).join(", ")).text}>
      <Icon name={row.state === "cancelled" ? "close" : "check"} />
      <span className="cut">{words}</span>
      {row.ts > 0 && <span className="since">{time.format(row.ts)}</span>}
    </div>
  );
}
