import type { Waiting } from "@ade/client";
import { attachKept } from "./attachments.ts";
import { toField, wordsFor } from "./chosen.ts";
import { chosen, chosenIn, drafts, keepChosen } from "./kept.ts";
import type { NameItem } from "./names.ts";

// The text field of the open session belongs to the browser. This is how the rest of the app adds to it.

type Field = { sessionId: string; element: HTMLTextAreaElement; changed: () => void };
/** The open fields for messages: that of the chat by the id of its session, and that of the side chat by `sideOf`. */
const fields = new Map<string, Field>();
export function composerIs(next: Field): () => void {
  fields.set(next.sessionId, next);
  return () => { if (fields.get(next.sessionId) === next) fields.delete(next.sessionId); };
}
/** What stands for the side chat of a session here and in `drafts`. */
export const sideOf = (sessionId: string): string => `side:${sessionId}`;
export const hasField = (sessionId: string): boolean => fields.has(sessionId);

export function focusComposer(sessionId: string): void {
  fields.get(sessionId)?.element.focus();
}

/** Puts a message back to change it. What is there already stays, below it. */
export function putBack(sessionId: string, { images, comments = [], ...message }: Waiting): void {
  attachKept(sessionId, images, comments);
  const { text, chosen: all } = toField(message, chosenIn(sessionId));
  chosen.set(sessionId, all);
  putBefore(sessionId, text);
}

/** What is there already stays, below it. The cursor is between them. */
export function putBefore(sessionId: string, text: string): void {
  const there = textOf(sessionId);
  fill(sessionId, there.trim() === "" ? text : text === "" ? there : `${text}\n\n${there}`, text.length);
}

/** Adds this below what is there already, with the cursor behind it. */
export function addText(sessionId: string, text: string): void {
  const there = textOf(sessionId).trimEnd();
  const both = there === "" ? text : `${there}\n\n${text}`;
  fill(sessionId, both, both.length);
}

/** Begins a message that asks another agent to do something. */
export function askFor(sessionId: string, { name, words: short, more, target }: NameItem): void {
  const words = wordsFor({ target }, short ?? name, `${name} (${more})`, chosenIn(sessionId));
  keepChosen(sessionId, words, { target });
  addText(sessionId, `Ask @${words} to `);
}

export const textOf = (sessionId: string): string => fields.get(sessionId)?.element.value ?? drafts.get(sessionId) ?? "";
export function fill(sessionId: string, text: string, cursor: number): void {
  const here = fields.get(sessionId);
  if (!here) return void drafts.set(sessionId, text);
  here.element.value = text;
  here.changed();
  here.element.focus();
  here.element.setSelectionRange(cursor, cursor);
}
