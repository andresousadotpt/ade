import type { AdeClient, TerminalRun } from "@ade/client";

/** Ids of different servers can be the same. */
export type Asked = TerminalRun & { server: string };
export const keyOf = ({ server, id }: Asked): string => `${server} ${id}`;

/** What is needed of the app's servers. */
type Servers = { servers: () => { key: string }[]; server: (key: string) => Pick<AdeClient, "isConnected" | "runs"> | undefined };

/** Commands from `ade run` in a terminal that wait, from every server. No server waits for the answer of another one. */
export class WaitingRuns {
  #from: Servers;
  /** Runs after a change. `news`: there is one that was not there before. */
  #changed: (news: boolean) => void;
  #lists = new Map<string, Asked[]>();
  /** A newer question makes an older answer of the same server worthless. */
  #turns = new Map<string, number>();
  #all: readonly Asked[] = [];

  constructor(from: Servers, changed: (news: boolean) => void) {
    this.#from = from;
    this.#changed = changed;
  }

  /** The oldest of each server first. It is another list after a change. */
  all = (): readonly Asked[] => this.#all;

  load = (): void => {
    for (const { key } of this.#from.servers()) void this.ask(key);
    // Also for servers that went away.
    this.#show();
  };

  ask = async (key: string): Promise<void> => {
    const turn = (this.#turns.get(key) ?? 0) + 1;
    this.#turns.set(key, turn);
    const from = this.#from.server(key);
    if (!from?.isConnected()) {
      // One that is away can't ask now, and its question must not stay over the page. The one here is back in a moment.
      if (key !== "") this.#lists.delete(key);
      return this.#show();
    }
    let list: Asked[] = [];
    try {
      list = (await from.runs()).runs.map((run) => ({ ...run, server: key }));
    } catch (error) {
      console.warn("runs", error instanceof Error ? error.message : "");
    }
    if (turn !== this.#turns.get(key)) return;
    this.#lists.set(key, list);
    this.#show();
  };

  #show(): void {
    const next = this.#from.servers().flatMap(({ key }) => this.#lists.get(key) ?? []);
    const old = new Set(this.#all.map(keyOf));
    if (next.length === old.size && next.every((one, i) => keyOf(one) === keyOf(this.#all[i]!))) return;
    this.#all = next;
    this.#changed(next.some((one) => !old.has(keyOf(one))));
  }
}
