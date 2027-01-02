import type { Session } from "@ade/client";
import { useEffect, useState, useSyncExternalStore } from "react";
import { client, useServers } from "../src/core.ts";
import { Dialog } from "../src/dialog.tsx";
import { foldHelpers } from "../src/helper-words.ts";
import { Icon } from "../src/icons.tsx";
import { sessionSearch } from "../src/kept.ts";
import { ProblemCards } from "../src/problem-card.tsx";
import { signWords } from "../src/problems.ts";
import { FilterLine, FilterMenu, isFiltered } from "../src/session-filter.tsx";
import { groupSessions } from "../src/session-list.ts";
import { SessionRow } from "../src/session-row.tsx";
import { useProblems } from "../src/use-problems.ts";
import { change, closeOffer, install, openForm, openSession } from "./app.ts";
import { Unreachable, Updating, useLink } from "./freshness.tsx";

/** First what needs the user. What is snoozed or settled starts closed. */
const GROUPS = [["needs_you", "Needs you"], ["done", "Done"], ["working", "Working"], ["snoozed", "Snoozed"], ["settled", "Settled"]] as const;

function Group({ name, title, sessions, working, searching }: { name: string; title: string; sessions: Session[]; working: ReadonlyMap<string, number>; searching: boolean }) {
  const closes = name === "settled" || name === "snoozed";
  const [opened, setOpen] = useState(!closes);
  const open = opened || searching;
  if (sessions.length === 0) return null;
  return (
    <section aria-label={title} data-testid={`group-${name}`}>
      {closes ? (
        <button type="button" className="group-title" aria-expanded={open} onClick={() => setOpen(!open)}>{title}<span>{sessions.length}</span><Icon name={open ? "down" : "right"} /></button>
      ) : <h2 className="group-title">{title}<span>{sessions.length}</span></h2>}
      {open && sessions.map((session) => <SessionRow key={session.id} session={session} open={false} pick={openSession} helpers={working.get(session.id)} />)}
    </section>
  );
}

export function Sessions({ offer, canInstall, covered }: { offer: boolean; canInstall: boolean; covered: boolean }) {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const servers = useServers();
  const link = useLink();
  const [{ query, filter }, setLooks] = useState({ ...sessionSearch });
  const [finding, setFinding] = useState(query !== "");
  const look = (part: Partial<typeof sessionSearch>) => setLooks({ ...Object.assign(sessionSearch, part) });
  // The server that it was limited to can be gone.
  useEffect(() => client.subscribeServers(() => { const { filter } = sessionSearch; if (filter.server !== undefined && !client.server(filter.server)) look({ filter: { ...filter, server: undefined } }); }), []);
  const filtered = isFiltered(filter);
  const looks = query.trim() !== "" || filtered;
  // Helpers are in the one that they work for, until the user looks for something.
  const folded = foldHelpers(sessions, servers);
  const groups = groupSessions(looks ? sessions : folded.sessions, query, filter);
  const searching = query.trim() !== "" || filter.state === "settled" || filter.state === "snoozed";
  return (
    <section className="list" data-testid="sessions" inert={covered}>
      <header>
        {finding ? (
          <label className="find">
            <Icon name="search" />
            <input type="text" autoFocus={query === ""} placeholder="Search" aria-label="Search sessions" data-testid="search-sessions" defaultValue={query} autoComplete="off" autoCorrect="off" spellCheck={false} enterKeyHint="search" onInput={(event) => look({ query: event.currentTarget.value })} />
            <button type="button" className="icon" aria-label="End the search" data-testid="search-close" onClick={() => { look({ query: "" }); setFinding(false); }}><Icon name="close" size={20} /></button>
          </label>
        ) : (
          <>
            <h1>Sessions</h1>
            <p>{link === "connecting" && <Updating />}</p>
            <Problems />
            <button type="button" className="icon" aria-label="Search" data-testid="search-open" onClick={() => setFinding(true)}><Icon name="search" size={20} /></button>
          </>
        )}
        <FilterMenu sessions={sessions} filter={filter} change={(next) => look({ filter: next })} />
        {!finding && <button type="button" className="icon" aria-label="This phone" data-testid="menu" onClick={() => change({ menu: true })}><Icon name="more" size={20} /></button>}
      </header>
      {filtered && <FilterLine filter={filter} clear={() => look({ filter: {} })} />}
      <Unreachable />
      <div className="scroll">
        {offer && !looks && (
          <aside className="offer" data-testid="offer">
            <p>Add ADE to your Home Screen, and it opens like an app. {!canInstall && "In your browser's menu, choose Add to Home screen or Add to phone."}</p>
            <div>
              {canInstall && <button type="button" className="primary" data-testid="install" onClick={install}>Add</button>}
              <button type="button" className="quiet-button" data-testid="offer-close" onClick={closeOffer}>{canInstall ? "Not now" : "OK"}</button>
            </div>
          </aside>
        )}
        {GROUPS.map(([name, title]) => <Group key={name} name={name} title={title} sessions={groups[name]} working={folded.working} searching={searching} />)}
        {looks && GROUPS.every(([name]) => groups[name].length === 0) && <p className="empty" data-testid="nothing-found">Nothing found</p>}
        {!looks && link === "connected" && sessions.length === 0 && <p className="empty">No sessions yet. Start the first one on your computer.</p>}
      </div>
      <button type="button" className="fab" aria-label="New session" data-testid="new" onClick={openForm}><Icon name="plus" size={24} /></button>
    </section>
  );
}

/** Only while a server has a problem that the user did not dismiss. */
function Problems() {
  const found = useProblems();
  const [open, setOpen] = useState(false);
  // A later one shows its sign first.
  useEffect(() => {
    if (found.length === 0) setOpen(false);
  }, [found.length === 0]);
  if (found.length === 0) return null;
  return (
    <>
      <button type="button" className={`icon problem-sign is-${found[0]!.problem.level}`} aria-label={signWords(found)} data-testid="problems-open" onClick={() => setOpen(true)}><Icon name="alert" size={20} /></button>
      {open && <Dialog name="problems-dialog" title={found.length === 1 ? "A server has a problem" : "Problems of your servers"} about="" close={() => setOpen(false)}><ProblemCards found={found} /></Dialog>}
    </>
  );
}
