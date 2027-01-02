import { useSyncExternalStore } from "react";
import type { Installed } from "./bench.ts";

// What only an installed ADE can do. The shell knows it, and docs/installed-app.md is the contract.

export type { Installed };

let installed: Installed | null = null;
let asked = false;
const listeners = new Set<() => void>();
function set(next: Installed | null): void {
  installed = next;
  for (const listener of listeners) listener();
}

const subscribe = (listener: () => void): (() => void) => {
  listeners.add(listener);
  if (!asked && window.ade) {
    asked = true;
    window.ade.onInstalled(set);
    window.ade.installed().then(set, () => {});
  }
  return () => void listeners.delete(listener);
};
/** Null for an ADE from the source code, and until the shell has answered. */
export const useInstalled = (): Installed | null => useSyncExternalStore(subscribe, () => installed);

/** Shows what is true afterwards. An error is for whoever asked. */
export const change = (what: Promise<Installed>): Promise<void> => what.then(set);

/** The sign on Settings, in the words of a screen reader. */
export const newsWords = (now: Installed | null): string | undefined =>
  now?.waiting ? `ADE ${now.waiting} is installed` : now?.newer ? `ADE ${now.newer} is here` : undefined;

/** What the page says about the version that runs. `when` writes a moment. */
export function versionWords({ newer, waiting, looks, lookedAt, failed }: Installed, version: string, when: (at: number) => string): string {
  const more = newer && `ADE ${newer} is here`;
  if (waiting) return `ADE ${waiting} is installed. Quit and open ADE to use it${more ? `. ${more}` : ""}`;
  if (more) return `${more}. You have ${version}`;
  if (!looks) return "";
  const last = lookedAt === null ? "" : `The last look was ${when(lookedAt)}`;
  if (failed) return last ? `GitHub did not answer. ${last}` : "GitHub did not answer";
  return lookedAt === null ? "" : `There is no newer version. ${last}`;
}
