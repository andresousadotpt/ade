import { describe, expect, it } from "vitest";
import { BlockStream, chunks, codeText } from "../src/blocks.ts";
import { lineOf, parseDiff, placeAt } from "../src/diff-lines.ts";
import { HeightIndex } from "../src/height-index.ts";

describe("HeightIndex", () => {
  it("leaves out a row that is not there", () => {
    const index = new HeightIndex();
    index.resize(3, 10);
    for (const row of [-5, 0.5, 3, Number.NaN]) index.set(row, 100);
    expect(index.total).toBe(30);
  });

  it("agrees with adding everything up", () => {
    const index = new HeightIndex();
    const plain: number[] = [];
    let seed = 7;
    const random = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
    for (let round = 0; round < 60; round++) {
      const size = round % 9 === 8 ? Math.max(1, plain.length - random(50)) : plain.length + (round % 5 === 0 ? 700 : random(40));
      while (plain.length < size) plain.push(64);
      plain.length = size;
      index.resize(size, 64);
      for (let i = 0; i < 20; i++) {
        const at = random(size);
        plain[at] = 1 + random(900);
        index.set(at, plain[at]!);
      }
      const probe = random(size);
      const offset = plain.slice(0, probe).reduce((a, b) => a + b, 0);
      expect(index.offset(probe)).toBe(offset);
      expect(index.at(offset)).toBe(probe);
      expect(index.at(offset + plain[probe]! - 0.5)).toBe(probe);
      expect(index.total).toBe(plain.reduce((a, b) => a + b, 0));
    }
    expect(index.at(1e9)).toBe(plain.length - 1);
    expect(index.at(-5)).toBe(0);
  });
});

const message = [
  "Intro with `code`", "second line", "", "- one", "", "  still one", "- two", "", "```ts", "const a = 1;", "", "const b = 2;", "```",
  "After", "", "~~~", "``` not a close", "~~~", "", "1. x", "   ```", "   inner", "", "   ```", "", "End",
].join("\n");

describe("BlockStream", () => {
  it("gives the same blocks whatever the pieces are", () => {
    const whole = new BlockStream().update(message);
    for (const size of [1, 2, 3, 7, 50]) {
      const stream = new BlockStream();
      let blocks = stream.update("");
      for (let i = 0; i < message.length; i += size) blocks = stream.update(message.slice(0, i + size));
      expect(blocks).toEqual(whole);
    }
    expect(whole.map((b) => [b.code, b.source.trim().split("\n")[0]])).toEqual([
      [false, "Intro with `code`"], [false, "- one"], [true, "```ts"], [false, "After"], [true, "~~~"], [false, "1. x"], [false, "End"],
    ]);
    expect(whole.map((b) => b.source).join("").replace(/\s/g, "")).toBe(message.replace(/\s/g, ""));
  });

  it("never changes a finished block", () => {
    const stream = new BlockStream();
    let last: string[] = [];
    for (let i = 1; i <= message.length; i++) {
      const done = stream.update(message.slice(0, i)).filter((b) => !b.open).map((b) => b.source);
      expect(done.slice(0, last.length)).toEqual(last);
      last = done;
    }
  });

  it("starts again when the text is different", () => {
    const stream = new BlockStream();
    stream.update("one\n\ntwo");
    expect(stream.update("other\n\nlonger text")).toEqual(new BlockStream().update("other\n\nlonger text"));
  });

  it("reads the text inside a code block", () => {
    const [block] = new BlockStream().update("```ts\na\n\nb\n```\n");
    expect(codeText(block!)).toBe("a\n\nb");
    expect(codeText(new BlockStream().update("```ts\na\nb")[0]!)).toBe("a\nb");
    expect(codeText(new BlockStream().update("```\n```\n")[0]!)).toBe("");
  });

  it("cuts long code into pieces that stay the same", () => {
    const text = Array.from({ length: 500 }, (_, i) => `line ${i}`).join("\n");
    const parts = chunks(text, 300);
    expect(parts.join("")).toBe(text);
    expect(chunks(`${text}\nmore`, 300).slice(0, parts.length - 1)).toEqual(parts.slice(0, -1));
  });
});

describe("parseDiff", () => {
  it("numbers lines, and is not fooled by content that looks like a header", () => {
    const patch = "--- a/x\n+++ b/x\n@@ -3,3 +3,3 @@ fn\n same\n--- old\n+++ new\n last\n\\ No newline at end of file\n@@ -9 +9 @@ other\n-a\n+b\n";
    const doc = parseDiff([{ path: "x", patch }]);
    expect(doc.lines.map((l) => [l.kind, l.before, l.after, l.text])).toEqual([
      ["file", undefined, undefined, "x"], ["space", undefined, undefined, ""],
      ["same", 3, 3, "same"], ["del", 4, undefined, "-- old"], ["add", undefined, 4, "++ new"], ["same", 5, 5, "last"],
      ["hunk", undefined, undefined, "other"], ["del", 9, undefined, "a"], ["add", undefined, 9, "b"],
    ]);
    expect(doc.files).toEqual([{ path: "x", line: 0, added: 2, removed: 2, status: undefined, binary: false }]);
  });

  it("says what is missing, with the server's own counts", () => {
    const file = { oldPath: null, status: "changed", added: 0, removed: 0, binary: false, cut: false } as const;
    const doc = parseDiff([
      { ...file, path: "logo.png", patch: "", binary: true },
      { ...file, path: "long.txt", patch: "@@ -0,0 +1,900 @@\n+a\n", added: 900, cut: true },
      { ...file, path: "new", oldPath: "old", status: "renamed", patch: "" },
    ], 3);
    expect(doc.lines.filter((l) => l.kind === "file").map((l) => l.text)).toEqual(["logo.png", "long.txt", "old → new"]);
    expect(doc.lines.filter((l) => l.kind === "note").map((l) => l.text)).toEqual([
      "This file is not text", "The rest of this change is too long to show", "Only the name changed", "3 more files are not shown",
    ]);
    expect(doc.files[1]!.added).toBe(900);
  });

  it("finds the same place after the files changed", () => {
    const patch = (lines: number) => `@@ -0,0 +1,${lines} @@\n${"+x\n".repeat(lines)}`;
    const before = parseDiff([{ path: "a", patch: patch(5) }, { path: "b", patch: patch(9) }]);
    const place = placeAt(before, 7 + 4, 30)!;
    expect(place).toEqual({ path: "b", inside: 4, left: 30 });
    const after = parseDiff([{ path: "a", patch: patch(50) }, { path: "b", patch: patch(9) }]);
    expect(lineOf(after, place)).toBe(52 + 4);
    expect(lineOf(parseDiff([{ path: "b", patch: patch(1) }]), place)).toBe(2);
    expect(lineOf(parseDiff([{ path: "c", patch: patch(1) }]), place)).toBe(0);
  });
});
