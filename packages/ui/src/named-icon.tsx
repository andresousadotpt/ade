import { serverOf } from "@ade/client";
import { AgentIcon, useAgent } from "./agent-icon.tsx";
import { serverByKey, useServers } from "./core.ts";
import { idOn } from "./helper-words.ts";
import { Icon } from "./icons.tsx";
import type { Target } from "./names.ts";

/** The logo of an agent, also for its models, or a computer. `name` is for an agent that this app does not know. */
export function NamedIcon({ sessionId, target, name, size = 16 }: { sessionId: string; target: Target; name: string; size?: number }) {
  const servers = useServers();
  const server = target.server === undefined ? serverByKey(serverOf(sessionId)) : servers.find(({ id }) => id === target.server);
  const agent = useAgent(target.agent, server ? idOn(server.key, "") : undefined);
  if (target.agent === undefined) return <Icon name={server?.key === "" ? "laptop" : "server"} size={size} />;
  return <AgentIcon name={agent?.name ?? name} icon={agent?.icon} size={size} />;
}
