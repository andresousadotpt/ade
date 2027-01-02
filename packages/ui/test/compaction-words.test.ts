import { describe, expect, it } from "vitest";
import { endWords, sizeWords } from "../src/compaction-words.ts";

describe("a compaction", () => {
  it("should say the sizes only when both are known", () => {
    expect(sizeWords({ before: 367_000, after: 19_900 })).toBe("367K → 19.9K tokens");
    expect(sizeWords({ before: 1_250_000, after: 950 })).toBe("1.3M → 950 tokens");
    expect(sizeWords({ before: 367_000 })).toBeUndefined();
    expect(sizeWords({ after: 5 })).toBeUndefined();
  });
  it("should say how it ended", () => {
    expect(endWords({ state: "ok", result: "", compaction: {} }).words).toBe("Context compacted");
    expect(endWords({ state: "failed", result: "stopped", compaction: { stopped: true } })).toEqual({ state: "stopped", icon: "close", words: "Compacting was stopped" });
    expect(endWords({ state: "failed", result: "Request too large (413)", compaction: {} }).why).toBe("Request too large (413)");
    expect(endWords({ state: "failed", result: "failed", compaction: {} }).why).toBeUndefined();
  });
});
