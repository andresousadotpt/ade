import type { ChangedFile, DiffFile } from "@ade/client";

/** A file's name takes two lines: "file" and the "space" after it. */
export type DiffLine = {
  kind: "file" | "space" | "hunk" | "note" | "add" | "del" | "same";
  text: string;
  before: number | undefined;
  after: number | undefined;
};
export type FileSummary = { path: string; line: number; added: number; removed: number; status: ChangedFile["status"] | undefined; binary: boolean };
export type DiffDoc = { lines: DiffLine[]; files: FileSummary[]; longest: number; digits: number };

const HUNK = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@ ?(.*)/;
/** A longer line is cut on screen, and says so. */
export const LONGEST_LINE = 2_000;

/** One list of lines for all files. `more` is the number of files that the server left out. */
export function parseDiff(files: (DiffFile & Partial<ChangedFile>)[], more = 0): DiffDoc {
  const doc: DiffDoc = { lines: [], files: [], longest: 0, digits: 1 };
  let highest = 0;
  const push = (kind: DiffLine["kind"], text = "", before?: number, after?: number) => {
    doc.lines.push({ kind, text, before, after });
    const length = Math.min(text.length, LONGEST_LINE + 40);
    if (length > doc.longest) doc.longest = length;
    highest = Math.max(highest, before ?? 0, after ?? 0);
  };
  for (const { path, patch, oldPath, status, added, removed, binary = false, cut } of files) {
    const file: FileSummary = { path, line: doc.lines.length, added: 0, removed: 0, status, binary };
    doc.files.push(file);
    push("file", oldPath && oldPath !== path ? `${oldPath} → ${path}` : path);
    push("space");
    let first = true;
    let before = 0;
    let after = 0;
    // Lines the current hunk still has to get. Counting them keeps "--- x" inside a hunk a removed line.
    let beforeLeft = 0;
    let afterLeft = 0;
    for (const line of patch.split("\n")) {
      if (beforeLeft <= 0 && afterLeft <= 0) {
        const hunk = HUNK.exec(line);
        if (!hunk) continue;
        before = Number(hunk[1]);
        beforeLeft = Number(hunk[2] ?? 1);
        after = Number(hunk[3]);
        afterLeft = Number(hunk[4] ?? 1);
        // The line numbers say enough at the start of a file.
        if (!first) push("hunk", hunk[5]);
        first = false;
        continue;
      }
      const text = line.slice(1);
      if (line[0] === "+") {
        push("add", text, undefined, after++);
        afterLeft--;
        file.added++;
      } else if (line[0] === "-") {
        push("del", text, before++);
        beforeLeft--;
        file.removed++;
      } else if (line[0] === "\\") {
        // "No newline at end of file"
      } else if (line !== "" || !cut) {
        push("same", text, before++, after++);
        beforeLeft--;
        afterLeft--;
      }
    }
    // The server counts everything, also what it cut.
    file.added = added ?? file.added;
    file.removed = removed ?? file.removed;
    if (binary) push("note", "This file is not text");
    else if (cut) push("note", first ? "This change can't be shown" : "The rest of this change is too long to show");
    else if (first) push("note", status === "renamed" ? "Only the name changed" : "There are no lines to show");
  }
  if (more > 0) push("note", `${more} more ${more === 1 ? "file is" : "files are"} not shown`);
  doc.digits = String(highest).length;
  return doc;
}

/** What is at the top of the screen: a file, and how far into it. Lines above it can come and go. */
export type Place = { path: string; inside: number; left: number };

export function placeAt(doc: DiffDoc, line: number, left: number): Place | undefined {
  const file = doc.files.findLast((f) => f.line <= line);
  return file && { path: file.path, inside: line - file.line, left };
}
export function lineOf(doc: DiffDoc, place: Place): number {
  const at = doc.files.findIndex(({ path }) => path === place.path);
  if (at < 0) return 0;
  const end = (doc.files[at + 1]?.line ?? doc.lines.length) - 1;
  return Math.min(end, doc.files[at]!.line + place.inside);
}
