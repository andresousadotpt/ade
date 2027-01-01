/** Sizes that the chat guesses with, before a row is drawn. They belong to the style sheet, so a phone sets its own. */
export const metrics = {
  /** Text compared with the desktop's 14 pixels. */
  scale: 1,
  /** Space beside the rows, left and right together. */
  gutter: 48,
  tool: 28,
  /** One button of an approval, without its text, and the space before it. */
  option: 16,
  /** The buttons of an approval are one below the other. */
  stacked: false,
  /** Characters in one line of a command, when the chat has its full width. */
  perLine: 83,
  /** The widest that the content of a row gets. */
  widest: 672,
  /** The width of a short text in the font of the app. Without a page, an average letter has to do. */
  textWidth: (text: string, size: 12 | 14): number => text.length * (size === 14 ? 6.1 : 6.2),
};

/** Fonts are not the same on every system, and a few pixels decide whether a button needs a line of its own. */
export function measureText(): (text: string, size: 12 | 14) => number {
  const pen = document.createElement("canvas").getContext("2d")!;
  return (text, size) => {
    pen.font = `${size}px system-ui, sans-serif`;
    return pen.measureText(text).width;
  };
}

const listeners = new Set<() => void>();
export const subscribeMetrics = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
export function setMetrics(next: Partial<typeof metrics>): void {
  Object.assign(metrics, next);
  for (const listener of listeners) listener();
}
