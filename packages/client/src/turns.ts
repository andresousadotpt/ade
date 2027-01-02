import type { Turn } from "./protocol.ts";

/** The turns of one session, in the order of the chat. */
export class Turns {
  /** Undefined until the server or the cache said something. */
  all: Turn[] | undefined;
  /** Goes up with each change. */
  version = 0;
  #asked = 0;
  /** What the socket said since the last request. It is newer than the answer. */
  #news: Turn[] = [];

  get last(): Turn | undefined {
    return this.all?.at(-1);
  }

  /** Call before a request, and give its answer to the returned function. */
  asking(): (turns: Turn[]) => void {
    const turn = ++this.#asked;
    this.#news = [];
    return (turns) => {
      if (turn === this.#asked) this.set(turns, this.#news);
    };
  }

  set(turns: Turn[], news: Turn[] = []): void {
    const byStart = new Map([...turns, ...news].map((turn) => [turn.start, turn]));
    const all = [...byStart.values()].sort((a, b) => a.start - b.start);
    // The same again is no news, and nothing has to be counted again.
    if (this.all && JSON.stringify(all) === JSON.stringify(this.all)) return;
    this.all = all;
    this.version++;
  }

  /** The rows from this one on are gone, and the turns that began there. */
  cut(row: number): void {
    // An answer that is on its way still has them.
    this.#asked++;
    if (this.all) this.set(this.all.filter(({ start }) => start < row));
  }

  /** One turn started or ended. Returns true when it is a new one. */
  put(turn: Turn): boolean {
    this.#news.push(turn);
    const isNew = !this.all?.some(({ start }) => start === turn.start);
    this.set(this.all ?? [], [turn]);
    return isNew;
  }
}
