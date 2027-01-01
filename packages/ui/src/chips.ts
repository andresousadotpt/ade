import type { Mention } from "@ade/client";

/**
 * Draws the chips of a text field. The layer lies behind it, and has the same text in the same places, but only the
 * backgrounds can be seen. So the field stays a plain one, with its own cursor, accents and undo.
 */
export function drawChips(layer: HTMLElement, field: HTMLTextAreaElement, mentions: readonly Mention[]): void {
  if (mentions.length === 0) {
    if (layer.firstChild) layer.replaceChildren();
    return;
  }
  const text = field.value;
  const parts: (string | HTMLElement)[] = [];
  let at = 0;
  for (const { start, end } of mentions) {
    const chip = document.createElement("mark");
    chip.textContent = text.slice(start, end);
    parts.push(text.slice(at, start), chip);
    at = end;
  }
  // The last line counts also when it is empty.
  layer.replaceChildren(...parts, `${text.slice(at)}\u200b`);
  // The field can have a scroll bar, which makes its lines shorter.
  layer.style.paddingRight = `${field.offsetWidth - field.clientWidth}px`;
  layer.scrollTop = field.scrollTop;
}
