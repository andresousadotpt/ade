import { checkFavourites, favourites } from "./favourite-models.ts";
import type { IconName } from "./icons.tsx";
import type { KeptSetting } from "./kept-setting.ts";
import { linksView } from "./links-view.ts";
import { notifications } from "./news.ts";
import { setTextSize, TEXT_SIZES, textSize } from "./text-size.ts";
import { THOUGHTS, thoughts } from "./thoughts.ts";
import { clampWidth, sideWidth } from "./tools.ts";

// The settings of this computer that the user can sync with the others. docs/settings.md is the contract.

/** `check`: what is taken from another computer. Undefined when it isn't such a setting. */
export type Personal = { name: string; title: string; icon: IconName; get: () => unknown; set: (content: unknown) => void; subscribe: (listener: () => void) => () => void; check: (content: unknown) => unknown; words: (content: unknown) => string };

function personal<T>(name: string, title: string, icon: IconName, kept: KeptSetting<T>, check: (content: unknown) => T | undefined, words: (value: T) => string, set = kept.set): Personal {
  return { name, title, icon, get: kept.get, set: (content) => set(content as T), subscribe: kept.subscribe, check, words: (content) => words(content as T) };
}
const oneOf = <T,>(all: readonly T[]) => (content: unknown): T | undefined => all.find((one) => one === content);

export const PERSONAL: readonly Personal[] = [
  personal("text-size", "Text size", "monitor", textSize, oneOf(TEXT_SIZES), (size) => ({ small: "Small", normal: "Normal", large: "Large" })[size], setTextSize),
  personal("notifications", "Notifications", "bell", notifications, oneOf([true, false]), (on) => (on ? "On" : "Off")),
  personal("favourite-models", "Favourite models", "star", favourites, (content) => (Array.isArray(content) ? checkFavourites(content) : undefined), ({ length }) => (length === 0 ? "None" : length === 1 ? "1 model" : `${length} models`)),
  personal("side-width", "Width of the panel beside a chat", "changes", sideWidth, (content) => (typeof content === "number" && Number.isFinite(content) ? clampWidth(content) : undefined), (width) => `${width} pixels`),
  personal("thoughts", "What the agent thinks", "think", thoughts, oneOf(THOUGHTS), (how) => (how === "open" ? "Open" : "Closed")),
  personal("links-view", "Links between servers", "link", linksView, oneOf(["map", "list"] as const), (view) => (view === "map" ? "As a map" : "As a list")),
];
