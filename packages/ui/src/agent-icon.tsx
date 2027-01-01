import type { Agent } from "@ade/client";
import { useSyncExternalStore } from "react";
import { client } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";

/** An agent of the server of a session. Undefined while that server has not said which agents it has, and for one that it does not know any more. */
export const useAgent = (id: string | undefined, sessionId: string | undefined): Agent | undefined =>
  useSyncExternalStore(client.subscribeAgents, () => client.agents(sessionId)?.find((agent) => agent.id === id));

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
