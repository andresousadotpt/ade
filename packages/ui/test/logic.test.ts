import { describe, expect, it } from "vitest";
import { BlockStream, chunks, codeText } from "../src/blocks.ts";
import { parseDiff } from "../src/diff-lines.ts";
import { HeightIndex } from "../src/height-index.ts";

describe("HeightIndex", () => {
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
    const patch = "--- a/x\n+++ b/x\n@@ -3,3 +3,3 @@ fn\n same\n--- old\n+++ new\n last\n\\ No newline at end of file\n@@ -9 +9 @@\n-a\n+b\n";
    const doc = parseDiff([{ path: "x", patch }]);
    expect(doc.lines.map((l) => [l.kind, l.before, l.after, l.text])).toEqual([
      ["file", undefined, undefined, "x"],
      ["hunk", undefined, undefined, "@@ -3,3 +3,3 @@ fn"],
      ["same", 3, 3, "same"], ["del", 4, undefined, "-- old"], ["add", undefined, 4, "++ new"], ["same", 5, 5, "last"],
      ["hunk", undefined, undefined, "@@ -9 +9 @@"], ["del", 9, undefined, "a"], ["add", undefined, 9, "b"],
    ]);
    expect(doc.files).toEqual([{ path: "x", line: 0, added: 2, removed: 2 }]);
  });
});
