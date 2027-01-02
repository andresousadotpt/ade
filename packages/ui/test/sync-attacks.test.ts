import type { Version } from "@ade/client";
import { beforeEach, expect, test, vi } from "vitest";
import type { Personal } from "../src/personal.ts";
import { Sync, type Group } from "../src/sync.ts";

// Attacks on the sync of personal settings, by a second reader: does a change of the user get lost?

const saved = new Map<string, string>();
const store = { getItem: (key: string) => saved.get(key) ?? null, setItem: (key: string, value: string) => void saved.set(key, value) };
const settle = () => new Promise((resolve) => setTimeout(resolve));
function setting(value: number): Personal & { user: (value: number) => void; seen: number[] } {
  const listeners = new Set<() => void>();
  const seen: number[] = [];
  const set = (next: unknown) => {
    value = next as number;
    seen.push(value);
    for (const listener of listeners) listener();
  };
  return { name: "size", title: "Size", icon: "star", get: () => value, set, user: set, seen, subscribe: (one) => { listeners.add(one); return () => listeners.delete(one); }, check: (content) => (typeof content === "number" ? content : undefined), words: String };
}

/** What the app has read, and what the server has. The app reads it a moment later. */
let read: Version | undefined;
let server: Version | undefined;
let clock: number;
const group: Group = {
  item: () => read,
  known: () => true,
  save: async (_, content) => { await settle(); server = { content, by: "me", at: ++clock }; return clock; },
};
const others = (content: unknown) => void (read = server = { content, by: "other", at: ++clock });
beforeEach(() => {
  saved.clear();
  read = server = undefined;
  clock = 10;
  vi.spyOn(console, "warn").mockImplementation(() => {});
});

test("a change stays while the app has not read again what it saved", async () => {
  others(5);
  const size = setting(5);
  const sync = new Sync([size], group, store);
  sync.turnOn(size);
  // Another computer and the user change it at the same time.
  size.user(2);
  others(9);
  await vi.waitFor(() => expect(server?.content).toBe(2));
  await settle();
  size.seen.length = 0;
  sync.look();
  // The server has the 2 already, and it is the newer one.
  expect(size.seen).toEqual([]);
  expect(size.get()).toBe(2);
});

test("the last change counts in the end", async () => {
  others(5);
  const size = setting(5);
  const sync = new Sync([size], group, store);
  sync.turnOn(size);
  size.user(2);
  others(9);
  await vi.waitFor(() => expect(server?.content).toBe(2));
  sync.look();
  read = server;
  sync.look();
  await settle();
  expect([size.get(), server?.content]).toEqual([2, 2]);
});

test("odd content of another computer changes nothing and is not answered", async () => {
  others(5);
  const size = setting(5);
  const sync = new Sync([size], group, store);
  sync.turnOn(size);
  for (const odd of [null, "x".repeat(100_000), { __proto__: 1 }, [], true]) {
    others(odd);
    sync.look();
  }
  await settle();
  expect([size.get(), (server as Version).by]).toEqual([5, "other"]);
});
