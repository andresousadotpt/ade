import type { AgentOption, ClientMessage } from "./protocol.ts";

/** The choices that agents offer: the model, and how hard it thinks. By session. */
export class Options {
  #send: (message: ClientMessage) => boolean;
  #fetch: (path: string) => Promise<{ options: AgentOption[] }>;
  #changed: () => void;
  #known = new Map<string, AgentOption[]>();
  /** A newer request makes older answers worthless. */
  #turns = new Map<string, number>();
  /** Sessions with a choice that the server has not confirmed. */
  #waiting = new Set<string>();

  constructor(send: (message: ClientMessage) => boolean, fetch: (path: string) => Promise<{ options: AgentOption[] }>, changed: () => void) {
    this.#send = send;
    this.#fetch = fetch;
    this.#changed = changed;
  }

  /** Undefined until load() has an answer. */
  get = (sessionId: string): AgentOption[] | undefined => this.#known.get(sessionId);

  async load(sessionId: string): Promise<void> {
    const turn = (this.#turns.get(sessionId) ?? 0) + 1;
    this.#turns.set(sessionId, turn);
    try {
      const { options } = await this.#fetch(`/sessions/${encodeURIComponent(sessionId)}/options`);
      if (this.#turns.get(sessionId) !== turn) return;
      this.#known.set(sessionId, options);
      this.#changed();
    } catch (error) {
      console.warn("options", error);
    }
  }

  /** What this agent offered the last time. The server never starts an agent to find out. */
  async ofAgent(agent: string): Promise<AgentOption[]> {
    return (await this.#fetch(`/agents/${encodeURIComponent(agent)}/options`)).options;
  }

  /** Shows the choice at once. When the server refuses it, the real one comes back. */
  set(sessionId: string, optionId: string, value: string): boolean {
    const options = this.#known.get(sessionId);
    if (!options || !this.#send({ type: "set_option", sessionId, optionId, value })) return false;
    this.#waiting.add(sessionId);
    // An answer that is on its way was made before this choice.
    this.#turns.set(sessionId, (this.#turns.get(sessionId) ?? 0) + 1);
    this.#known.set(sessionId, options.map((option) => (option.id === optionId ? { ...option, value } : option)));
    this.#changed();
    return true;
  }

  /** The server says that they changed. */
  stale(sessionId: string): void {
    this.#waiting.delete(sessionId);
    if (this.#turns.has(sessionId)) void this.load(sessionId);
  }

  refused(sessionId: string): void {
    if (this.#waiting.has(sessionId)) this.stale(sessionId);
  }

  /** What was asked on the old connection may be lost. */
  connected(): void {
    for (const sessionId of this.#turns.keys()) this.stale(sessionId);
  }

  forget(sessionId?: string): void {
    if (sessionId === undefined) for (const map of [this.#known, this.#turns, this.#waiting]) map.clear();
    else for (const map of [this.#known, this.#turns, this.#waiting]) map.delete(sessionId);
  }
}
