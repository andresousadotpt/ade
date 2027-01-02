import type { CommandRow, Helper, SessionView } from "@ade/client";
import { useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { AgentIcon, useAgent } from "./agent-icon.tsx";
import type { AskRow } from "./approval.ts";
import { Ask } from "./ask.tsx";
import { Clock } from "./away-card.tsx";
import { client, entry, useConnected, useServer, useServers, useSession } from "./core.ts";
import { Guard } from "./guard.tsx";
import { askerOf, helperLines, helperStatus, idOn } from "./helper-words.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { Markdown } from "./markdown.tsx";
import { serverName } from "./server-words.ts";
import { Status } from "./session-row.tsx";
import { useOutput } from "./use-output.ts";

const shown = (text: string) => showHidden(text).text;

/** A part of the work that another agent does. A click opens its chat. From the mockup 11. */
export function HelperCard({ sessionId, row, helper }: { sessionId: string; row: CommandRow; helper: Helper }) {
  const { open, toggle, text } = useOutput(sessionId, row);
  const servers = useServers();
  const here = useServer(sessionId);
  const connected = useConnected(sessionId);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const server = row.server ? servers.find(({ id }) => id === row.server!.machine) : here;
  const raw = row.server ? row.server.session : helper.session;
  const id = raw !== null && server && (!row.server || server.state === "ready") ? idOn(server.key, raw) : undefined;
  const found = useSession(id);
  // The server of this chat names the session. That one has to say the same, or it is somebody else's approval.
  const session = found && askerOf(found, servers) === sessionId ? found : undefined;
  const agent = useAgent(helper.agent, server ? idOn(server.key, "") : undefined);
  const runs = row.state === "running";
  const status = helperStatus(row);
  const lines = helperLines(row);
  const { work } = helper;
  const canBring = !runs && work !== null && work.files > 0;
  const bring = () => {
    setBusy(true);
    setProblem("");
    client.bringIn(sessionId, row.id).catch((error: unknown) => setProblem(error instanceof TypeError ? "The server did not answer" : (error as Error).message)).finally(() => setBusy(false));
  };
  const where = row.server ? serverName(server) || shown(row.server.name) : serverName(here);
  const about = `${shown(helper.name)}${helper.model ? `, ${shown(helper.model)},` : ""} on ${where}, in its own copy`;
  const head = (
    <>
      <AgentIcon name={agent?.name ?? helper.name} icon={agent?.icon} />
      <span className="helper-words"><b>{shown(helper.title)}</b><small>{about}</small></span>
      {/* Its session knows what it waits for, when the app can see it. */}
      {runs && session && session.status === "needs_you" ? <Status session={session} />
        : <span className={`status with-icon ${status.tone}`} data-testid="helper-status"><Icon name={status.icon} size={14} />{status.words}{runs && status.words === "Running" && <Clock since={row.ts} />}</span>}
    </>
  );
  return (
    <section className="away-card helper-card" data-testid="helper-card" data-state={row.problem === undefined ? row.state : "problem"} aria-label={`Helper: ${shown(helper.title)}`}>
      {session && entry.openSession
        ? <button type="button" className="helper-head" data-testid="helper-open" title="Open its chat" onClick={() => entry.openSession!(session.id)}>{head}<Icon name="right" /></button>
        : <div className="helper-head">{head}</div>}
      {session?.status === "needs_you" && session.waiting === "approval" && <Guard key={session.id}><HelperAsks sessionId={session.id} /></Guard>}
      {lines.length > 0 && <ul>{lines.map(({ icon, tone, words, side }) => <li key={words} className={tone}><Icon name={icon} /><span>{words}</span>{side && <small>{side}</small>}</li>)}</ul>}
      {!runs && (canBring || row.state === "done") && (
        <footer>
          {canBring && (work.brought ? <span className="with-icon brought" data-testid="helper-brought"><Icon name="check" size={14} />Brought in</span>
            : <button type="button" className="secondary" data-testid="helper-bring" title="Changes the files in the folder of this session, and makes no commit" disabled={busy || !connected} onClick={bring}>{busy ? "Bringing in" : "Bring in"}</button>)}
          <button type="button" className="away-output" data-testid="helper-answer" aria-expanded={open} onClick={toggle}><Icon name={open ? "down" : "right"} size={14} />Answer</button>
        </footer>
      )}
      {problem && <p className="form-note error" role="alert" data-testid="helper-problem">{shown(problem)}</p>}
      {open && !runs && <div className="helper-answer" data-testid="helper-text"><Markdown text={text} /></div>}
    </section>
  );
}

/** The helper's approvals, so that the user can answer them here. It is the same card as in its own chat. */
function HelperAsks({ sessionId }: { sessionId: string }) {
  useLayoutEffect(() => client.hold(sessionId), [sessionId]);
  const known = useRef<AskRow[]>([]);
  const asks = useSyncExternalStore(client.onFrame, () => {
    const now = openAsks(client.follow(sessionId));
    if (now.length !== known.current.length || now.some((row, i) => row !== known.current[i])) known.current = now;
    return known.current;
  });
  const isLoaded = useSyncExternalStore(client.onFrame, () => client.follow(sessionId).state.loaded);
  const problem = useSyncExternalStore(client.onFrame, () => client.problem(sessionId));
  return (
    <>
      {asks.map((row) => <Ask key={`${sessionId} ${row.id}`} sessionId={sessionId} row={row} />)}
      {isLoaded && asks.length === 0 && <p className="form-note" data-testid="helper-elsewhere">It waits for your answer in its own chat.</p>}
      {asks.length > 0 && problem && <p className="form-note error" role="alert">{shown(problem)}</p>}
    </>
  );
}

/** In the rows that are in memory. Other steps can go on after an approval. */
const LATEST = 1_500;
function openAsks({ state }: SessionView): AskRow[] {
  const asks: AskRow[] = [];
  for (let i = Math.max(0, state.rowCount - LATEST); i < state.rowCount; i++) {
    const row = state.row(i);
    if (row?.type === "ask" && row.state === "open") asks.push(row);
  }
  return asks;
}
