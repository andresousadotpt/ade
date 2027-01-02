import { memo, useSyncExternalStore } from "react";
import { AgentIcon, useAgent } from "./agent-icon.tsx";
import { isMac, openCompare, openFind, openSnooze } from "./app.ts";
import { copyText } from "./copy.ts";
import { client, entry, useServer, useSession } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { requestWords } from "./proposal-words.ts";
import { serverName } from "./server-words.ts";
import { canSettle, canSnooze } from "./session-list.ts";
import { membersOf } from "./several.ts";

export const ChatHeader = memo(function ChatHeader({ sessionId }: { sessionId: string | undefined }) {
  const session = useSession(sessionId);
  const server = useServer(sessionId);
  const agent = useAgent(session?.agent, sessionId);
  const waits = useSyncExternalStore(client.subscribeRequests, () => sessionId !== undefined && client.waiting(sessionId).messages.length > 0);
  const ended = useSyncExternalStore(client.onFrame, () => sessionId !== undefined && client.turnEnded(sessionId));
  if (!session) return <header className="panel-header" />;
  const { id, title, branch, project, folder, settled } = session;
  return (
    <header className="panel-header">
      <AgentIcon name={agent?.name ?? session.agent} icon={agent?.icon} />
      <h1>{showHidden(title).text}</h1>
      <p>{serverName(server)}, <span className="code-order">{showHidden(branch ?? project).text}</span>{session.setup && <span data-testid="session-setup" title="The saved setup that it began with">, {showHidden(session.setup).text}</span>}</p>
      {session.guarded && <span className="guarded" data-testid="guarded" title="This session has text that other people wrote. Each yes counts once"><Icon name="shield" /><span>Asks before commands</span></span>}
      {session.several && <CompareButton group={session.several.id} />}
      {session.live && folder && !session.link && entry.commands?.(id)}
      <Menu button={<Icon name="more" />} label="More" testId="more" className="icon-button">
        {(close) => (
          <div role="menu" aria-label="Session" className="menu-items">
            <button type="button" role="menuitem" data-testid="find-open" onClick={() => { close(); openFind(); }}><span>Find in session</span><small>{isMac ? "⌘F" : "Ctrl+F"}</small></button>
            {session.live && session.changes && entry.openRequest && <button type="button" role="menuitem" data-testid="request-menu" onClick={() => { close(); entry.openRequest!({ sessionId: id }); }}>{requestWords(session)}</button>}
            {entry.watchItem?.(id, close)}
            {session.live && !session.link && !session.asker && entry.saveSetup && <button type="button" role="menuitem" data-testid="setup-of-session" onClick={() => { close(); entry.saveSetup!(id); }}>Save as a setup</button>}
            {canSnooze(session) && (session.snoozed
              ? <button type="button" role="menuitem" data-testid="wake-menu" onClick={() => { close(); void client.snooze(id, null); }}>Wake</button>
              : <button type="button" role="menuitem" data-testid="snooze" onClick={() => { close(); openSnooze(id); }}>Snooze</button>)}
            {canSettle(session, waits, ended) && (
              <button type="button" role="menuitem" data-testid="settle" onClick={() => { close(); void client.settle(id, !settled); }}>{settled ? "Move out of Settled" : "Settle"}</button>
            )}
            {folder && <button type="button" role="menuitem" data-testid="copy-folder" onClick={() => { copyText(folder); close(); }}>Copy folder path</button>}
          </div>
        )}
      </Menu>
    </header>
  );
});

/** To the page with all models that got this task. */
function CompareButton({ group }: { group: string }) {
  const count = useSyncExternalStore(client.subscribeSessions, () => membersOf(client.sessions(), group).length);
  return count > 1 && <button type="button" className="secondary with-icon compare-models" data-testid="compare-models" onClick={() => openCompare(group)}><Icon name="compare" />Compare {count} models</button>;
}
