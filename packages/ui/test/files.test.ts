import { describe, expect, it, vi } from "vitest";
import { changeWords, fileLines, MOST_LINES, moveIn, shownFolders, splitPath, treeRows, type Listing } from "../src/file-tree.ts";
import { commandFor } from "../src/keys.ts";

const folder = (...names: string[]): Listing => ({
  entries: names.map((name) => (name.endsWith("/") ? { name: name.slice(0, -1), kind: "folder", bytes: 0 } : { name, kind: "file", bytes: 1 })), more: 0,
});
const listings = new Map<string, Listing>([["", folder("src/", "test/", "readme.md")], ["src", folder("reports/", "a.ts")], ["src/reports", folder("orders.ts")]]);

describe("the file tree", () => {
  it("shows what is in open folders, under their names", () => {
    const rows = treeRows(listings, new Set(["src", "src/reports"]));
    expect(rows.map(({ depth, path, at, of }) => [depth, path, at, of])).toEqual([
      [0, "src", 1, 3], [1, "src/reports", 1, 2], [2, "src/reports/orders.ts", 1, 1], [1, "src/a.ts", 2, 2], [0, "test", 2, 3], [0, "readme.md", 3, 3],
    ]);
    // A folder that is open inside a closed one is not asked for.
    expect(shownFolders(listings, new Set(["src/reports", "test"]))).toEqual(["", "test"]);
  });

  it("says what is missing", () => {
    const names = (listing?: Listing) => treeRows(new Map(listing ? [["", listing]] : []), new Set()).map(({ kind, name }) => [kind, name]);
    expect(names()).toEqual([["note", "Loading"]]);
    expect(names(folder())).toEqual([["note", "This folder is empty"]]);
    expect(names({ problem: "No such folder" })).toEqual([["note", "No such folder"]]);
    expect(names({ entries: [{ name: "a", kind: "link", bytes: 0 }], more: 7 })).toEqual([["link", "a"], ["note", "7 more are not shown"]]);
  });

  it("moves with the keys", () => {
    const rows = treeRows(listings, new Set(["src"]));
    const press = (at: number, key: string) => moveIn(rows, at, key);
    expect([press(0, "ArrowDown"), press(0, "ArrowUp"), press(4, "ArrowDown"), press(2, "Home"), press(0, "End")]).toEqual([{ to: 1 }, { to: 0 }, { to: 4 }, { to: 0 }, { to: 4 }]);
    // Right goes into an open folder and opens a closed one. Left closes it, or goes to the folder around it.
    expect([press(0, "ArrowRight"), press(1, "ArrowRight"), press(2, "ArrowRight")]).toEqual([{ to: 1 }, { flip: "src/reports" }, undefined]);
    expect([press(0, "ArrowLeft"), press(2, "ArrowLeft"), press(4, "ArrowLeft")]).toEqual([{ flip: "src" }, { to: 0 }, undefined]);
    expect(press(0, "a")).toBeUndefined();
  });
});

describe("files", () => {
  it("are named by their last part, and what happened to them", () => {
    expect([splitPath("src/reports/a.ts"), splitPath("a.ts")]).toEqual([{ name: "a.ts", folder: "src/reports" }, { name: "a.ts", folder: "" }]);
    const words = (status: "added" | "changed" | "deleted" | "renamed", added = 0, removed = 0, binary = false) => changeWords({ status, added, removed, binary });
    expect([words("added", 9), words("changed", 24, 61), words("deleted", 0, 5), words("renamed", 1), words("renamed"), words("changed", 0, 0, true)]).toEqual(["new", "+24 −61", "deleted", "renamed +1", "renamed", "changed"]);
  });

  it("become lines, with a limit", () => {
    expect(fileLines("a\r\n\tb\n\nc\n")).toEqual({ lines: ["a", "\tb", "", "c"], longest: 5, cut: false });
    expect(fileLines("a\n\n").lines).toEqual(["a", ""]);
    expect(fileLines("")).toEqual({ lines: [], longest: 0, cut: false });
    const many = fileLines("\n".repeat(MOST_LINES + 5));
    expect([many.lines.length, many.cut]).toEqual([MOST_LINES, true]);
  });

  it("open with a key, but not while typing", () => {
    const key = { code: "KeyF", altKey: true, metaKey: false, ctrlKey: false, shiftKey: false };
    expect([commandFor(key, true, false), commandFor(key, true, true)]).toEqual(["files", undefined]);
  });
});

it("each session remembers its tool, also from before there were files", async () => {
  const saved = new Map<string, string>();
  vi.stubGlobal("localStorage", { getItem: (key: string) => saved.get(key) ?? null, setItem: (key: string, value: string) => void saved.set(key, value) });
  const { readOpen, rememberTool } = await import("../src/tools.ts");
  expect([...readOpen('["s1","s2"]')]).toEqual([["s1", "changes"], ["s2", "changes"]]);
  expect([...readOpen('[["s1","files"],["s2","terminal"],[3,"files"],"s4"]')]).toEqual([["s1", "files"], ["s4", "changes"]]);
  expect([...readOpen("{"), ...readOpen('{"a":1}'), ...readOpen(null)]).toEqual([]);
  rememberTool("s1", "files");
  rememberTool("s2", "terminal");
  expect([...readOpen([...saved.values()][0]!)]).toEqual([["s1", "files"]]);
  vi.unstubAllGlobals();
});
