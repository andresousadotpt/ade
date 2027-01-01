import type { Field } from "@ade/client";
import { describe, expect, it } from "vitest";
import { FIELDS } from "../../client/test/made.ts";
import { answerWords, changeTyped, OWN, read, readAll, startDraft } from "../src/answers.ts";

const base = { key: "k", title: "K", description: "", required: true };
const number: Field = { ...base, type: "number", default: null, integer: true, min: 1, max: 9 };
const text: Field = { ...base, type: "text", default: null, maxLength: 3 };
const choices: Field = { ...base, type: "choices", default: [], min: 2, max: 2, custom: "own", options: ["a", "b", "c"].map((value) => ({ value, title: value.toUpperCase(), description: "" })) };

const typed = (field: Field, words: string) => {
  const draft = startDraft([field]);
  draft.typed.set(field.key, words);
  return read(field, draft);
};

describe("answers", () => {
  it("starts with the agent's defaults, and says which field is missing", () => {
    const draft = startDraft(FIELDS);
    expect(draft.picks.get("orders")).toEqual(["copy"]);
    expect(readAll(FIELDS, draft)).toEqual({ step: 0, problem: "Choose one" });
    draft.picks.set("database", ["own"]);
    expect(readAll(FIELDS, draft)).toEqual({ content: { database: "own", orders: "copy" } });
  });

  it("sends an own answer under the key of the field", () => {
    const draft = startDraft(FIELDS);
    draft.picks.set("database", [OWN]);
    expect(read(FIELDS[0]!, draft)).toEqual({ problem: "Type your answer" });
    draft.typed.set("database", "  SQLite ");
    expect(read(FIELDS[0]!, draft)).toEqual({ value: "SQLite" });
  });

  it("checks numbers, lengths and counts", () => {
    expect(typed(number, "4")).toEqual({ value: 4 });
    for (const wrong of ["", "x", "1.5", "0", "10"]) expect(typed(number, wrong).problem).toBeTruthy();
    expect(typed(text, "日本語")).toEqual({ value: "日本語" });
    expect(typed(text, "four").problem).toBe("Use at most 3 characters");
    const draft = startDraft([choices]);
    draft.picks.set("k", ["a"]);
    expect(read(choices, draft).problem).toBe("Choose at least 2");
    draft.picks.set("k", ["a", OWN]);
    draft.typed.set("k", "d");
    expect(read(choices, draft)).toEqual({ value: ["a", "d"] });
  });

  it("shows the words of the choices afterwards", () => {
    expect(answerWords(choices, ["a", "d"])).toBe("A, d");
    expect(answerWords({ ...base, type: "yes_no", default: null }, false)).toBe("No");
    expect(answerWords(text, undefined)).toBe("No answer");
  });
});

it("changes only what the user typed in an answer", () => {
  const own: Field = { ...choices, key: "own", min: null, max: null };
  const say: Field = { ...text, key: "say", maxLength: null };
  const draft = startDraft([own, say]);
  draft.picks.set("own", ["a", OWN]);
  draft.typed.set("own", "a secret");
  draft.typed.set("say", "a secret too");
  const answer = readAll([own, say], draft);
  if (!("content" in answer)) throw new Error("no answer");
  expect(changeTyped([own, say], draft, answer.content, (value) => value.replace("a secret", "NAME"))).toEqual({ own: ["a", "NAME"], say: "NAME too" });
  expect(changeTyped([own], startDraft([own]), { own: ["a"] }, () => "changed")).toEqual({ own: ["a"] });
});
