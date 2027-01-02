import type { Version } from "@ade/client";
import { beforeEach, expect, test, vi } from "vitest";
import type { Personal } from "../src/personal.ts";
import { Sync, type Group } from "../src/sync.ts";

const ME = "me";
const saved = new Map<string, string>();
const store = { getItem: (key: string) => saved.get(key) ?? null, setItem: (key: string, value: string) => void saved.set(key, value) };
const settle = () => new Promise((resolve) => setTimeout(resolve));

/** One setting with a number, as its page would keep it. */
function setting(value: number): Personal & { user: (value: number) => void } {
  const listeners = new Set<() => void>();
  const set = (next: unknown) => {
    value = next as number;
    for (const listener of listeners) listener();
  };
  return { name: "size", title: "Size", icon: "star", get: () => value, set, user: set, subscribe: (one) => { listeners.add(one); return () => listeners.delete(one); }, check: (content) => (typeof content === "number" ? content : undefined), words: String };
}

let item: Version | undefined;
let clock: number;
let known: boolean;
let away: boolean;
const group: Group = {
  item: () => item,
  known: () => known,
  save: vi.fn(async (_, content) => {
    await settle();
    if (away) throw new Error("away");
    item = { content, by: ME, at: ++clock };
    return clock;
  }),
};
const others = (content: unknown) => void (item = { content, by: "other", at: ++clock });

beforeEach(() => {
  saved.clear();
  item = undefined;
  clock = 10;
  known = true;
  away = false;
  vi.mocked(group.save).mockClear();
  vi.spyOn(console, "warn").mockImplementation(() => {});
});

test("nothing leaves this computer or comes in before the user turns it on", async () => {
  const size = setting(1);
  const sync = new Sync([size], group, store);
  others(5);
  sync.look();
  size.user(2);
  await settle();
  expect([size.get(), group.save]).toEqual([2, expect.objectContaining({})]);
  expect(group.save).not.toHaveBeenCalled();
});

test("the value of the group comes here, and without one this computer gives its own", async () => {
  others(5);
  const size = setting(1);
  const sync = new Sync([size], group, store);
  sync.turnOn(size);
  expect(size.get()).toBe(5);
  expect(group.save).not.toHaveBeenCalled();

  item = undefined;
  const first = setting(3);
  saved.clear();
  const own = new Sync([first], group, store);
  own.turnOn(first);
  await vi.waitFor(() => expect(item?.content).toBe(3));
  expect(own.on()).toEqual(["size"]);
});

test("a change goes both ways, and what came in is not sent back", async () => {
  const size = setting(1);
  const sync = new Sync([size], group, store);
  sync.turnOn(size);
  await vi.waitFor(() => expect(item?.content).toBe(1));
  sync.look();
  size.user(2);
  await vi.waitFor(() => expect(item?.content).toBe(2));
  sync.look();
  const sent = vi.mocked(group.save).mock.calls.length;
  others(7);
  sync.look();
  await settle();
  expect(size.get()).toBe(7);
  expect(group.save).toHaveBeenCalledTimes(sent);
  // Nobody has written anything new, so a change here stays while it is on its way.
  size.user(8);
  sync.look();
  expect(size.get()).toBe(8);
  await vi.waitFor(() => expect(item?.content).toBe(8));
});

test("a change that could not be sent goes out at the next start, before anything is taken", async () => {
  const size = setting(1);
  const sync = new Sync([size], group, store);
  sync.turnOn(size);
  await vi.waitFor(() => expect(item?.content).toBe(1));
  sync.look();
  await settle();
  away = true;
  size.user(4);
  await settle();
  await settle();
  others(9);
  away = false;
  const again = setting(4);
  new Sync([again], group, store).look();
  await vi.waitFor(() => expect(item?.content).toBe(4));
  expect(again.get()).toBe(4);
});

test("only the last of many changes has to arrive", async () => {
  const size = setting(0);
  const sync = new Sync([size], group, store);
  sync.turnOn(size);
  for (let i = 1; i <= 20; i++) size.user(i);
  await vi.waitFor(() => expect(item?.content).toBe(20));
  await settle();
  expect(vi.mocked(group.save).mock.calls.length).toBeLessThan(4);
  expect(saved.get("ade:synced")).not.toContain("waits");
});

test("turned off, this computer keeps what it has", async () => {
  others(5);
  const size = setting(1);
  const sync = new Sync([size], group, store);
  sync.turnOn(size);
  sync.turnOff(size);
  others(6);
  sync.look();
  size.user(3);
  await settle();
  expect([size.get(), item?.content, sync.on()]).toEqual([3, 6, []]);
});

test("content that is no such setting is not taken, and an unknown group gets nothing", async () => {
  others({ evil: true });
  const size = setting(1);
  const sync = new Sync([size], group, store);
  known = false;
  sync.look();
  others(2);
  known = true;
  sync.turnOn(size);
  others("large");
  sync.look();
  await settle();
  expect([size.get(), sync.there(size)]).toEqual([2, undefined]);
  expect(group.save).not.toHaveBeenCalled();
});

test("a list that can't be read counts as nothing chosen", () => {
  for (const text of ["{", "[]", "3", '{"other":{}}']) {
    saved.set("ade:synced", text);
    expect(new Sync([setting(1)], group, store).on()).toEqual([]);
  }
});
