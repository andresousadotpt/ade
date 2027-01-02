import type { CodeRef, CodeWatch, Server, Session } from "@ade/client";
import { expect, test } from "vitest";
import { canWatch, othersWords, placeOf, requestOf, requestPage, watchOf, watchWords } from "../src/watch-words.ts";

const item = (number: number, more: Partial<CodeRef> = {}): CodeRef => ({ app: "github", address: "https://github.com", project: "acme/api", kind: "change", number, ...more });
const session = (more: Partial<Session> = {}) => ({ id: "a", live: true, settled: false, items: [item(12)], ...more }) as Session;
const servers = [{ key: "", id: "m1" }, { key: "k2", id: "m2" }, { key: "k3" }] as Server[];

test("only a session with a request and a user can watch", () => {
  expect(requestOf(session({ items: [item(3), item(12), item(7, { kind: "issue" })] }))?.number).toBe(12);
  expect(canWatch(session())).toBe(true);
  const not: Partial<Session>[] = [{ live: false }, { settled: true }, { asker: "b" }, { items: [item(7, { kind: "issue" })] }, { items: undefined }];
  for (const more of not) expect(canWatch(session(more))).toBe(false);
});

test("finds a session on another server", () => {
  expect(placeOf("a", servers)).toEqual({ session: "a", machine: null });
  expect(placeOf("k2~a", servers)).toEqual({ session: "a", machine: "m2" });
  expect(placeOf("k3~a", servers)).toBeUndefined();
  const watches = [{ id: "1", session: "a", machine: "m2" }, { id: "2", session: "a", machine: null }] as CodeWatch[];
  expect(watchOf(watches, "a", servers)?.id).toBe("2");
  expect(watchOf(watches, "k2~a", servers)?.id).toBe("1");
  expect(watchOf(watches, "b", servers)).toBeUndefined();
});

test("says what it does, and why it ended", () => {
  const say = (more: Partial<CodeWatch>) => watchWords({ item: item(12), problem: null, ended: null, ...more });
  expect(say({})).toBe("Watching PR #12");
  expect(say({ problem: "The agent\u202e waits" })).not.toContain("\u202e");
  expect(say({ ended: "merged" })).toBe("PR #12 is merged");
  expect(say({ item: item(5, { app: "gitlab" }), ended: "quiet" })).toBe("ADE stopped watching MR !5, because there was no news for 7 days");
  expect([1, 2].map(othersWords)).toEqual(["1 comment of other people", "2 comments of other people"]);
});

test("knows the page of a request", () => {
  expect(requestPage(item(12))).toBe("https://github.com/acme/api/pull/12");
  expect(requestPage(item(5, { app: "gitlab", address: "https://git.acme.dev/lab", project: "a/b/c d" }))).toBe("https://git.acme.dev/lab/a/b/c%20d/-/merge_requests/5");
});
