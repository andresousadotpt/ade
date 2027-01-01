import type { FullText } from "@ade/client";

// Texts that outlive their elements. In memory only.

/** Full texts of approvals. Rows leave the page while you scroll, and come back with the same height. */
export const fullTexts = new Map<string, FullText>();
/** Open tool rows and their output. Rows leave the page while you scroll, and this must not close them. */
export const outputs = new Map<string, string | undefined>();
/** Unsent text of each session. */
export const drafts = new Map<string, string>();

export function forgetKept(): void {
  for (const map of [fullTexts, outputs, drafts]) map.clear();
}
