import { describe, expect, it } from "vitest";
import { Places } from "../src/find-steps.ts";
import { asQuestion, placesOf } from "../src/fold-text.ts";
import { commandFor } from "../src/keys.ts";

/** What is found, as it stands in the original. */
const found = (words: string, text: string) => placesOf(asQuestion(words), text).map(([start, end]) => text.slice(start, end));

describe("the places of a text", () => {
  it("is found whatever its letters, accents and spaces", () => {
    expect(found("sessao", "A SESSÃO, a sessa\u0303o")).toEqual(["SESSÃO", "sessa\u0303o"]);
    expect(found("Two  words", "two\n\n words")).toEqual(["two\n\n words"]);
    expect(found(" end ", "the end")).toEqual(["end"]);
    expect(found("日本", "こんにちは日本")).toEqual(["日本"]);
    expect(found("smile", "😀 smile 😀")).toEqual(["smile"]);
    expect(found("aa", "aaaaa")).toEqual(["aa", "aa"]);
  });
  it("leaves out colours, and the signs of Markdown unless somebody asks for them", () => {
    expect(found("green text", "\u001B[32mgreen\u001B[0m text")).toEqual(["green\u001B[0m text"]);
    expect(found("the table", "the `table`")).toEqual(["the `table"]);
    expect(found("**table", "the **table")).toEqual(["**table"]);
    expect([found("**table", "the table"), found("", "x"), found("  ", "x y"), found("x", "")]).toEqual([[], [], [], []]);
  });
});

describe("the steps between places", () => {
  const places = new Places([{ row: 2, count: 2 }, { row: 5, count: 0, output: true }, { row: 9, count: 1, output: true }]);
  it("counts each place of a row, and its output last", () => {
    expect(places.total).toBe(5);
    expect([0, 1, 2, 3, 4].map((at) => places.at(at))).toEqual([
      { row: 2, nth: 0, output: false }, { row: 2, nth: 1, output: false }, { row: 5, nth: 0, output: true }, { row: 9, nth: 0, output: false }, { row: 9, nth: 1, output: true },
    ]);
  });
  it("starts at or above a row, and finds a place again", () => {
    expect([places.near(1), places.near(2), places.near(8), places.near(100)]).toEqual([0, 0, 2, 3]);
    expect([0, 1, 2, 3, 4].map((at) => places.again(places.at(at)))).toEqual([0, 1, 2, 3, 4]);
    expect([places.again({ row: 3, nth: 0, output: false }), places.again({ row: 2, nth: 2, output: false }), places.again({ row: 2, nth: 0, output: true })]).toEqual([undefined, undefined, undefined]);
    expect(new Places([]).total).toBe(0);
  });
});

describe("the key", () => {
  it("leaves Ctrl+F to a shell", () => {
    const key = { code: "KeyF", altKey: false, metaKey: false, ctrlKey: true, shiftKey: false };
    expect([commandFor(key, false, true), commandFor(key, false, true, true), commandFor(key, true, false)]).toEqual(["find", undefined, undefined]);
    const mac = { ...key, ctrlKey: false, metaKey: true };
    expect([commandFor(mac, true, true, true), commandFor(mac, false, false)]).toEqual(["find", undefined]);
  });
});
