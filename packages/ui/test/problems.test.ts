import type { Problem, Server } from "@ade/client";
import { expect, test } from "vitest";
import { words } from "../src/page.tsx";
import { dismiss, isDismissed, nextEnd, problemsOf, problemWords, readDismissed, signWords, withoutGone, type Dismissed, type Found } from "../src/problems.ts";

const HOUR = 3_600_000;
const GB = 1_000_000_000;
const server = (key: string, name: string, state: Server["state"] = "ready"): Server => ({ key, id: key, name, state, lastSeen: null, machine: undefined });
const disk = (more: Partial<Problem> = {}): Problem => ({ id: "disk:data", kind: "disk", level: "warning", since: 7, free: 3.2 * GB, total: 80 * GB, holds: ["data", "copies"], ...more });
const hetzner = server("a", "hetzner-1");
const mini = server("b", "mac-mini");
const at = (on: Server, more?: Partial<Problem>): Found => ({ server: on, problem: disk(more) });
const NONE: Dismissed = {};
/** A quarter to eleven in the evening, where this runs. */
const NOW = new Date(2027, 0, 1, 22, 45).getTime();

test("until it clears: it stays away for as long as it is the same problem", () => {
  const all = dismiss(NONE, at(hetzner), "clears", NOW);
  expect(isDismissed(NONE, at(hetzner), NOW)).toBe(false);
  expect(isDismissed(all, at(hetzner), NOW)).toBe(true);
  expect(isDismissed(all, at(hetzner, { free: 1.1 * GB }), NOW + 1_000 * HOUR)).toBe(true);
  expect(nextEnd(all, NOW)).toBeUndefined();
  // There was space in between, and now it is another time.
  expect(isDismissed(all, at(hetzner, { since: 8 }), NOW)).toBe(false);
});

test("for 1 hour", () => {
  const all = dismiss(NONE, at(hetzner), "hour", NOW);
  expect(nextEnd(all, NOW)).toBe(NOW + HOUR);
  expect(isDismissed(all, at(hetzner), NOW + HOUR - 1)).toBe(true);
  expect(isDismissed(all, at(hetzner), NOW + HOUR)).toBe(false);
  expect(nextEnd(all, NOW + HOUR)).toBeUndefined();
  expect(isDismissed(all, at(hetzner, { since: 8 }), NOW + 1)).toBe(false);
});

test("until tomorrow: midnight on the clock of this device", () => {
  const all = dismiss(NONE, at(hetzner), "tomorrow", NOW);
  const midnight = new Date(2027, 0, 2).getTime();
  expect(nextEnd(all, NOW)).toBe(midnight);
  expect(isDismissed(all, at(hetzner), midnight - 1)).toBe(true);
  expect(isDismissed(all, at(hetzner), midnight)).toBe(false);
});

test("a dismissed warning that gets worse shows, and a dismissed stronger one doesn't come back as a weaker one", () => {
  const first = dismiss(NONE, at(hetzner), "clears", NOW);
  const worse = at(hetzner, { level: "urgent", free: 0.6 * GB });
  expect(isDismissed(first, worse, NOW)).toBe(false);
  const both = dismiss(first, worse, "hour", NOW);
  expect(isDismissed(both, worse, NOW)).toBe(true);
  // After the hour the stronger one is back, and the weaker one is still dismissed.
  expect(isDismissed(both, worse, NOW + HOUR)).toBe(false);
  expect(isDismissed(both, at(hetzner), NOW + HOUR)).toBe(true);
  const only = dismiss(NONE, worse, "clears", NOW);
  expect(isDismissed(only, at(hetzner), NOW)).toBe(true);
});

test("it counts for one server and one disk", () => {
  const all = dismiss(NONE, at(hetzner), "clears", NOW);
  expect(isDismissed(all, at(mini), NOW)).toBe(false);
  expect(isDismissed(all, at(hetzner, { id: "disk:copies" }), NOW)).toBe(false);
});

test("what is over is not kept", () => {
  let all = dismiss(NONE, at(hetzner), "hour", NOW);
  all = dismiss(all, at(hetzner, { since: 8 }), "clears", NOW);
  expect(Object.values(all)).toEqual([{ since: 8, until: null }]);
  all = dismiss(all, at(mini), "hour", NOW);
  all = dismiss(all, at(mini, { id: "disk:copies" }), "clears", NOW + 2 * HOUR);
  expect(Object.values(all)).toEqual([{ since: 8, until: null }, { since: 7, until: null }]);
});

test("what was saved is read again, and nonsense is nothing", () => {
  const all = dismiss(NONE, at(hetzner), "tomorrow", NOW);
  expect(readDismissed(JSON.stringify(all))).toEqual(all);
  expect(readDismissed(JSON.stringify({ ...all, x: { since: "1", until: null }, y: null, z: { since: 1, until: "late" } }))).toEqual(all);
  for (const text of [null, "", "[", "null", "3"]) expect(readDismissed(text)).toEqual({});
});

test("the worst comes first, and nobody knows about a server that is away", () => {
  const problems: Record<string, Problem[]> = { a: [disk()], b: [disk({ id: "disk:copies", level: "urgent", free: 0.5 * GB })], c: [disk({ free: 2 * GB })] };
  const of = (key: string) => problems[key] ?? [];
  const names = (...servers: Server[]) => problemsOf(servers, of).map(({ server }) => server.name);
  expect(names(hetzner, mini, server("c", "homelab"), server("d", "old"))).toEqual(["mac-mini", "homelab", "hetzner-1"]);
  expect(names(server("a", "hetzner-1", "reconnecting"))).toEqual(["hetzner-1"]);
  for (const state of ["offline", "refused", "connecting"] as const) expect(names(server("a", "hetzner-1", state))).toEqual([]);
});

test("the words name the server, the space and the disk", () => {
  expect(problemWords(at(hetzner))).toEqual({ title: "hetzner-1 is almost out of disk space", about: "3.2 GB left. Agents fail once it is full." });
  expect(problemWords(at(mini, { level: "urgent", free: 640_000_000, holds: ["copies"] }))).toEqual({
    title: "mac-mini has almost no disk space left", about: "640 MB left on the disk with the separate copies. Agents can fail at any moment.",
  });
  expect(problemWords(at(mini, { holds: ["data"] })).about).toBe("3.2 GB left on the disk with the sessions. Agents fail once it is full.");
  // Somebody else chose the name.
  expect(problemWords(at(server("a", "hetz\u202Ener"))).title).not.toContain("\u202E");
  expect(signWords([at(hetzner)])).toBe("hetzner-1 is almost out of disk space");
  expect(signWords([at(hetzner), at(mini)])).toBe("2 servers have a problem");
  expect(signWords([at(hetzner), at(hetzner, { id: "disk:copies" })])).toBe("hetzner-1 has 2 problems");
});

test("nothing stays of a server that is gone", () => {
  const both = dismiss(dismiss(NONE, at(hetzner), "clears", NOW), at(mini), "clears", NOW);
  const kept = withoutGone(both, (key) => key === "b");
  expect([isDismissed(kept, at(hetzner), NOW), isDismissed(kept, at(mini), NOW)]).toEqual([false, true]);
  expect(JSON.stringify(kept)).not.toContain('"a');
  expect(withoutGone({ "not json": { since: 1, until: null } }, () => true)).toEqual({});
});

test("an error that a server wrote has no hidden characters", () => {
  expect(words(new Error("Delete\u202E it\u200B"))).toBe("Delete<U+202E> it<U+200B>");
});
