import type { DiffFile } from "@ade/client";

export type DiffLine = {
  kind: "file" | "hunk" | "add" | "del" | "same";
  text: string;
  before: number | undefined;
  after: number | undefined;
};
export type DiffDoc = {
  lines: DiffLine[];
  files: { path: string; line: number; added: number; removed: number }[];
  longest: number;
};

const HUNK = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;

export function parseDiff(files: DiffFile[]): DiffDoc {
  const doc: DiffDoc = { lines: [], files: [], longest: 0 };
  const push = (kind: DiffLine["kind"], text: string, before?: number, after?: number) => {
    doc.lines.push({ kind, text, before, after });
    if (text.length > doc.longest) doc.longest = text.length;
  };
  for (const { path, patch } of files) {
    const file = { path, line: doc.lines.length, added: 0, removed: 0 };
    doc.files.push(file);
    push("file", path);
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
        push("hunk", line);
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
      } else if (line[0] !== "\\") {
        push("same", text, before++, after++);
        beforeLeft--;
        afterLeft--;
      }
    }
  }
  return doc;
}
