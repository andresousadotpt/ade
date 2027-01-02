import type { Waiting } from "@ade/client";
import { attachKept } from "./attachments.ts";
import { toField } from "./chosen.ts";
import { chosen, chosenIn, drafts } from "./kept.ts";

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
  const here = field?.sessionId === sessionId ? field : undefined;
  const there = here ? here.element.value : (drafts.get(sessionId) ?? "");
  const both = there.trim() === "" ? text : text === "" ? there : `${text}\n\n${there}`;
  if (!here) return void drafts.set(sessionId, both);
  here.element.value = both;
  here.changed();
  here.element.focus();
  here.element.setSelectionRange(text.length, text.length);
}
