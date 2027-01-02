import type { Session } from "@ade/client";
import { memo, useEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent } from "react";
import { isMac, newSessionForm, openCompare, openSession } from "./app.ts";
import { client, useServers } from "./core.ts";
import { foldHelpers } from "./helper-words.ts";
import { Icon } from "./icons.tsx";
import { FilterLine, FilterMenu, isFiltered } from "./session-filter.tsx";
import { groupSessions, isSnoozed, needsUser, type Filter } from "./session-list.ts";
import { SessionRow, SeveralRow } from "./session-row.tsx";
import { foldSeveral } from "./several.ts";

/** The list can go away and come back, and then it is the same one. */
let kept: Filter = {};

/** The list on the left. It is drawn apart from the chat and the composer. */
export const Sessions = memo(function Sessions({ openId, creating, compare }: { openId: string | undefined; creating: boolean; /** The group that is on its page. */ compare: string | undefined }) {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState(kept);
  const limit = (next: Filter) => setFilter((kept = next));
  // The server that it was limited to can be gone.
  useEffect(() => client.subscribeServers(() => { if (kept.server !== undefined && !client.server(kept.server)) limit({ ...kept, server: undefined }); }), []);
  const filtered = isFiltered(filter);
  const field = useRef<HTMLInputElement>(null);
  const servers = useServers();
  // Helpers are in the one that they work for, until the user looks for something.
  const folded = foldHelpers(sessions, servers);
  const looks = query.trim() !== "" || filtered;
  const several = foldSeveral(folded.sessions);
  const groups = groupSessions(looks ? sessions : several.sessions, query, filter);
  const shownId = openId === undefined || looks ? openId : folded.top(openId);
  const waiting = folded.sessions.filter((s) => needsUser(s) && !s.settled && !isSnoozed(s)).length;
  const onScreen = creating || compare !== undefined ? undefined : shownId;
  const row = (session: Session) => {
    const group = looks ? undefined : several.groups.get(session.id);
    return group
      ? <SeveralRow key={group.id} group={group} open={group.id === compare && !creating} openId={onScreen} pick={openSession} compare={openCompare} />
      : <SessionRow key={session.id} session={session} open={session.id === onScreen} pick={openSession} helpers={folded.working.get(session.id)} />;
  };
  const found = Object.values(groups).some((group) => group.length > 0);
  const keyDown = (event: KeyboardEvent) => {
    if (event.key !== "Escape" || event.nativeEvent.isComposing) return;
    event.preventDefault();
    field.current!.value = "";
    setQuery("");
  };
  return (
    <nav className="sessions" aria-label="Sessions">
      <div className="sessions-header">
        <label>
          <Icon name="search" />
          <input ref={field} type="text" placeholder="Search" aria-label="Search sessions" data-testid="search-sessions" spellCheck={false} autoComplete="off" onInput={(event) => setQuery(event.currentTarget.value)} onKeyDown={keyDown} />
        </label>
        <FilterMenu sessions={sessions} filter={filter} change={limit} />
        <button
          type="button" className="icon-button" data-testid="new-session" aria-label="New session" aria-pressed={creating} aria-keyshortcuts={isMac ? "Meta+N" : "Control+N"}
          title={`New session  ${isMac ? "⌘N" : "Ctrl+N"}`} onClick={newSessionForm}
        >
          <Icon name="plus" />
        </button>
      </div>
      <p className="only-read" role="status" data-testid="needs-you">{waiting > 0 && `${waiting} ${waiting === 1 ? "needs" : "need"} you`}</p>
      {filtered && <FilterLine filter={filter} clear={() => limit({})} />}
      <div className="session-list">
        {groups.needs_you.map(row)}
        {groups.done.map(row)}
        {!found && (query.trim() !== "" || filtered) && <p className="note">Nothing found</p>}
        <div className="session-space" />
        <Group name="working" title="Working" sessions={groups.working} row={row} opened />
        <Group name="snoozed" title="Snoozed" sessions={groups.snoozed} row={row} opened={false} searching={query.trim() !== "" || filter.state === "snoozed"} />
        <Group name="settled" title="Settled" sessions={groups.settled} row={row} opened={false} searching={query.trim() !== "" || filter.state === "settled"} />
      </div>
    </nav>
  );
});

function Group({ name, title, sessions, row, opened, searching = false }: { name: string; title: string; sessions: Session[]; row: (session: Session) => React.ReactNode; opened: boolean; searching?: boolean }) {
  const [open, setOpen] = useState(opened);
  if (sessions.length === 0) return null;
  const shown = open || searching;
  return (
    <section aria-label={title} data-testid={`group-${name}`}>
      <button type="button" className="group-title" aria-expanded={shown} onClick={() => setOpen(!shown)}>
        {title}<span>{sessions.length}</span><Icon name={shown ? "down" : "right"} />
      </button>
      {shown && sessions.map(row)}
    </section>
  );
}
