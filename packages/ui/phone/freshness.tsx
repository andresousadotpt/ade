import { useSyncExternalStore } from "react";
import { client, useServer } from "../src/core.ts";
import { awayWords } from "../src/server-words.ts";
import { unreachable } from "./app.ts";

export const useLink = (sessionId?: string) => useSyncExternalStore(client.subscribeConnected, () => client.link(sessionId));

/** This computer is the way to all others, so without it there is nothing else to say. */
export function Unreachable({ sessionId }: { sessionId?: string }) {
  const server = useServer(sessionId);
  const words = useLink() === "unreachable" ? unreachable
    : server !== undefined && server.key !== "" && (server.state === "offline" || server.state === "refused") ? `${awayWords(server)}.` : undefined;
  return words === undefined ? null : <p className="unreachable" role="status" data-testid="freshness">{words}</p>;
}
/** In a place that is always there: after each sleep it shows for a moment, and nothing may move for that. */
export const Updating = () => <span role="status" data-testid="freshness">Updating…</span>;
