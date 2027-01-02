import type { Copy, Session } from "@ade/client";
import { plain } from "./session-list.ts";

// What Settings knows without drawing it.

export type PageId = "computer" | "appearance" | "shortcuts" | "notifications" | "phones" | "agents" | "projects" | "limits" | "about";

/** The rows of each page that have every word of the search in their name, their description or `words`, in the order of the pages. */
export function searchSettings<R extends { name: string; about: string; words?: string }, P>(pages: (P & { rows: R[] })[], query: string): { page: P; rows: R[] }[] {
  const words = plain(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  return pages.map((page) => ({
    page,
    rows: page.rows.filter(({ name, about, words: more = "" }) => {
      const text = plain(`${name} ${about} ${more}`);
      return words.every((word) => text.includes(word));
    }),
  })).filter(({ rows }) => rows.length > 0);
}

/** "4 settings found, on 2 pages" */
export function foundWords(found: { rows: unknown[] }[]): string {
  const count = found.reduce((sum, { rows }) => sum + rows.length, 0);
  if (count === 0) return "No setting has these words";
  return `${count} ${count === 1 ? "setting" : "settings"} found, on ${found.length} ${found.length === 1 ? "page" : "pages"}`;
}

/** Space on the disk. The server gives up counting after a while. */
export function space(bytes: number | null): string {
  if (bytes === null) return "Size unknown";
  if (bytes < 1_000) return `${bytes} bytes`;
  const units = ["KB", "MB", "GB", "TB"];
  let size = bytes / 1_000;
  let unit = 0;
  // 999.95 would be rounded to "1000.0".
  while (size >= 999.95 && unit < units.length - 1) {
    size /= 1_000;
    unit++;
  }
  return `${size < 9.95 ? size.toFixed(1) : Math.round(size)} ${units[unit]}`;
}

const files = (count: number) => `${count} ${count === 1 ? "file" : "files"}`;

/** What a separate copy has that is nowhere else, for the list. */
export function copyState({ dirty, lost }: Copy): { words: string; tone: "info" | "needs_you" } {
  if (dirty === false) return { words: "Everything is committed", tone: "info" };
  return { words: dirty && lost ? `${files(lost.files)} not committed` : dirty ? "Not everything is committed" : "Git gave no answer", tone: "needs_you" };
}

/** Why a copy can't be deleted now. The server checks this too, and it also knows about terminals. */
export const copyInUse = (session: Session | undefined): boolean => session !== undefined && session.status !== "done";

/** What the user must know before a copy is deleted. */
export function removal({ dirty, lost, branch }: Copy, title: string | undefined): { loss: string; names: string[]; more: number; stays: string; button: string; lose: boolean } {
  const lose = dirty !== false;
  const count = lose ? lost?.files : 0;
  const names = lose ? (lost?.names ?? []) : [];
  const loss = !lose ? "Everything that Git tracks in it is committed."
    : count ? `${files(count)} ${count === 1 ? "has" : "have"} changes that are not committed. They will be lost, and nobody can bring them back.`
    : "An unknown number of files has changes that are not committed, because Git gave no answer. They will be lost, and nobody can bring them back.";
  const branchStays = branch ? `The branch ${branch} stays, with all its commits.` : "All branches stay, with their commits.";
  const sessionStays = title === undefined ? "" : ` You can still read the session "${title}", but it can't go on, because its folder is gone.`;
  return {
    loss, names, more: Math.max(0, (count ?? 0) - names.length), lose,
    stays: `${branchStays}${sessionStays}`,
    button: !lose ? "Delete copy" : count ? `Delete and lose ${files(count)}` : "Delete and lose the changes",
  };
}
