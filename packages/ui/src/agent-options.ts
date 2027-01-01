import type { AgentOption } from "@ade/client";
import { useEffect, useState } from "react";
import { client } from "./core.ts";

const NONE: AgentOption[] = [];

/** What an agent offered the last time, with the user's choices for this session in it. */
export function useAgentOptions(server: string, agent: string, connected: boolean, chosen: Record<string, string>): AgentOption[] {
  const [known, setKnown] = useState<{ server: string; agent: string; options: AgentOption[] }>();
  useEffect(() => {
    if (!connected || agent === "") return;
    let on = true;
    client.server(server)?.options.ofAgent(agent).then((options) => on && setKnown({ server, agent, options }), (error: unknown) => console.warn("options", error));
    return () => void (on = false);
  }, [server, agent, connected]);
  if (known?.agent !== agent || known.server !== server) return NONE;
  const model = known.options.find(({ category }) => category === "model");
  const other = model !== undefined && (chosen[model.id] ?? model.value) !== model.value;
  // Another model can have other efforts. Nobody knows them before it runs, so they are not offered then.
  return known.options.filter((option) => option === model || !other).map((option) => (option.id in chosen ? { ...option, value: chosen[option.id]! } : option));
}

/** Another model can have other efforts, so the rest of what was chosen is over. */
export const pickOption = (options: AgentOption[], chosen: Record<string, string>, id: string, value: string): Record<string, string> =>
  options.find((option) => option.id === id)?.category === "model" ? { [id]: value } : { ...chosen, [id]: value };
