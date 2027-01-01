import type { Agent } from "@ade/client";
import { useSyncExternalStore } from "react";
import { client } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";

/** Undefined while the server has not said which agents it has, and for an agent that it does not know any more. */
export const useAgent = (id: string | undefined): Agent | undefined =>
  useSyncExternalStore(client.subscribeAgents, () => client.agents()?.find((agent) => agent.id === id));

/**
 * The icon comes from a file of the user's agents, so nobody checked it. An <img> runs nothing that is in
 * it. Without an icon, this is the first letter of the name.
 */
export function AgentIcon({ name, icon, size = 16 }: { name: string; icon: string | null | undefined; size?: number }) {
  const label = showHidden(name).text;
  if (icon?.startsWith("data:image/svg+xml")) return <img className="agent" src={icon} alt={label} title={label} width={size} height={size} draggable={false} />;
  return <span className="agent" role="img" aria-label={label} title={label} style={{ width: size, height: size }}>{[...label][0]?.toUpperCase()}</span>;
}
