import { serverOf, type Session } from "@ade/client";
import { useEffect, useMemo, useSyncExternalStore } from "react";
import { AgentIcon, useAgent } from "./agent-icon.tsx";
import { openSession } from "./app.ts";
import { familyOf } from "./beside.ts";
import { askFor } from "./composer-text.ts";
import { client, serverByKey, useConnected, useServer, useServers } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { nameItems } from "./names.ts";
import { NamedIcon } from "./named-icon.tsx";
import { serverName } from "./server-words.ts";
import { Status } from "./session-row.tsx";
import { keyOfItem } from "./suggest.ts";

const shown = (text: string) => showHidden(text).text;

/** Everyone who works on this session. From the mockup 12. */
export default function Agents({ sessionId }: { sessionId: string }) {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const servers = useServers();
  const family = useMemo(() => familyOf(sessionId, sessions, servers), [sessionId, sessions, servers]);
  return (
    <section className="agents" data-testid="agents" aria-label="Agents">
      <header className="panel-header">
        <h2>Agents</h2>
        <p />
        <Add sessionId={sessionId} />
      </header>
      <ul>{family.map((session, i) => <Member key={session.id} session={session} open={session.id === sessionId} leads={i === 0 && family.length > 1} />)}</ul>
      {family.length < 2 && <p className="note">When the agent hands a part of the work to another one, you see it here.</p>}
    </section>
  );
}

function Member({ session, open, leads }: { session: Session; open: boolean; leads: boolean }) {
  const agent = useAgent(session.agent, session.id);
  const server = useServer(session.id);
  const name = agent?.name ?? session.agent;
  return (
    <li>
      <button type="button" className="helper-head" data-testid="member" aria-current={open || undefined} title={shown(session.title)} onClick={() => openSession(session.id)}>
        <AgentIcon name={name} icon={agent?.icon} />
        <span className="helper-words"><b>{shown(session.title)}</b><small>{leads && "Lead, "}{shown(session.model ?? name)} on {serverName(server)}</small></span>
        <Status session={session} />
        <Icon name="right" />
      </button>
    </li>
  );
}

/** Whom the agent of this session can ask. It gives out the work itself, so a choice only begins the message. */
function Add({ sessionId }: { sessionId: string }) {
  const connected = useConnected(sessionId);
  const servers = useServers();
  const session = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find(({ id }) => id === sessionId));
  const names = useSyncExternalStore(client.subscribeRequests, () => client.names(sessionId));
  useEffect(() => { if (connected) void client.loadNames(sessionId); }, [sessionId, connected]);
  const items = nameItems(names, serverByKey(serverOf(sessionId)), servers).filter(({ target }) => target.agent !== undefined);
  if (!session?.live || session.link || items.length === 0) return null;
  return (
    <Menu button={<Icon name="plus" />} label="Ask another agent" testId="add-agent" className="icon-button" end>
      {(close) => (
        <div role="menu" aria-label="Ask another agent" className="menu-items">
          {items.map((item) => (
            <button key={keyOfItem(item)} type="button" role="menuitem" data-testid="add-agent-choice" data-away={item.away || undefined} onClick={() => { close(); askFor(sessionId, item); }}>
              <NamedIcon sessionId={sessionId} target={item.target} name={item.name} /><span>{item.name}<small>{item.more}{item.away && ", no answer"}</small></span>
            </button>
          ))}
        </div>
      )}
    </Menu>
  );
}
