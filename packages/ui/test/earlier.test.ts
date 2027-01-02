import { describe, expect, it } from "vitest";
import { asQuote } from "../src/beside.ts";
import { Earlier } from "../src/earlier.ts";

/** A server with these messages, the newest first, that gives them in parts of two. */
function serverWith(...texts: string[]) {
  const all = texts.map((text, i) => ({ row: 100 - i, text }));
  const asked: (number | undefined)[] = [];
  const earlier = new Earlier(async (before = Infinity) => {
    asked.push(before === Infinity ? undefined : before);
    const older = all.filter(({ row }) => row < before);
    return { messages: older.slice(0, 2), more: older.length > 2 };
  });
  const go = async (way: "back" | "forward") => {
    const message = await earlier.go(way);
    return typeof message === "object" ? message.text : message;
  };
  return { earlier, asked, all, go };
}

describe("earlier messages", () => {
  it("should go back to the first one and forward to the empty box", async () => {
    const { go, asked } = serverWith("c", "b", "a");
    expect(await go("forward")).toBeUndefined();
    expect([await go("back"), await go("back"), await go("back"), await go("back")]).toEqual(["c", "b", "a", undefined]);
    expect(asked).toEqual([undefined, 99]);
    expect([await go("forward"), await go("forward"), await go("forward"), await go("forward")]).toEqual(["b", "c", "empty", undefined]);
  });

  it("should leave out the same one twice in a row, also over the end of a part", async () => {
    const { go } = serverWith("go on", "go on", "go on", "go on", "fix it", "go on");
    expect([await go("back"), await go("back"), await go("back"), await go("back")]).toEqual(["go on", "fix it", "go on", undefined]);
  });

  it("should begin again with what is newer by now", async () => {
    const { earlier, go, all } = serverWith("a");
    expect(await go("back")).toBe("a");
    all.unshift({ row: 101, text: "b" });
    earlier.begin();
    expect([await go("back"), await go("back")]).toEqual(["b", "a"]);
  });

  it("should do nothing without an answer, and work the next time", async () => {
    let works = false;
    const earlier = new Earlier(async () => {
      if (!works) throw new Error("away");
      return { messages: [{ row: 1, text: "a" }], more: false };
    });
    expect(await earlier.go("back")).toBeUndefined();
    works = true;
    const both = [earlier.go("back"), earlier.go("back")];
    // The second key comes before the answer.
    expect(await Promise.all(both)).toEqual([{ row: 1, text: "a" }, undefined]);
  });
});

describe("a quote", () => {
  it("should mark each line, and show what is hidden", () => {
    expect(asQuote("One\r\n\r\ntwo\u202e\n")).toBe("> One\n>\n> two<U+202E>");
  });
});
