import type { Session, SessionResult } from "@ade/client";
import { useEffect, useState, useSyncExternalStore } from "react";
import { AgentIcon, useAgent } from "./agent-icon.tsx";
import { openChanges, openSession } from "./app.ts";
import { checkWords, sortChecks } from "./checks.ts";
import { client, useConnected, useServer } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { duration } from "./folds.ts";
import { Icon } from "./icons.tsx";
import { Markdown } from "./markdown.tsx";
import { shown, words } from "./page.tsx";
import { serverName } from "./server-words.ts";
import { counts } from "./session-list.ts";
import { Status, useBadge, useModelNames } from "./session-row.tsx";
import { listed, membersOf, stillBusy } from "./several.ts";
import { moneyWords } from "./usage-words.ts";
import "./several.css";

/** Names of files in a column. */
const SHOWN = 4;
const ICONS = { passed: "check", failed: "close", unknown: "alert" } as const;

/** What the server says a session has done. It asks again when the state or the changes are other ones, and never for each word. */
function useResult({ id, status, statusAt, changes, settled }: Session): { result: SessionResult | undefined; problem: string } {
  const connected = useConnected(id);
  const [found, setFound] = useState<{ result: SessionResult | undefined; problem: string }>({ result: undefined, problem: "" });
  useEffect(() => {
    if (!connected) return;
    let on = true;
    client.result(id).then((result) => on && setFound({ result, problem: "" }), (error: unknown) => on && setFound(({ result }) => ({ result, problem: words(error) })));
    return () => void (on = false);
  }, [id, connected, status, statusAt, changes?.rev, settled]);
  return found;
}

/** The same task, side by side: one column for each model. docs/several-models.md is the contract. */
export default function SeveralPage({ group }: { group: string }) {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const members = membersOf(sessions, group);
  const names = useModelNames(members);
  const server = useServer(members[0]?.id);
  const [task, setTask] = useState<string>();
  const [asked, setAsked] = useState<Session>();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const about = members[0]?.several;
  if (!about) return <section className="chat" />;
  const nameOf = (session: Session) => names[members.findIndex(({ id }) => id === session.id)] ?? "";

  const keep = async (session: Session) => {
    setBusy(true);
    setProblem("");
    try {
      const left = await client.keep(session.id);
      if (left.length === 0) return openSession(session.id);
      setProblem(left.map(({ id, why }) => `${nameOf(members.find((one) => one.id === id) ?? session)} could not be settled: ${shown(why)}.`).join(" "));
    } catch (error) {
      setProblem(words(error));
    }
    setBusy(false);
    setAsked(undefined);
  };
  const othersOf = (session: Session) => members.filter(({ id }) => id !== session.id);
  const first = (session: Session) => (stillBusy(othersOf(session)).length > 0 ? setAsked(session) : void keep(session));
  const stops = asked ? stillBusy(othersOf(asked)) : [];
  const rests = asked ? othersOf(asked).filter((one) => !one.settled && !stops.includes(one)) : [];
  return (
    <section className="chat compare" aria-label="Compare models" data-testid="compare">
      <header className="panel-header">
        <Badge project={members[0]!.project} />
        <h1>{shown(about.title)}</h1>
        <p>{members.length} models, {serverName(server)}, all from <span className="code-order">{shown(about.base)}</span></p>
      </header>
      <div className="compare-page">
        {task !== undefined && <div className="row user"><div className="bubble" tabIndex={0} data-testid="compare-task">{task}</div></div>}
        <p className="form-note error" role="alert" data-testid="compare-problem">{problem}</p>
        <div className="compare-columns" style={{ gridTemplateColumns: `repeat(${members.length}, minmax(260px, 1fr))` }}>
          {members.map((session, i) => <Column key={session.id} session={session} name={names[i]!} canKeep={!session.settled && othersOf(session).some(({ settled }) => !settled)} busy={busy} keep={() => first(session)} hears={i === 0 ? setTask : undefined} />)}
        </div>
      </div>
      {asked && (
        <Dialog name="keep-dialog" title={`Keep the work of ${nameOf(asked)}`} about={shown(about.title)} close={() => setAsked(undefined)}>
          <p className="form-note">{listed(stops.map(nameOf))} {stops.length === 1 ? "stops" : "stop"} now and {stops.length === 1 ? "goes" : "go"} to “Settled”{rests.length > 0 && `, with ${listed(rests.map(nameOf))}`}. {stops.length + rests.length === 1 ? "Its chat and copy stay there until you clean it up" : "Their chats and copies stay there until you clean them up"}.</p>
          <div className="dialog-actions">
            <button type="button" className="refuse" disabled={busy} onClick={() => setAsked(undefined)}>Cancel</button>
            <button type="button" className="primary" data-testid="keep-go" disabled={busy} onClick={() => void keep(asked)}>{busy ? "Stopping" : "Stop and keep this one"}</button>
          </div>
        </Dialog>
      )}
    </section>
  );
}

function Badge({ project }: { project: string }) {
  const { letters, colour } = useBadge(project);
  return <span className={`badge colour-${colour}`} title={shown(project)} aria-hidden>{letters}</span>;
}

function Column({ session, name, canKeep, busy, keep, hears }: { session: Session; name: string; canKeep: boolean; busy: boolean; keep: () => void; hears: ((task: string) => void) | undefined }) {
  const agent = useAgent(session.agent, session.id);
  const connected = useConnected(session.id);
  const { result, problem } = useResult(session);
  useEffect(() => { if (result?.task) hears?.(result.task); }, [result?.task]);
  const { changes } = session;
  const files = result?.files ?? [];
  const more = files.length + (result?.more ?? 0) - SHOWN;
  const checks = sortChecks(result?.turn?.checks ?? []);
  const facts = result ? [result.ms > 0 && duration(result.ms), result.cost && moneyWords(result.cost.amount, result.cost.currency)].filter(Boolean).join(", ") : "";
  return (
    <article className="compare-one" aria-label={name} data-testid="compare-one" data-value={session.id}>
      <header>
        <AgentIcon name={agent?.name ?? session.agent} icon={agent?.icon} />
        <h2>{name}</h2>
        {session.settled ? <span className="status">Settled</span> : <Status session={session} />}
      </header>
      <div className="compare-actions">
        {canKeep && <button type="button" className="secondary" data-testid="compare-keep" disabled={busy || !connected} onClick={keep}>Keep this one</button>}
        <button type="button" className={canKeep ? "refuse" : "secondary"} data-testid="compare-open" onClick={() => openSession(session.id)}>Open</button>
        <span className="since" data-testid="compare-facts">{facts}</span>
      </div>
      <div className="compare-part" data-testid="compare-files">
        {changes && changes.files > 0 ? (
          <>
            <button type="button" className="compare-changes" title="See changes" onClick={() => openChanges(session.id)}><strong>{changes.files === 1 ? "1 file changed" : `${changes.files.toLocaleString("en")} files changed`}</strong><span className="counts">{counts(changes)}</span></button>
            <ul>
              {files.slice(0, SHOWN).map(({ path, added, removed }) => <li key={path} title={shown(path)}><Icon name="file" size={14} /><code className="cut code-order">{shown(path.split("/").at(-1) ?? path)}</code><span className="counts">{counts({ added, removed })}</span></li>)}
              {more > 0 && <li className="note">and {more} more</li>}
            </ul>
          </>
        ) : <p className="note">{result ? "No file changed" : ""}</p>}
      </div>
      <ul className="compare-part compare-checks" aria-label="Checks">
        {checks.map((check) => {
          const { title, note } = checkWords(check, true);
          return <li key={check.row} data-state={check.state} data-since={check.changedSince || undefined} title={[shown(check.command), note].filter(Boolean).join("\n")}><Icon name={check.state === "passed" && check.changedSince ? "alert" : ICONS[check.state]} size={14} /><span>{title}</span></li>;
        })}
        {checks.length === 0 && result && <li className="note">ADE saw no tests or other checks</li>}
      </ul>
      <div className="compare-answer summary" data-testid="compare-answer">
        {problem !== "" && <p className="warning">{problem}</p>}
        {result?.problem && <p className="warning">{shown(result.problem)}</p>}
        {result?.text ? <Markdown text={result.text} /> : result && !result.problem && <p className="note">{session.status === "done" ? "It said nothing" : "It has said nothing yet"}</p>}
        {result?.cut && <p className="note">The rest is in its chat.</p>}
      </div>
    </article>
  );
}
