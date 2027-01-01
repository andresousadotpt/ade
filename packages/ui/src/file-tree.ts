import type { ChangedFile, FileEntry } from "@ade/client";
import { counts } from "./session-list.ts";

// What the Files panel shows, without drawing it.

/** What is known about a folder of the session. Missing means that nobody asked yet. */
export type Listing = { entries: FileEntry[]; more: number } | { problem: string };
export type TreeRow = {
  kind: FileEntry["kind"] | "note";
  /** Relative to the session's folder. */
  path: string;
  name: string;
  depth: number;
  open: boolean;
  /** Its number in its folder, and how many there are, for screen readers. */
  at: number;
  of: number;
};

const inside = (folder: string, name: string) => (folder === "" ? name : `${folder}/${name}`);

/** The rows of the tree, with the content of every open folder under its name. */
export function treeRows(listings: ReadonlyMap<string, Listing>, open: ReadonlySet<string>): TreeRow[] {
  const rows: TreeRow[] = [];
  const add = (folder: string, depth: number) => {
    const note = (name: string) => rows.push({ kind: "note", path: inside(folder, ""), name, depth, open: false, at: 1, of: 1 });
    const listing = listings.get(folder);
    if (!listing) return void note("Loading");
    if ("problem" in listing) return void note(listing.problem);
    const { entries, more } = listing;
    if (entries.length === 0 && more === 0) note("This folder is empty");
    for (const [i, { name, kind }] of entries.entries()) {
      const path = inside(folder, name);
      const isOpen = kind === "folder" && open.has(path);
      rows.push({ kind, path, name, depth, open: isOpen, at: i + 1, of: entries.length });
      if (isOpen) add(path, depth + 1);
    }
    if (more > 0) note(`${more} more ${more === 1 ? "is" : "are"} not shown`);
  };
  add("", 0);
  return rows;
}

/** Each folder whose content is on screen. */
export function shownFolders(listings: ReadonlyMap<string, Listing>, open: ReadonlySet<string>): string[] {
  const shown = [""];
  for (const folder of shown) {
    const listing = listings.get(folder);
    if (!listing || "problem" in listing) continue;
    for (const { name, kind } of listing.entries) if (kind === "folder" && open.has(inside(folder, name))) shown.push(inside(folder, name));
  }
  return shown;
}

/** What a key does in a list: go to a row, or open or close the folder there. */
export type Move = { to: number } | { flip: string } | undefined;

export function moveIn(rows: readonly Pick<TreeRow, "kind" | "path" | "depth" | "open">[], at: number, key: string): Move {
  const row = rows[at];
  const last = rows.length - 1;
  switch (key) {
    case "ArrowDown": return { to: Math.min(last, at + 1) };
    case "ArrowUp": return { to: Math.max(0, at - 1) };
    case "Home": return { to: 0 };
    case "End": return { to: last };
    case "PageDown": return { to: Math.min(last, at + 10) };
    case "PageUp": return { to: Math.max(0, at - 10) };
    case "ArrowRight":
      if (row?.kind !== "folder") return undefined;
      return row.open ? { to: Math.min(last, at + 1) } : { flip: row.path };
    case "ArrowLeft": {
      if (!row) return undefined;
      if (row.open) return { flip: row.path };
      const parent = rows.slice(0, at).findLastIndex(({ depth }) => depth < row.depth);
      return parent < 0 ? undefined : { to: parent };
    }
    default: return undefined;
  }
}

/** A path as its last part and the folder before it. */
export function splitPath(path: string): { name: string; folder: string } {
  const cut = path.lastIndexOf("/") + 1;
  return { name: path.slice(cut), folder: path.slice(0, Math.max(0, cut - 1)) };
}

/** What happened to a file: "new", "deleted", or how many lines. */
export function changeWords(file: Pick<ChangedFile, "status" | "added" | "removed" | "binary">): string {
  if (file.status === "added") return "new";
  if (file.status === "deleted") return "deleted";
  return [file.status === "renamed" && "renamed", counts(file)].filter(Boolean).join(" ") || (file.binary ? "changed" : "");
}

/** More lines than this would make the page higher than a browser can. */
export const MOST_LINES = 400_000;

/** A file as lines. Windows ends of lines are normal in a file, so they are not shown. */
export function fileLines(text: string): { lines: string[]; longest: number; cut: boolean } {
  const lines = text.split(/\r?\n/, MOST_LINES + 1);
  if (lines.at(-1) === "" && lines.length <= MOST_LINES) lines.pop();
  const cut = lines.length > MOST_LINES;
  if (cut) lines.length = MOST_LINES;
  let longest = 0;
  // A tab is as wide as up to 4 characters.
  for (const line of lines) longest = Math.max(longest, line.length + 3 * (line.split("\t").length - 1));
  return { lines, longest, cut };
}
