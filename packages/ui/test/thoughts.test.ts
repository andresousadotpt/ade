import { describe, expect, it } from "vitest";
import { smallWords, thoughtWords } from "../src/thoughts.ts";

describe("thoughts", () => {
  it("says how long the agent thought, when that is worth a word", () => {
    expect(thoughtWords(true, undefined)).toBe("Thinking");
    expect(thoughtWords(false, 12_300)).toBe("Thought for 12 s");
    expect(thoughtWords(false, 125_000)).toBe("Thought for 2 min");
    expect(thoughtWords(false, 40)).toBe("Thought");
    expect(thoughtWords(false, undefined)).toBe("Thought");
  });

  it("does not count them as tool calls", () => {
    expect(smallWords({ start: 2, end: 6, ms: 1 })).toBe("5 tool calls");
    expect(smallWords({ start: 2, end: 6, ms: 1, thoughts: 2 })).toBe("3 tool calls");
    expect(smallWords({ start: 2, end: 4, ms: 1, thoughts: 2 })).toBe("1 tool call");
    expect(smallWords({ start: 2, end: 4, ms: 1, thoughts: 3 })).toBe("3 thoughts");
  });
});
