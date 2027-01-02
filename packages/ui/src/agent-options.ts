import type { AgentOption } from "@ade/client";
import { useEffect, useState } from "react";
import { withChosen, type Chosen } from "./agent-choices.ts";
import { client } from "./core.ts";

const NONE: AgentOption[] = [];

/** What an agent offered the last time. */
export function useOffered(server: string, agent: string, connected: boolean): AgentOption[] {
  const [known, setKnown] = useState<{ server: string; agent: string; options: AgentOption[] }>();
  useEffect(() => {
    if (!connected || agent === "") return;
    let on = true;
    client.server(server)?.options.ofAgent(agent).then((options) => on && setKnown({ server, agent, options }), (error: unknown) => console.warn("options", error));
    return () => void (on = false);
  }, [server, agent, connected]);
  return known?.agent === agent && known.server === server ? known.options : NONE;
}

export const useAgentOptions = (server: string, agent: string, connected: boolean, chosen: Chosen): AgentOption[] => withChosen(useOffered(server, agent, connected), chosen);
