import type { CardRow } from "@ade/client";
import { useSyncExternalStore } from "react";
import { useAgent } from "./agent-icon.tsx";
import { client } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";

/** The oldest thing that waits for the user, other than an approval. Another one takes its place only when it is gone. */
export const useCard = (sessionId: string): CardRow | undefined => useSyncExternalStore(client.onFrame, () => client.card(sessionId));

/** The name of the agent that works in a session. */
export function useAgentName(sessionId: string): string {
  const id = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId)?.agent);
  const agent = useAgent(id, sessionId);
  return showHidden(agent?.name ?? id ?? "The agent").text;
}
