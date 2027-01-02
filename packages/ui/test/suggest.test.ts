import type { AgentCommand } from "@ade/client";
import { describe, expect, it, vi } from "vitest";
import type { Chosen, NameItem } from "../src/names.ts";
import { chipBefore, choose, couldFit, keyOfItem, matchCommands, Suggestions, triggerAt, type Source } from "../src/suggest.ts";

/** The cursor is at the "|". */
const at = (marked: string) => ({ text: marked.replace("|", ""), start: marked.indexOf("|"), end: marked.indexOf("|") });
const command = (name: string): AgentCommand => ({ name, description: "", hint: null });
const files = (...paths: string[]) => paths.map((path) => ({ kind: "file", path }));

describe("the word that opens a list", () => {
  const word = (marked: string) => {
    const trigger = triggerAt(at(marked), []);
    return trigger && [trigger.kind, trigger.start, trigger.query];
  };

  it("is a file after @, at the start or after a space or a bracket", () => {
    expect(word("@|")).toEqual(["file", 0, ""]);
    expect(word("look at @src/or|ders now")).toEqual(["file", 8, "src/or"]);
    expect(word("one\n(@a|")).toEqual(["file", 5, "a"]);
    expect(word("@src/@types|")).toEqual(["file", 0, "src/@types"]);
    for (const none of ["me@example|", "@a b|", "|@a", "a|", "", `@${"x".repeat(300)}|`]) expect(word(none)).toBeUndefined();
  });

  it("is a command after / at the very start", () => {
    expect(word("/|")).toEqual(["command", 0, ""]);
    expect(word("/re|view")).toEqual(["command", 0, "re"]);
    for (const none of ["a /re|", " /re|", "/review x|", "\n/|"]) expect(word(none)).toBeUndefined();
  });

  it("is nothing in a chip, or while text is selected", () => {
    const chips = [{ start: 0, end: 5, path: "a.ts", isName: true }];
    expect(triggerAt(at("@a.t|s "), chips)).toBeUndefined();
    expect(triggerAt(at("@a.ts| "), chips)).toBeUndefined();
    expect(triggerAt({ text: "@a", start: 0, end: 2 }, [])).toBeUndefined();
  });
});

describe("what fits", () => {
  it("puts commands first that start with the word", () => {
    const all = ["compact", "pr-comments", "Commit", "review"].map(command);
    expect(matchCommands(all, "com").map(({ name }) => name)).toEqual(["compact", "Commit", "pr-comments"]);
    expect(matchCommands(all, "")).toEqual(all);
    expect(matchCommands(all, "x")).toEqual([]);
  });

  it("keeps a path that the server would also find", () => {
    expect(couldFit("src/components/Button.tsx", "cmpbtn")).toBe(true);
    expect(couldFit("src/orders.ts", "ORD")).toBe(true);
    expect(couldFit("src/orders.ts", "ordz")).toBe(false);
  });
});

describe("choosing", () => {
  const chips = new Map([["\u00a0a.ts", { path: "src/a.ts" }]]);

  it("replaces the word up to the cursor", () => {
    const field = at("see @or|, then");
    const trigger = triggerAt(field, [])!;
    expect(choose(field, trigger, { kind: "file", path: "src/a b.ts" }, new Map())).toEqual({ start: 4, end: 7, text: "@\u00a0a b.ts ", words: "\u00a0a b.ts", one: { path: "src/a b.ts" } });
    const spaced = at("/re| it");
    expect(choose(spaced, triggerAt(spaced, [])!, { kind: "command", command: command("review") }, new Map())).toEqual({ start: 0, end: 3, text: "/review" });
  });

  it("has a longer name for a second one with the same name", () => {
    const field = at("@or|");
    const words = (item: NameItem | { kind: "file"; path: string }, ...known: [string, Chosen][]) => choose(field, triggerAt(field, [])!, item, new Map(known.map(([words, one]) => [`\u00a0${words}`, one]))).words!.slice(1);
    const opus = (server?: string): NameItem => ({ kind: "name", name: "Opus 5.6", more: `Claude on ${server ?? "This Mac"}`, target: { agent: "claude", model: "opus", ...(server ? { server } : {}) }, away: false });
    expect(words({ kind: "file", path: "test/orders.ts" }, ["orders.ts", { path: "src/orders.ts" }])).toBe("test/orders.ts");
    expect(words({ kind: "file", path: "src/orders.ts" }, ["orders.ts", { path: "src/orders.ts" }])).toBe("orders.ts");
    expect(words(opus())).toBe("Opus 5.6");
    expect(words(opus("b2"), ["Opus 5.6", { target: opus().target }])).toBe("Opus 5.6 (Claude on b2)");
    expect(words(opus("b2"), ["Opus 5.6", { path: "Opus 5.6" }], ["Opus 5.6 (Claude on b2)", { path: "x" }])).toBe("Opus 5.6 (2)");
  });

  it("takes a chip away as one thing", () => {
    expect(chipBefore(at("see @\u00a0a.ts| now"), chips)).toEqual({ start: 4, end: 10, path: "\u00a0a.ts", isName: true });
    expect(chipBefore(at("see @\u00a0a.t|s now"), chips)).toBeUndefined();
    expect(chipBefore(at("see @a.ts| now"), chips)).toBeUndefined();
  });
});

describe("the list while someone types", () => {
  type Ask = { query: string; signal: AbortSignal; answer: (...paths: string[]) => Promise<void>; fail: () => Promise<void> };
  const start = (commands?: AgentCommand[], names: NameItem[] = []) => {
    const asks: Ask[] = [];
    const source: Source = {
      commands: () => commands,
      names: () => names,
      find: (query, signal) => new Promise((resolve, reject) => {
        const settle = async (action: () => void) => { action(); await Promise.resolve(); await Promise.resolve(); };
        asks.push({ query, signal, answer: (...paths) => settle(() => resolve({ paths })), fail: () => settle(() => reject(new Error("no"))) });
      }),
    };
    const list = new Suggestions(source);
    return { list, asks, type: (marked: string) => list.update(at(marked), []), items: () => list.get()?.items };
  };

  it("keeps what still fits until the next answer, and throws late answers away", async () => {
    const { asks, type, items } = start();
    type("@|");
    expect(items()).toBeUndefined();
    await asks[0]!.answer("src/orders.ts", "readme.md");
    expect(items()).toEqual(files("src/orders.ts", "readme.md"));
    type("@o|");
    expect(items()).toEqual(files("src/orders.ts"));
    type("@or|");
    expect(asks.map(({ query, signal }) => [query, signal.aborted])).toEqual([["", false], ["o", true], ["or", false]]);
    await asks[1]!.answer("old.ts");
    expect(items()).toEqual(files("src/orders.ts"));
    await asks[2]!.answer("test/orders.ts", "src/orders.ts");
    expect(items()).toEqual(files("test/orders.ts", "src/orders.ts"));
    // The cursor moved, and the word is the same.
    type("@or|");
    expect(asks).toHaveLength(3);
    type("@or |");
    expect(items()).toBeUndefined();
  });

  it("puts models, agents and servers before the files, also while the files are on their way", async () => {
    const mini: NameItem = { kind: "name", name: "mac-mini", more: "Server, ready", target: { server: "b2" }, away: false };
    const { list, asks, type, items } = start([], [mini]);
    type("@|");
    await asks[0]!.answer("macros.ts");
    expect(items()).toEqual(files("macros.ts"));
    type("@ma|");
    expect(items()).toEqual([mini, ...files("macros.ts")]);
    expect(list.isFor("file")).toBe(true);
    type("@mi|");
    await asks[2]!.answer();
    expect(items()).toEqual([mini]);
  });

  it("moves in a circle, and stays on the same item when the list changes", async () => {
    const { list, type } = start([command("one"), command("two"), command("three")]);
    type("/|");
    const active = () => { const shown = list.get()!; return keyOfItem(shown.items[shown.active]!); };
    list.move(-1);
    expect(active()).toBe("/three");
    list.move(1);
    list.move(1);
    expect(active()).toBe("/two");
    list.refresh();
    expect(active()).toBe("/two");
    type("/t|");
    expect(active()).toBe("/two");
    list.point(1);
    expect(active()).toBe("/three");
  });

  it("stays closed for this word, and opens for the next one", async () => {
    const { list, asks, type, items } = start();
    type("@|");
    await asks[0]!.answer("a.ts");
    list.close();
    type("@a|");
    expect(items()).toBeUndefined();
    expect(asks).toHaveLength(1);
    type("@a and @|");
    await asks[1]!.answer("a.ts");
    expect(items()).toEqual(files("a.ts"));
  });

  it("shows nothing when the server cannot search", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const { asks, type, items } = start();
    type("@|");
    await asks[0]!.fail();
    expect(items()).toBeUndefined();
    type("@a|");
    await asks[1]!.answer("a.ts");
    expect(items()).toEqual(files("a.ts"));
  });
});
