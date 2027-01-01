import { expect, test } from "vitest";
import { few, nameWithKey } from "../src/backup-names.ts";
import { keyWords } from "../src/server-words.ts";

test("a sentence should name five servers and count the rest", () => {
  const names = Array.from({ length: 7 }, (_, n) => `server-${n}`);
  expect(few(names.slice(0, 5))).toEqual(names.slice(0, 5));
  expect(few(names)).toEqual([...names.slice(0, 5), "2 more"]);
});

test("a name that could be another one should come with its key", () => {
  const [a, b] = ["a".repeat(64), "b".repeat(64)];
  const servers = [{ id: a, name: "hetzner-1" }, { id: b, name: "mac-mini" }];
  expect(nameWithKey(a, "hetzner-1", servers)).toBe("hetzner-1");
  expect(nameWithKey(b, "hetzner-1", servers)).toBe(`hetzner-1 (${keyWords(b)})`);
  // With another kind of hyphen.
  expect(nameWithKey(b, "hetzner\u20111", servers)).toContain(keyWords(b));
});
