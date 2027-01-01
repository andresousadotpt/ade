// How large everything in the window is. The shell does it, so sizes in pixels stay right everywhere.

const KEY = "ade:text-size";
export const TEXT_SIZES = ["small", "normal", "large"] as const;
export type TextSize = (typeof TEXT_SIZES)[number];

export function savedTextSize(): TextSize {
  const saved = localStorage.getItem(KEY);
  return TEXT_SIZES.find((size) => size === saved) ?? "normal";
}
export const showTextSize = (): void => window.ade!.setTextSize(savedTextSize());
export function setTextSize(size: TextSize): void {
  localStorage.setItem(KEY, size);
  showTextSize();
}
