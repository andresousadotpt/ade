import { serverOf } from "@ade/client";
import { memo, useEffect, useSyncExternalStore } from "react";
import { useAgent } from "./agent-icon.tsx";
import { client, useConnected } from "./core.ts";
import { ModelPicker } from "./model-picker.tsx";

const NONE: [] = [];

/** The model of a session, in its composer. Nothing is here when the agent offers no choices. */
export const Model = memo(function Model({ sessionId }: { sessionId: string }) {
  const options = useSyncExternalStore(client.subscribeRequests, () => client.options(sessionId)) ?? NONE;
  const connected = useConnected(sessionId);
  const model = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId)?.model);
  const agentId = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId)?.agent);
  const agent = useAgent(agentId, sessionId);
  useEffect(() => {
    if (connected && !client.options(sessionId)) void client.loadOptions(sessionId);
  }, [sessionId, connected]);
  if (options.length === 0 && !model) return null;
  return (
    <ModelPicker
      testId="model" end options={options} name={model ?? ""} disabled={!connected} server={serverOf(sessionId)}
      agent={{ id: agentId ?? "", name: agent?.name ?? agentId ?? "", icon: agent?.icon ?? null }}
      pick={(optionId, value) => client.setOption(sessionId, optionId, value)}
    />
  );
});
