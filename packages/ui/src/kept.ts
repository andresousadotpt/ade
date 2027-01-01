import type { Exposed, FullText } from "@ade/client";
import type { Draft } from "./answers.ts";

// Texts that outlive their elements. In memory only.

/** Full texts of approvals. Rows leave the page while you scroll, and come back with the same height. */
export const fullTexts = new Map<string, FullText>();
/** Open tool rows and their output. Rows leave the page while you scroll, and this must not close them. */
export const outputs = new Map<string, string | undefined>();
/** Unsent text of each session. */
export const drafts = new Map<string, string>();
/** Files that the user chose from the list, for the text of each session. */
export const chosenFiles = new Map<string, Set<string>>();
/** Turns that the user opened, by session and then by their first row. */
export const openTurns = new Map<string, Set<number>>();
/** Answers that were not sent, by question. */
export const questionDrafts = new Map<string, Draft>();

/** What the user hid of the warnings about secrets in changed files, by session. */
export const seenExposed = new Map<string, Exposed>();

export function keepFiles(sessionId: string, files: Iterable<string>): void {
  const all = new Set([...(chosenFiles.get(sessionId) ?? []), ...files]);
  if (all.size > 0) chosenFiles.set(sessionId, all);
}

export function forgetKept(): void {
  for (const map of [fullTexts, outputs, drafts, chosenFiles, openTurns, questionDrafts, seenExposed]) map.clear();
}
