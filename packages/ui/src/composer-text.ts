import type { Waiting } from "@ade/client";
import { attachKept } from "./attachments.ts";
import { toField, wordsFor } from "./chosen.ts";
import { chosen, chosenIn, drafts, keepChosen } from "./kept.ts";
import type { NameItem } from "./names.ts";

// The text field of the open session belongs to the browser. This is how the rest of the app adds to it.

type Field = { sessionId: string; element: HTMLTextAreaElement; changed: () => void };
let field: Field | undefined;
export function composerIs(next: Field): () => void {
  field = next;
  return () => { if (field === next) field = undefined; };
}

export function focusComposer(sessionId: string): void {
  if (field?.sessionId === sessionId) field.element.focus();
}

/** Puts a message back to change it. What is there already stays, below it. */
export function putBack(sessionId: string, { images, comments = [], ...message }: Waiting): void {
  attachKept(sessionId, images, comments);
  const { text, chosen: all } = toField(message, chosenIn(sessionId));
  chosen.set(sessionId, all);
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

const textOf = (sessionId: string): string => (field?.sessionId === sessionId ? field.element.value : (drafts.get(sessionId) ?? ""));
function fill(sessionId: string, text: string, cursor: number): void {
  const here = field?.sessionId === sessionId ? field : undefined;
  if (!here) return void drafts.set(sessionId, text);
  here.element.value = text;
  here.changed();
  here.element.focus();
  here.element.setSelectionRange(cursor, cursor);
}
