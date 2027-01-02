// How large everything in the window is. The shell does it, so sizes in pixels stay right everywhere.

import { keptSetting } from "./kept-setting.ts";

export const TEXT_SIZES = ["small", "normal", "large"] as const;
export type TextSize = (typeof TEXT_SIZES)[number];
export const textSize = keptSetting<TextSize>("ade:text-size", (saved) => TEXT_SIZES.find((size) => size === saved) ?? "normal", (size) => size);

export const showTextSize = (): void => window.ade!.setTextSize(textSize.get());
export function setTextSize(size: TextSize): void {
  textSize.set(size);
  showTextSize();
}
