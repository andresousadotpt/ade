import { memo, useEffect, useSyncExternalStore } from "react";
import { AgentIcon, useAgent } from "./agent-icon.tsx";
import { client } from "./core.ts";
import { ModelMenu } from "./model-menu.tsx";

const NONE: [] = [];

/** The model of a session, in its composer. Nothing is here when the agent offers no choices. */
export const Model = memo(function Model({ sessionId }: { sessionId: string }) {
  const options = useSyncExternalStore(client.subscribeRequests, () => client.options.get(sessionId)) ?? NONE;
  const connected = useSyncExternalStore(client.subscribeConnected, client.isConnected);
  const model = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId)?.model);
  const agentId = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId)?.agent);
  const agent = useAgent(agentId);
  useEffect(() => {
    if (connected && !client.options.get(sessionId)) void client.options.load(sessionId);
  }, [sessionId, connected]);
  if (options.length === 0 && !model) return null;
  return (
    <ModelMenu
      options={options} model={model} disabled={!connected} icon={<AgentIcon name={agent?.name ?? agentId ?? ""} icon={agent?.icon} />}
      pick={(optionId, value) => client.setOption(sessionId, optionId, value)}
    />
  );
});
