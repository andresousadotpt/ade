import { serverOf, type NewSession } from "@ade/client";
import { NOTHING, type Chosen } from "./setup-choices.ts";

/** The text that is left in a field when `sent` was delivered. The user may have typed on in the meantime. */
export function withoutSent(text: string, sent: string): string {
  const start = text.trimStart();
  return start.startsWith(sent) ? start.slice(sent.length).trimStart() : text;
}

// The form for a new session keeps what was typed when it closes, and the last folder and agent for next time.

const AGENT = "ade:last-agent";
const FOLDER = "ade:last-folder";
/** `worktree` is what the user chose. Until then, a folder with Git gets a separate copy. */
export const newSession: NewSession & Chosen & { options: Record<string, string>; /** By its key. */ server: string } = { agent: "", folder: "", text: "", options: {}, server: "", ...NOTHING };
/** Each server has other folders, and can have other agents. */
const at = (key: string, server: string) => (server === "" ? key : `${key}:${server}`);

export function restoreChoices(): void {
  newSession.agent ||= localStorage.getItem(at(AGENT, newSession.server)) ?? "";
  newSession.folder ||= localStorage.getItem(at(FOLDER, newSession.server)) ?? "";
}
/** Another server gets what was used there the last time. The text stays, and the setup, which that server then looks at. */
export function changeServer(server: string): void {
  const { setup } = newSession;
  Object.assign(newSession, { server, agent: "", folder: "", options: { ...setup?.options }, apps: null, missing: [], others: [] });
  if (setup) return;
  delete newSession.worktree;
  restoreChoices();
}
/** The server of a message that is not sent yet: that of its session, or the one that is chosen in the form. */
export const serverOfDraft = (draft: string): string => (draft === "" ? newSession.server : serverOf(draft));
export function rememberChoices({ agent, folder }: NewSession): void {
  Object.assign(newSession, { ...NOTHING, text: "", options: {} });
  delete newSession.worktree;
  localStorage.setItem(at(AGENT, newSession.server), agent);
  localStorage.setItem(at(FOLDER, newSession.server), folder);
}
/** Nothing stays of any server, and of what was typed. */
export function forgetForm(): void {
  Object.assign(newSession, { ...NOTHING, server: "", agent: "", folder: "", text: "", options: {} });
  delete newSession.worktree;
  for (const name of Object.keys(localStorage)) if (/^ade:last-(?:agent|folder)(?::|$)/.test(name)) localStorage.removeItem(name);
}
/** Nothing stays of a server that is not in the app any more. */
export function forgetChoices(isThere: (server: string) => boolean): void {
  for (const name of Object.keys(localStorage)) {
    const [, server] = /^ade:last-(?:agent|folder):(.+)$/.exec(name) ?? [];
    if (server !== undefined && !isThere(server)) localStorage.removeItem(name);
  }
}
