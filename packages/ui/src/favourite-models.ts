import type { AgentOption } from "@ade/client";

/** A model that the user marked with a star. Names come from the agent each time, because they can change. */
export type Favourite = { agent: string; option: string; value: string };
const KEY = "ade:favourite-models";
const MOST = 50;

const isText = (value: unknown): value is string => typeof value === "string" && value !== "" && value.length <= 500;
const same = (a: Favourite, b: Favourite) => a.agent === b.agent && a.option === b.option && a.value === b.value;

export function readFavourites(text: string | null): Favourite[] {
  try {
    const all: unknown = JSON.parse(text ?? "[]");
    if (!Array.isArray(all)) return [];
    return all.filter((one): one is Favourite => one !== null && typeof one === "object" && isText(one.agent) && isText(one.option) && isText(one.value)).slice(0, MOST);
  } catch {
    return [];
  }
}

let favourites: Favourite[] | undefined;
const listeners = new Set<() => void>();
export const getFavourites = (): Favourite[] => (favourites ??= readFavourites(localStorage.getItem(KEY)));
export const subscribeFavourites = (listener: () => void): (() => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
export const isFavourite = (one: Favourite): boolean => getFavourites().some((other) => same(one, other));
export const turned = (all: Favourite[], one: Favourite): Favourite[] => (all.some((other) => same(one, other)) ? all.filter((other) => !same(one, other)) : [...all, one].slice(-MOST));
export function toggleFavourite(one: Favourite): void {
  favourites = turned(getFavourites(), one);
  localStorage.setItem(KEY, JSON.stringify(favourites));
  for (const listener of listeners) listener();
}

/** One model in the list, with the agent that offers it. */
export type Model = { agent: string; option: AgentOption; choice: AgentOption["choices"][number] };

/** So many are there before "Show more". */
export const FEW = 7;
/** The first ones, and always the chosen one. A search looks at all of them. */
export function shownModels(models: Model[], chosen: (model: Model) => boolean, all: boolean): Model[] {
  // One more is no longer than the words "Show more".
  if (all || models.length <= FEW + 1) return models;
  return models.filter((model, i) => i < FEW || chosen(model));
}
export const fits = ({ choice }: Model, wanted: string): boolean => `${choice.group ?? ""} ${choice.name} ${choice.description}`.toLowerCase().includes(wanted);
