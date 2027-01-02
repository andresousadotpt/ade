import type { AgentOption } from "@ade/client";
import { offeredOf, withChosen } from "./agent-choices.ts";
import { useOffered } from "./agent-options.ts";
import { readBegin } from "./shared-values.ts";
import { useSetting } from "./synced.ts";

/** How a session begins: as the user chose in the form, or else as the settings say. A setup brings its own. `chosen` is what goes to the server. */
export function useBegin(server: string, agent: string, connected: boolean, picked: Record<string, string>, setup = false): { options: AgentOption[]; chosen: Record<string, string> } {
  const offered = useOffered(server, agent, connected);
  const saved = readBegin(useSetting(`agents/${agent}`));
  const chosen = setup || Object.keys(picked).length > 0 ? picked : offeredOf(offered, saved);
  return { options: withChosen(offered, chosen), chosen };
}
