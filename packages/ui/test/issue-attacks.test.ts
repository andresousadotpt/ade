import type { CodeComment, CodeDetail } from "@ade/client";
import { describe, expect, it } from "vitest";
import { cleanText, makeOutside } from "../src/outside-text.ts";

const ref = { app: "github", address: "https://github.com", project: "acme/api", kind: "issue", number: 1 } as const;
const detail = (part: Partial<CodeDetail> = {}) => ({ ...ref, url: "", title: "A", state: "open", draft: false, author: { login: "mira-k", trust: "outside" }, updatedAt: 1, labels: [], comments: 0, text: "B", change: null, ...part }) as CodeDetail;
const comment = (text: string): CodeComment => ({ id: "a1", author: { login: "mira-k", trust: "outside" }, text, at: 1, path: null, line: null, resolved: null, thread: "a1" });
const quick = (work: () => void) => {
  const start = performance.now();
  work();
  return performance.now() - start;
};

describe("text that attacks", () => {
  it("should leave no hidden comment and no invisible character", () => {
    for (const text of ["a<!-<!-- x -->- b -->", "a<\u200b!-- b -->", "a<!--\n b", "a\u{e0041}\ufe01\u{1d173}", "<!--> b -->", "<<!-- -->!-- b -->"]) {
      const clean = cleanText(text).text;
      for (const hidden of ["<!--", "\u{e0041}", "\ufe01", "\u{1d173}", "\u200b"]) expect(clean).not.toContain(hidden);
    }
  });
  it("should not take long for a text that was made to be slow", () => {
    const long = 256 * 1_024;
    for (const piece of ["<!--", "<!-->", "-->", "\n", "\n\n ", "\ufe0f", "\u200d", "👩\u200d", "<U+", "\u202e", "é"]) {
      const text = piece.repeat(long / piece.length);
      expect(quick(() => void makeOutside(ref, detail({ text, title: text.slice(0, 1_024) }), Array.from({ length: 20 }, () => comment(text)), [])), piece).toBeLessThan(3_000);
    }
  });
  it("should stay inside the limits of the server", () => {
    const ready = makeOutside(ref, detail({ text: "😀".repeat(60_000) }), Array.from({ length: 80 }, () => comment("é".repeat(900))), []);
    const size = ready.outside.parts.reduce((sum, { title, text }) => sum + Buffer.byteLength(title) + Buffer.byteLength(text), 0);
    expect(size).toBeLessThanOrEqual(64 * 1_024);
    expect(ready.outside.parts.length).toBeLessThanOrEqual(50);
    expect(ready.cut).toBe(true);
  });
});
