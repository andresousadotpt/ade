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
};

const listeners = new Set<() => void>();
export const subscribeMetrics = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
export function setMetrics(next: Partial<typeof metrics>): void {
  Object.assign(metrics, next);
  for (const listener of listeners) listener();
}
