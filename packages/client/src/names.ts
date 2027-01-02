import type { NamedAgent, NamedServer } from "./protocol.ts";

/** Whom the agent of a session can give work to. `there`: the agents of the other servers, by their ids. Null when one did not answer. */
export type Names = { agents: NamedAgent[]; servers: NamedServer[]; there: ReadonlyMap<string, NamedAgent[] | null> };
type Answer = { agents: NamedAgent[]; servers?: NamedServer[] | undefined };

/** What an agent offers, and which links there are, changes seldom. */
const FRESH = 60_000;
/** After a failure. An older server never knows it, and each letter asks. */
const AGAIN = 10_000;

/** The models, agents and servers for `@`, by session. docs/chat.md is the contract. */
export class NamesOf {
  #fetch: (sessionId: string, server?: string) => Promise<Answer>;
  #changed: () => void;
  #known = new Map<string, Names>();
  #asked = new Map<string, number>();

  constructor(fetch: (sessionId: string, server?: string) => Promise<Answer>, changed: () => void) {
    this.#fetch = fetch;
    this.#changed = changed;
  }

  /** Undefined until the server has said it. */
  get = (sessionId: string): Names | undefined => this.#known.get(sessionId);

  /** Does nothing when the last answer is new. The servers of the links answer later, each for itself. */
  async load(sessionId: string, now = Date.now()): Promise<void> {
    if (now - (this.#asked.get(sessionId) ?? Number.NEGATIVE_INFINITY) < FRESH) return;
    this.#asked.set(sessionId, now);
    const isNewest = () => this.#asked.get(sessionId) === now;
    try {
      const { agents, servers = [] } = await this.#fetch(sessionId);
      if (!isNewest()) return;
      const before = this.#known.get(sessionId)?.there;
      const wanted = servers.filter((server) => server.agents);
      const there = new Map(wanted.flatMap(({ machine }) => (before?.has(machine) ? [[machine, before.get(machine)!] as const] : [])));
      this.#put(sessionId, { agents, servers, there });
      await Promise.all(wanted.map(async ({ machine }) => {
        const found = await this.#fetch(sessionId, machine).then(({ agents }) => agents, () => null);
        const known = this.#known.get(sessionId);
        if (isNewest() && known) this.#put(sessionId, { ...known, there: new Map(known.there).set(machine, found) });
      }));
    } catch (error) {
      console.warn("names", error);
      if (isNewest()) this.#asked.set(sessionId, now - FRESH + AGAIN);
    }
  }

  forget(sessionId?: string): void {
    for (const map of [this.#known, this.#asked]) {
      if (sessionId === undefined) map.clear();
      else map.delete(sessionId);
    }
  }

  #put(sessionId: string, names: Names): void {
    this.#known.set(sessionId, names);
    this.#changed();
  }
}
