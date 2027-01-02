import type { AgentOption } from "@ade/client";

// What a session begins with, from what its agent offered the last time.

export type Chosen = Record<string, string>;

/** With the user's choices for this session in it. */
export function withChosen(known: AgentOption[], chosen: Chosen): AgentOption[] {
  const model = known.find(({ category }) => category === "model");
  const other = model !== undefined && (chosen[model.id] ?? model.value) !== model.value;
  // Another model can have other efforts. Nobody knows them before it runs, so they are only there when they are chosen.
  return known.filter((option) => option === model || !other || option.id in chosen).map((option) => (option.id in chosen ? { ...option, value: chosen[option.id]! } : option));
}

/** Another model can have other efforts, so the rest of what was chosen is over. */
export const pickOption = (options: AgentOption[], chosen: Chosen, id: string, value: string): Chosen =>
  options.find((option) => option.id === id)?.category === "model" ? { [id]: value } : { ...chosen, [id]: value };

/** What the agent still offers of this. The server refuses the rest. */
export const offeredOf = (known: readonly AgentOption[], wanted: Chosen): Chosen =>
  Object.fromEntries(Object.entries(wanted).filter(([id, value]) => known.some((option) => option.id === id && option.choices.some((choice) => choice.value === value))));
