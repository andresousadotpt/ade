import type { QuestionRow, SessionView } from "@ade/client";
import { memo, useState, useSyncExternalStore } from "react";
import { answerWords } from "./answers.ts";
import { checkWords, sortChecks } from "./checks.ts";
import { client, entry, list, useSession } from "./core.ts";
import { duration, keyOf, seconds, workWords, type Fold } from "./folds.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { requestWords } from "./proposal-words.ts";
import { counts } from "./session-list.ts";
import { smallWords } from "./thoughts.ts";

/** One line for the work of a finished turn, or for small steps. */
export const FoldLine = memo(function FoldLine({ fold }: { fold: Fold }) {
  const { turn, open, small } = fold;
  if (small) {
    return (
      <button type="button" className="fold-line" data-testid="small-steps" aria-expanded={open} onClick={() => list.toggleFold(keyOf(fold))}>
        <Icon name={open ? "down" : "right"} />
        <span>{smallWords(small)}</span>
        <span className="since">{small.ms >= 100 && seconds(small.ms)}</span>
      </button>
    );
  }
  return (
    <button type="button" className="fold-line" data-testid="fold" aria-expanded={open} onClick={() => list.toggleFold(keyOf(fold))}>
      <Icon name={open ? "down" : "right"} />
      <span>Worked for {duration((turn.endedAt ?? turn.startedAt) - turn.startedAt)}</span>
      <span className="since">{workWords(turn)}</span>
    </button>
  );
});

/** Lines before "2 more". */
const SHOWN = 5;
const ICONS = { passed: "check", failed: "close", unknown: "alert" } as const;

/** What the turn changed, from Git, and its checks, from their exit codes. Nothing here comes from the words of the agent. */
export const Result = memo(function Result({ view }: { view: SessionView }) {
  const session = useSession(view.id);
  const changes = session?.changes;
  const turn = useSyncExternalStore(client.onFrame, () => view.turns.last);
  const [all, setAll] = useState(false);
  const checks = sortChecks(turn?.checks ?? []);
  const changed = turn?.changed === true && changes != null && changes.files > 0;
  if (!changed && checks.length === 0) return null;
  const { seeChanges, openRequest } = entry;
  const more = checks.length - SHOWN;
  return (
    <div className="card result" data-testid="result">
      {changed && (
        <div className="result-changes">
          <strong>{changes.files === 1 ? "1 file changed" : `${changes.files.toLocaleString("en")} files changed`}</strong>
          <span className="counts">{counts(changes)}</span>
          {seeChanges && <button type="button" className="secondary" data-testid="see-changes" onClick={seeChanges}>See changes</button>}
          {session && openRequest && <button type="button" className="primary with-icon" data-testid="result-request" onClick={() => openRequest({ sessionId: view.id })}><Icon name="request" />{requestWords(session)}</button>}
        </div>
      )}
      <ul className="checks" aria-label="Checks">
        {(all ? checks : checks.slice(0, SHOWN)).map((check) => {
          const { title, note } = checkWords(check, changed);
          const command = showHidden(check.command.replace(/\s+/g, " ")).text;
          return (
            <li key={check.row}>
              <button type="button" data-testid="check" data-state={check.state} data-since={check.changedSince || undefined} title={`${command}\n${check.state === "unknown" ? "The exit code is missing, or it can belong to another command in the same line" : "Go to the command"}`} onClick={() => list.goTo(check.row)}>
                <Icon name={check.state === "passed" && check.changedSince ? "alert" : ICONS[check.state]} />
                <span className="check-title">{title}</span>
                <code className="cut">{command}</code>
                <span className="since">{note}</span>
              </button>
            </li>
          );
        })}
        {checks.length === 0 && <li className="no-checks" data-testid="no-checks"><Icon name="alert" /><span>ADE saw no tests or other checks</span></li>}
      </ul>
      {more > 0 && <button type="button" className="more-checks" aria-expanded={all} onClick={() => setAll(!all)}>{all ? "Show less" : `${more} more`}</button>}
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
