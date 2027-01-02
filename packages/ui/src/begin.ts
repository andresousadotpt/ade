import type { AgentOption, ModelRun } from "@ade/client";
import { offeredOf, withChosen } from "./agent-choices.ts";
import { useOffered } from "./agent-options.ts";
import { client } from "./core.ts";
import { readBegin, settingOf } from "./shared-values.ts";
import { useSetting } from "./synced.ts";

/** How a session begins: as the user chose in the form, or else as the settings say. A setup brings its own. `chosen` is what goes to the server. */
export function useBegin(server: string, agent: string, connected: boolean, picked: Record<string, string>, setup = false): { options: AgentOption[]; chosen: Record<string, string> } {
  const offered = useOffered(server, agent, connected);
  const saved = readBegin(useSetting(`agents/${agent}`));
  const chosen = setup || Object.keys(picked).length > 0 ? picked : offeredOf(offered, saved);
  return { options: withChosen(offered, chosen), chosen };
}

const offers = async (server: string, agent: string): Promise<AgentOption[]> => (await client.server(server)?.options.ofAgent(agent).catch(() => [])) ?? [];

/** The same for a model that is not drawn here: what goes to the server. */
export async function beginOf(server: string, { agent, options }: ModelRun): Promise<ModelRun> {
  if (Object.keys(options).length > 0) return { agent, options };
  const offered = await offers(server, agent);
  return { agent, options: offeredOf(offered, readBegin(settingOf(client.shared()?.items, `agents/${agent}`)?.content)) };
}

/** With what the agent uses without a choice, to find out whether two do the same work. */
export async function wholeOf(server: string, run: ModelRun): Promise<ModelRun> {
  const [{ agent, options }, offered] = await Promise.all([beginOf(server, run), offers(server, run.agent)]);
  return { agent, options: { ...Object.fromEntries(offered.filter(({ value }) => value !== "").map(({ id, value }) => [id, value])), ...options } };
}
