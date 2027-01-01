import { useSyncExternalStore } from "react";
import { AgentIcon, useAgent } from "./agent-icon.tsx";
import { client, entry, useConnected, useServers } from "./core.ts";
import { askerOf, workingFor } from "./helper-words.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { Status } from "./session-row.tsx";
import type { Session } from "@ade/client";

const shown = (text: string) => showHidden(text).text;

/** Above the field for messages: for whom this agent works, and who works for it. */
export function HelperStrip({ sessionId }: { sessionId: string }) {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const servers = useServers();
  const connected = useConnected(sessionId);
  const session = sessions.find(({ id }) => id === sessionId);
  const above = session && askerOf(session, servers);
  const asker = above === undefined ? undefined : sessions.find(({ id }) => id === above);
  const working = workingFor(sessionId, sessions, servers);
  if (!asker && working.length === 0) return null;
  return (
    <section className="helpers" aria-label="Agents that work together" data-testid="helpers">
      {asker && (
        <div className="helper-line" data-testid="works-for">
          <Icon name="bot" /><span className="cut">Works for <b>{shown(asker.title)}</b></span>
          {entry.openSession && <button type="button" className="secondary" data-testid="open-asker" onClick={() => entry.openSession!(asker.id)}><Icon name="back" size={14} />Go back</button>}
        </div>
      )}
      {working.length > 0 && (
        <>
          <div className="helper-line">
            <Icon name="bot" /><span className="cut">{working.length === 1 ? "1 helper works" : `${working.length} helpers work`} for this session</span>
            <button type="button" className="secondary" data-testid="stop-helpers" title="Stops this agent and all of its helpers" disabled={!connected} onClick={() => client.stopTurn(sessionId)}>Stop all</button>
          </div>
          <ul>{working.map((helper) => <HelperRow key={helper.id} helper={helper} />)}</ul>
        </>
      )}
    </section>
  );
}

function HelperRow({ helper }: { helper: Session }) {
  const agent = useAgent(helper.agent, helper.id);
  return (
    <li data-testid="helper-row" data-name={helper.title}>
      <AgentIcon name={agent?.name ?? helper.agent} icon={agent?.icon} /><span className="cut">{shown(helper.title)}</span><Status session={helper} />
      {entry.openSession && <button type="button" className="secondary" data-testid="helper-row-open" aria-label={`Open ${shown(helper.title)}`} onClick={() => entry.openSession!(helper.id)}>Open</button>}
    </li>
  );
}
