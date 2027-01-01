import type { AgentCommand } from "./protocol.ts";

/** The commands that the agent of each session announced. */
export class Commands {
  #fetch: (sessionId: string) => Promise<AgentCommand[]>;
  #changed: () => void;
  #known = new Map<string, AgentCommand[]>();
  /** A newer request makes older answers worthless. */
  #turns = new Map<string, number>();

  constructor(fetch: (sessionId: string) => Promise<AgentCommand[]>, changed: () => void) {
    this.#fetch = fetch;
    this.#changed = changed;
  }

  /** Undefined until load() has an answer. */
  get = (sessionId: string): AgentCommand[] | undefined => this.#known.get(sessionId);

  async load(sessionId: string): Promise<void> {
    const turn = (this.#turns.get(sessionId) ?? 0) + 1;
    this.#turns.set(sessionId, turn);
    try {
      const commands = await this.#fetch(sessionId);
      if (this.#turns.get(sessionId) !== turn) return;
      this.#known.set(sessionId, commands);
      this.#changed();
    } catch (error) {
      console.warn("commands", error);
    }
  }

  /** The server says that they changed. */
  stale(sessionId: string): void {
    if (this.#turns.has(sessionId)) void this.load(sessionId);
  }

  /** News from the old connection may be lost. */
  connected(): void {
    for (const sessionId of this.#turns.keys()) this.stale(sessionId);
  }

  forget(sessionId?: string): void {
    for (const map of [this.#known, this.#turns]) {
      if (sessionId === undefined) map.clear();
      else map.delete(sessionId);
    }
  }
}
