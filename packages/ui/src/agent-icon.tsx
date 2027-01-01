import type { Agent } from "@ade/client";
import { useSyncExternalStore } from "react";
import { client } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";

/** Lucide's link, as the icon of the sessions that another server uses. */
const LINK = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>')}`;
/** Such a session has no agent. What works there is the other server, so its name stands in that place. */
const servers = new Map<string, Agent>();
function linkedAs(id: string | undefined, sessionId: string | undefined): Agent | undefined {
  const name = id === LINKED ? client.sessions().find((session) => session.id === sessionId)?.link?.name : undefined;
  if (name === undefined) return undefined;
  if (!servers.has(name)) servers.set(name, { id: LINKED, name, icon: LINK });
  return servers.get(name);
}
const LINKED = "ade-link";

/** An agent of the server of a session. Undefined while that server has not said which agents it has, and for one that it does not know any more. */
export const useAgent = (id: string | undefined, sessionId: string | undefined): Agent | undefined =>
  useSyncExternalStore(client.subscribeAgents, () => linkedAs(id, sessionId) ?? client.agents(sessionId)?.find((agent) => agent.id === id));

/** An icon of one color, as the registry of agents wants them. In an <img> it would always be black. */
const isMark = (icon: string) => icon.includes("currentColor") && /^data:image\/svg\+xml,[\w%.~-]+$/.test(icon);

/**
 * The icon comes from a file of the user's agents, so nobody checked it. An <img> runs nothing that is in
 * it. Without an icon, this is the first letter of the name.
 */
export function AgentIcon({ name, icon, size = 16 }: { name: string; icon: string | null | undefined; size?: number }) {
  const label = showHidden(name).text;
  if (icon && isMark(icon)) return <span className="agent agent-mark" role="img" aria-label={label} title={label} style={{ width: size, height: size, maskImage: `url("${icon}")` }} />;
  if (icon?.startsWith("data:image/svg+xml")) return <img className="agent" src={icon} alt={label} title={label} width={size} height={size} draggable={false} />;
  return <span className="agent" role="img" aria-label={label} title={label} style={{ width: size, height: size }}>{[...label][0]?.toUpperCase()}</span>;
}
