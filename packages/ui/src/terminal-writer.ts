import { FrameLoop } from "@ade/client";

/** Time one frame may give to a printing terminal. The rest of the frame is for typing and scrolling. */
const TARGET_MS = 4;
const MIN_BYTES = 4 * 1024;
const MAX_BYTES = 256 * 1024;
/** A terminal that prints without end is drawn at most this often. Nobody can read it faster. */
const BUSY_INTERVAL = 30;

/**
 * Hands output to the terminal in small portions and confirms only what was handled.
 *
 * xterm.js would work through a flood in long steps and delay every key press. The server stops
 * when 1 MiB is not confirmed, so the queue here cannot grow beyond that.
 */
export class TerminalWriter {
  #write: (data: Uint8Array, done: () => void) => void;
  #ack: (bytes: number) => void;
  #loop: FrameLoop;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #queue: Uint8Array[] = [];
  #portion = 32 * 1024;
  #writing = false;
  /** Goes up when the terminal starts again. Old output must not be confirmed to the new one. */
  #life = 0;
  #last: (() => void) | undefined;

  constructor(write: (data: Uint8Array, done: () => void) => void, ack: (bytes: number) => void) {
    this.#write = write;
    this.#ack = ack;
    this.#loop = new FrameLoop(() => this.#pump());
  }

  push(data: Uint8Array): void {
    this.#queue.push(data);
    if (!this.#writing && this.#timer === undefined) this.#loop.request();
  }

  /** Runs when everything that arrived is written. The end of a program must not overtake its output. */
  afterwards(run: () => void): void {
    if (this.#writing || this.#queue.length > 0) this.#last = run;
    else run();
  }

  restart(): void {
    this.#last = undefined;
    this.#life++;
    this.#queue = [];
  }

  dispose(): void {
    this.restart();
    clearTimeout(this.#timer);
  }

  #pump(): void {
    if (this.#writing || this.#queue.length === 0) return;
    // A hidden window has few turns and nothing to keep smooth.
    let room = document.visibilityState === "visible" ? this.#portion : Number.POSITIVE_INFINITY;
    let bytes = 0;
    const parts: Uint8Array[] = [];
    while (room > 0 && this.#queue.length > 0) {
      const next = this.#queue[0]!;
      const part = next.length <= room ? next : next.subarray(0, room);
      if (part === next) this.#queue.shift();
      else this.#queue[0] = next.subarray(room);
      parts.push(part);
      room -= part.length;
      bytes += part.length;
    }
    const life = this.#life;
    const began = performance.now();
    this.#writing = true;
    parts.forEach((part, i) => this.#write(part, () => i === parts.length - 1 && this.#wrote(life, bytes, began)));
  }

  #wrote(life: number, bytes: number, began: number): void {
    this.#writing = false;
    const took = performance.now() - began;
    if (took > TARGET_MS * 1.5) this.#portion = Math.max(MIN_BYTES, this.#portion / 2);
    else if (took < TARGET_MS && bytes >= this.#portion) this.#portion = Math.min(MAX_BYTES, this.#portion * 1.25);
    this.#portion = Math.floor(this.#portion);
    if (life === this.#life) this.#ack(bytes);
    if (this.#queue.length === 0) {
      const last = this.#last;
      this.#last = undefined;
      last?.();
      return;
    }
    // There is more than one portion, so this terminal is busy.
    this.#timer = setTimeout(() => {
      this.#timer = undefined;
      this.#loop.request();
    }, BUSY_INTERVAL - 10);
  }
}
