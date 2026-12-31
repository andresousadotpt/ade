import type { NewSession } from "@ade/client";

/** Unsent text of each session. */
export const drafts = new Map<string, string>();

/** The text that is left in a field when `sent` was delivered. The user may have typed on in the meantime. */
export function withoutSent(text: string, sent: string): string {
  const start = text.trimStart();
  return start.startsWith(sent) ? start.slice(sent.length).trimStart() : text;
}

// The form for a new session keeps what was typed when it closes, and the last folder and agent for next time.

const AGENT = "ade:last-agent";
const FOLDER = "ade:last-folder";
export const newSession: NewSession = { agent: "", folder: "", text: "" };

export function restoreChoices(): void {
  newSession.agent ||= localStorage.getItem(AGENT) ?? "";
  newSession.folder ||= localStorage.getItem(FOLDER) ?? "";
}
export function rememberChoices({ agent, folder }: NewSession): void {
  newSession.text = "";
  localStorage.setItem(AGENT, agent);
  localStorage.setItem(FOLDER, folder);
}
