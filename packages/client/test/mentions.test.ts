import { describe, expect, it } from "vitest";
import { mentionOf, mentionsIn } from "../src/mentions.ts";

describe("files in a text", () => {
  const files = ["a.ts", "a.ts.md", "src/é a.ts", "b"];
  const inside = (text: string) => mentionsIn(text, files).map(({ start, end, path }) => [text.slice(start, end), path]);

  it("finds them where the server also finds them", () => {
    // The same cases are in crates/ade-daemon/src/mentions.rs.
    expect(inside("")).toEqual([]);
    expect(inside("See @a.ts.")).toEqual([["@a.ts", "a.ts"]]);
    expect(inside("@a.ts.md")).toEqual([["@a.ts.md", "a.ts.md"]]);
    expect(inside("@a.ts @b")).toEqual([["@a.ts", "a.ts"], ["@b", "b"]]);
    expect(inside('(@"src/é a.ts")é')).toEqual([['@"src/é a.ts"', "src/é a.ts"]]);
    for (const other of ["me@a.ts", "@a.tsx", "@a.ts/b", "@a.ts.old", "@@b"]) expect(inside(other)).toEqual([]);
  });

  it("finds what it writes", () => {
    for (const path of ["a.ts", "my notes.md", 'say "hi".md', "src/@types/a.d.ts", "日本/a.md", "(x).ts"]) {
      const text = `one ${mentionOf(path)} two`;
      expect(mentionsIn(text, [path])).toEqual([{ start: 4, end: text.length - 4, path, isName: false }]);
    }
  });
});
