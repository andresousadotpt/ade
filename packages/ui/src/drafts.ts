import type { NewSession } from "@ade/client";

/** The text that is left in a field when `sent` was delivered. The user may have typed on in the meantime. */
export function withoutSent(text: string, sent: string): string {
  const start = text.trimStart();
  return start.startsWith(sent) ? start.slice(sent.length).trimStart() : text;
}

// The form for a new session keeps what was typed when it closes, and the last folder and agent for next time.

const AGENT = "ade:last-agent";
const FOLDER = "ade:last-folder";
/** `worktree` is what the user chose. Until then, a folder with Git gets a separate copy. */
export const newSession: NewSession & { options: Record<string, string> } = { agent: "", folder: "", text: "", options: {} };

export function restoreChoices(): void {
  newSession.agent ||= localStorage.getItem(AGENT) ?? "";
  newSession.folder ||= localStorage.getItem(FOLDER) ?? "";
}
export function rememberChoices({ agent, folder }: NewSession): void {
  newSession.text = "";
  newSession.options = {};
  delete newSession.worktree;
  localStorage.setItem(AGENT, agent);
  localStorage.setItem(FOLDER, folder);
}
