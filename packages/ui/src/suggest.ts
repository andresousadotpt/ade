import type { AgentCommand, Mention } from "@ade/client";
import { chipsIn, wordsFor, wordsForFile, type AllChosen } from "./chosen.ts";
import { matchNames, type Chosen, type NameItem } from "./names.ts";

// The lists for `@` and `/` in the composer, without the page. suggestions.tsx draws them.

/** The word before the cursor that opens a list. `query` is without its sign. */
export type Trigger = { kind: "file" | "command"; start: number; end: number; query: string };
export type Item = { kind: "file"; path: string } | { kind: "command"; command: AgentCommand } | NameItem;
export type Shown = { trigger: Trigger; items: Item[]; active: number };
export type FieldText = { text: string; start: number; end: number };

/** Longer words are not a part of a path that someone types. */
const LONGEST = 300;

export function triggerAt({ text, start, end }: FieldText, mentions: readonly Mention[]): Trigger | undefined {
  // Inside a chip, or right behind it, there is nothing to choose.
  if (start !== end || mentions.some((m) => m.start < end && end <= m.end)) return undefined;
  const before = text.slice(Math.max(0, end - LONGEST), end);
  const word = /\S*$/.exec(before)![0];
  if (word.length === LONGEST) return undefined;
  const from = end - word.length;
  if (from === 0 && word.startsWith("/")) return { kind: "command", start: 0, end, query: word.slice(1) };
  const at = word.startsWith("@") ? 0 : word.indexOf("(@") + 1;
  return word[at] === "@" ? { kind: "file", start: from + at, end, query: word.slice(at + 1) } : undefined;
}

/** Names that start with the query first. Otherwise the agent's own order. */
export function matchCommands(commands: readonly AgentCommand[], query: string): AgentCommand[] {
  const wanted = query.toLowerCase();
  const at = commands.map((command) => ({ command, at: command.name.toLowerCase().indexOf(wanted) }));
  return [...at.filter((one) => one.at === 0), ...at.filter((one) => one.at > 0)].map(({ command }) => command);
}

/** The server would also find this path: all letters are there, in this order. */
export function couldFit(path: string, query: string): boolean {
  const wanted = query.toLowerCase();
  let at = 0;
  for (const letter of path.toLowerCase()) if (wanted.startsWith(letter, at)) at += letter.length;
  return at >= wanted.length;
}

export const keyOfItem = (item: Item): string => (item.kind === "file" ? `@${item.path}` : item.kind === "command" ? `/${item.command.name}` : JSON.stringify(Object.entries(item.target).sort()));
const sameItem = (a: Item, b: Item) => keyOfItem(a) === keyOfItem(b);

export type Source = {
  /** Undefined while nobody knows them. */
  commands: () => readonly AgentCommand[] | undefined;
  /** Models, agents and servers. */
  names: () => readonly NameItem[];
  /** Undefined when the session has no folder. */
  find: ((query: string, signal: AbortSignal) => Promise<{ paths: string[] }>) | undefined;
};

/** Decides what the list shows while someone types. The last answer stays until the next one is there. */
export class Suggestions {
  #source: Source;
  #listeners = new Set<() => void>();
  #shown: Shown | undefined;
  #trigger: Trigger | undefined;
  /** The user closed the list for the word that starts here. */
  #closed: number | undefined;
  #found: string[] = [];
  #request: { query: string; stop: AbortController } | undefined;

  constructor(source: Source) {
    this.#source = source;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => void this.#listeners.delete(listener);
  };
  get = (): Shown | undefined => this.#shown;
  /** Also while nothing fits. */
  isFor = (kind: Trigger["kind"]): boolean => this.#closed === undefined && this.#trigger?.kind === kind;

  /** After each change of the text or the cursor. */
  update(field: FieldText, mentions: readonly Mention[]): void {
    const trigger = triggerAt(field, mentions);
    if (trigger?.start !== this.#closed || !trigger) this.#closed = undefined;
    const before = this.#trigger;
    if (!trigger && !before) return;
    if (trigger && before && trigger.kind === before.kind && trigger.start === before.start && trigger.query === before.query) return;
    this.#trigger = trigger;
    if (trigger?.kind !== "file" || trigger.start !== before?.start) this.#found = [];
    if (trigger?.kind === "file" && this.#closed === undefined) void this.#ask(trigger.query);
    else this.#stop();
    this.refresh();
  }

  /** Also when the commands of the agent changed, or the names. */
  refresh(): void {
    const trigger = this.#closed === undefined ? this.#trigger : undefined;
    const items: Item[] = !trigger ? []
      : trigger.kind === "command" ? matchCommands(this.#source.commands() ?? [], trigger.query).map((command) => ({ kind: "command", command }))
      : [...matchNames(this.#source.names(), trigger.query), ...this.#found.filter((path) => couldFit(path, trigger.query)).map((path) => ({ kind: "file" as const, path }))];
    if (!trigger || items.length === 0) {
      if (this.#shown) this.#show(undefined);
      return;
    }
    const was = this.#shown;
    const chosen = was && was.trigger.query === trigger.query ? was.items[was.active]! : undefined;
    const active = chosen ? items.findIndex((item) => sameItem(item, chosen)) : 0;
    this.#show({ trigger, items, active: Math.max(0, active) });
  }

  move(step: 1 | -1): void {
    const shown = this.#shown;
    if (shown) this.point((shown.active + step + shown.items.length) % shown.items.length);
  }
  point(active: number): void {
    if (this.#shown && this.#shown.active !== active) this.#show({ ...this.#shown, active });
  }

  /** The list stays away until another word starts. */
  close(): void {
    this.#closed = this.#trigger?.start;
    this.#stop();
    if (this.#shown) this.#show(undefined);
  }

  /** The field is gone or lost the cursor. */
  leave(): void {
    this.#trigger = undefined;
    this.#closed = undefined;
    this.#found = [];
    this.#stop();
    if (this.#shown) this.#show(undefined);
  }

  #show(shown: Shown | undefined): void {
    this.#shown = shown;
    for (const listener of this.#listeners) listener();
  }

  #stop(): void {
    this.#request?.stop.abort();
    this.#request = undefined;
  }

  async #ask(query: string): Promise<void> {
    if (!this.#source.find || this.#request?.query === query) return;
    this.#stop();
    const request = { query, stop: new AbortController() };
    this.#request = request;
    try {
      const { paths } = await this.#source.find(query, request.stop.signal);
      if (this.#request !== request) return;
      this.#found = paths;
    } catch (error) {
      if (this.#request !== request) return;
      console.warn("find", error);
      this.#found = [];
    }
    this.#request = undefined;
    this.refresh();
  }
}

/** What the text becomes when this item is chosen: what to put in, and where. `words` stand after the `@` for what was chosen. */
export function choose({ text }: FieldText, { start, end }: Trigger, item: Item, chosen: AllChosen): { start: number; end: number; text: string; words?: string; one?: Chosen } {
  const after = /^\s/.test(text.slice(end)) ? "" : " ";
  if (item.kind === "command") return { start, end, text: `/${item.command.name}${after}` };
  const one: Chosen = item.kind === "file" ? { path: item.path } : { target: item.target };
  const words = item.kind === "file" ? wordsForFile(item.path, chosen) : wordsFor(one, item.words ?? item.name, `${item.name} (${item.more})`, chosen);
  return { start, end, text: `@${words}${after}`, words, one };
}

/** The chip that one Backspace takes away. */
export const chipBefore = ({ text, start, end }: FieldText, chosen: AllChosen): Mention | undefined =>
  start === end ? chipsIn(text, chosen).find((mention) => mention.end === end) : undefined;
