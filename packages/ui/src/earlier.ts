import type { AllWritten } from "@ade/client";

type Message = AllWritten["messages"][number];

/** The way through what the user wrote before. The server has it, and gives it in parts, the newest first. */
export class Earlier {
  #ask: (before?: number) => Promise<AllWritten>;
  #all: Message[] = [];
  #more = true;
  /** The row of the oldest message that came, also when it was left out. */
  #oldest: number | undefined;
  /** In `#all`. Before the newest one is the empty box. */
  #at = -1;
  /** An answer is on its way. Until then, the keys do nothing. */
  asks = false;

  constructor(ask: (before?: number) => Promise<AllWritten>) {
    this.#ask = ask;
  }

  /** From the empty box. There can be newer messages than the last time. */
  begin(): void {
    this.#all = [];
    this.#more = true;
    this.#oldest = undefined;
    this.#at = -1;
  }

  /** The message that comes now, "empty" after the newest one, or nothing at an end. */
  async go(way: "back" | "forward"): Promise<Message | "empty" | undefined> {
    if (this.asks || (way === "forward" && this.#at < 0)) return undefined;
    if (way === "forward") return this.#all[--this.#at] ?? "empty";
    // All of a part can be the same as the message before it.
    while (this.#at + 1 >= this.#all.length) {
      if (!this.#more) return undefined;
      this.asks = true;
      try {
        const { messages, more } = await this.#ask(this.#oldest);
        this.#oldest = messages.at(-1)?.row;
        this.#more = more && messages.length > 0;
        for (const message of messages) if (message.text !== this.#all.at(-1)?.text) this.#all.push(message);
      } catch {
        // The server is away or too old. The app says that elsewhere.
        return undefined;
      } finally {
        this.asks = false;
      }
    }
    return this.#all[++this.#at];
  }
}
