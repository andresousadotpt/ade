import type { Session } from "@ade/client";
import { useState, useSyncExternalStore } from "react";
import { AboveComposer } from "../src/above-composer.tsx";
import { getNow, subscribeNow } from "../src/clock.ts";
import { Composer } from "../src/composer.tsx";
import { client, useConnected, useServer } from "../src/core.ts";
import { showHidden } from "../src/hidden-characters.ts";
import { Icon } from "../src/icons.tsx";
import { Menu } from "../src/menu.tsx";
import { awayStatus, serverName } from "../src/server-words.ts";
import { canSettle, canSnooze, counts } from "../src/session-list.ts";
import { SnoozeDialog } from "../src/snooze.tsx";
import { Transcript } from "../src/transcript.tsx";
import { computer, goBack, openChanges } from "./app.ts";
import { Unreachable, Updating, useLink } from "./freshness.tsx";
import { OpenCard } from "./open-card.tsx";

export function Chat({ sessionId, covered }: { sessionId: string; covered: boolean }) {
  const session = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId));
  const current = useSyncExternalStore(client.subscribeRequests, () => client.canAnswer(sessionId));
  const links = [useLink(), useLink(sessionId)];
  const updating = !links.includes("unreachable") && !current;
  return (
    <section className="chat" data-testid="chat" inert={covered}>
      <header>
        <button type="button" className="icon" aria-label="Back to sessions" data-testid="back" onClick={goBack}><Icon name="back" size={20} /></button>
        <div>
          <h1>{session && showHidden(session.title).text}</h1>
          <p>{updating ? <Updating /> : session && <Where session={session} />}</p>
        </div>
        {session && <More session={session} />}
      </header>
      <Unreachable sessionId={sessionId} />
      <Transcript />
      <AboveComposer sessionId={sessionId} />
      <OpenCard sessionId={sessionId} />
      <Composer sessionId={sessionId} />
    </section>
  );
}

/** The server and the branch. While the server is away, that is more important than the branch. */
function Where({ session }: { session: Session }) {
  const server = useServer(session.id);
  const away = useSyncExternalStore(subscribeNow, () => awayStatus(server, getNow())?.toLowerCase());
  return <>{serverName(server) || computer}, {away ?? showHidden(session.branch ?? session.project).text}</>;
}

/** What is rare. All of it is also on the computer. */
function More({ session }: { session: Session }) {
  const { id, changes, settled, live } = session;
  const waits = useSyncExternalStore(client.subscribeRequests, () => client.waiting(id).messages.length > 0);
  const ended = useSyncExternalStore(client.onFrame, () => client.turnEnded(id));
  const connected = useConnected(id);
  const [snoozing, setSnoozing] = useState(false);
  const changed = changes !== null && changes.files > 0;
  // A session from a test has neither.
  if (!changed && !live && !settled) return null;
  const may = canSettle(session, waits, ended, true);
  return (
    <>
    <Menu button={<Icon name="more" size={20} />} label="More" testId="more" className="icon" end>
      {(close) => (
        <div role="menu" aria-label="Session" className="menu-items">
          {changed && <button type="button" role="menuitem" data-testid="see-all-changes" onClick={() => { close(); openChanges(); }}><Icon name="changes" /><span>See changes</span><span className="counts">{counts(changes) || changes.files}</span></button>}
          {canSnooze(session) && (
            <button type="button" role="menuitem" data-testid="snooze" disabled={!connected} onClick={() => { close(); if (session.snoozed) void client.snooze(id, null); else setSnoozing(true); }}>
              <Icon name="clock" /><span>{session.snoozed ? "Wake" : "Snooze"}</span>
            </button>
          )}
          {(live || settled) && (
            <button type="button" role="menuitem" data-testid="settle" disabled={!may || !connected} onClick={() => { close(); void client.settle(id, !settled); }}>
              <Icon name={settled ? "back" : "check"} /><span>{settled ? "Move out of Settled" : "Settle"}{!may && <small>When nothing goes on in it</small>}</span>
            </button>
          )}
        </div>
      )}
    </Menu>
    {snoozing && <SnoozeDialog sessionId={id} close={() => setSnoozing(false)} />}
    </>
  );
}
