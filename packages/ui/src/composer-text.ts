import type { Waiting } from "@ade/client";
import { attachKept } from "./attachments.ts";
import { drafts, keepFiles } from "./kept.ts";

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
export function putBack(sessionId: string, { text, images, files = [], comments = [] }: Waiting): void {
  attachKept(sessionId, images, comments);
  keepFiles(sessionId, files);
  const here = field?.sessionId === sessionId ? field : undefined;
  const there = here ? here.element.value : (drafts.get(sessionId) ?? "");
  const all = there.trim() === "" ? text : text === "" ? there : `${text}\n\n${there}`;
  if (!here) return void drafts.set(sessionId, all);
  here.element.value = all;
  here.changed();
  here.element.focus();
  here.element.setSelectionRange(text.length, text.length);
}
