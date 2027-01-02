import type { Version } from "@ade/client";
import type { Personal } from "./personal.ts";

// Keeps chosen settings of this computer the same as those of the group. docs/settings.md is the contract.

/** `seen`: the last version that this computer took or wrote over. `waits`: a change from here is not in the group yet. `wrote`:
 * when this computer wrote it, because the app can still have an older version in its memory. */
type State = { seen?: string; waits?: true; wrote?: number };
export type Group = {
  /** Undefined when nobody has written it. */
  item: (name: string) => Version | undefined;
  /** The group is known, so that a missing item really is missing. */
  known: () => boolean;
  /** Says when the version is from that counts then. */
  save: (name: string, content: unknown) => Promise<number | undefined>;
};
export type Store = Pick<Storage, "getItem" | "setItem">;

const KEY = "ade:synced";
const versionOf = ({ by, at }: Version) => `${by} ${at}`;

export class Sync {
  #all: readonly Personal[];
  #group: Group;
  #store: Store;
  #states: Map<string, State>;
  #sending = new Set<string>();
  #taking = false;
  #listeners = new Set<() => void>();
  #on: readonly string[];

  constructor(all: readonly Personal[], group: Group, store: Store) {
    this.#all = all;
    this.#group = group;
    this.#store = store;
    this.#states = read(store.getItem(KEY), all);
    this.#on = [...this.#states.keys()];
    for (const one of all) one.subscribe(() => this.#changed(one));
  }

  /** The names of the synced ones. The same list until it changes. */
  on = (): readonly string[] => this.#on;
  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => void this.#listeners.delete(listener);
  };

  /** What the group has for it, when this computer can use that. */
  there(one: Personal): { content: unknown; by: string; at: number } | undefined {
    const item = this.#group.item(one.name);
    const content = item && one.check(item.content);
    return item && content !== undefined ? { content, by: item.by, at: item.at } : undefined;
  }

  turnOn(one: Personal): void {
    this.#states.set(one.name, this.there(one) ? {} : { waits: true });
    this.#keep();
    this.look();
  }
  /** This computer keeps the value that it has. */
  turnOff(one: Personal): void {
    this.#states.delete(one.name);
    this.#keep();
  }

  /** The group has news, or can be reached again. */
  look = (): void => {
    if (!this.#group.known()) return;
    for (const one of this.#all) {
      const state = this.#states.get(one.name);
      if (!state) continue;
      // Before anything is taken, so that no change from here gets lost.
      if (state.waits) void this.#send(one);
      else this.#take(one, state);
    }
  };

  #take(one: Personal, state: State): void {
    const item = this.#group.item(one.name);
    if (!item || versionOf(item) === state.seen || item.at < (state.wrote ?? 0)) return;
    const found = this.there(one);
    if (found && JSON.stringify(found.content) !== JSON.stringify(one.get())) {
      this.#taking = true;
      try {
        one.set(found.content);
      } finally {
        this.#taking = false;
      }
    }
    this.#states.set(one.name, { seen: versionOf(item) });
    this.#keep();
  }

  #changed(one: Personal): void {
    const state = this.#states.get(one.name);
    if (!state || this.#taking) return;
    state.waits = true;
    this.#keep();
    if (this.#group.known()) void this.#send(one);
  }

  /** One at a time. What changes meanwhile goes after it. Without an answer it waits until `look()`. */
  async #send(one: Personal): Promise<void> {
    if (this.#sending.has(one.name)) return;
    this.#sending.add(one.name);
    try {
      for (let sent: string | undefined; this.#states.get(one.name)?.waits; ) {
        const content = one.get();
        const text = JSON.stringify(content);
        if (text === sent) {
          delete this.#states.get(one.name)!.waits;
          this.#keep();
          break;
        }
        const wrote = await this.#group.save(one.name, content);
        const state = this.#states.get(one.name);
        if (state && wrote !== undefined) state.wrote = wrote;
        sent = text;
      }
    } catch (error) {
      console.warn("sync", error);
    } finally {
      this.#sending.delete(one.name);
    }
  }

  #keep(): void {
    const on = [...this.#states.keys()];
    this.#store.setItem(KEY, JSON.stringify(Object.fromEntries(this.#states)));
    if (on.join() === this.#on.join()) return;
    this.#on = on;
    for (const listener of this.#listeners) listener();
  }
}

function read(saved: string | null, all: readonly Personal[]): Map<string, State> {
  const states = new Map<string, State>();
  try {
    const found = JSON.parse(saved ?? "{}") as Record<string, State | undefined>;
    for (const { name } of all) {
      const one = found[name];
      if (one) states.set(name, { ...(typeof one.seen === "string" ? { seen: one.seen } : {}), ...(one.waits ? { waits: true } : {}) });
    }
  } catch {
    // Chosen again.
  }
  return states;
}
