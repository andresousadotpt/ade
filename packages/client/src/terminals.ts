import type { ClientMessage, TermMode } from "./protocol.ts";

export type TerminalHandlers = {
  data: (bytes: Uint8Array) => void;
  exit: (code: number | null) => void;
  /** The old terminal died with its connection and a new one was opened in its place. */
  restarted: () => void;
};

/** Without a mode it belongs to a sign-in, which opens and ends it with its own messages. */
type Entry = { handlers: TerminalHandlers; mode: TermMode | undefined; sessionId: string | undefined; cols: number; rows: number; opened: boolean; exited: boolean; command: string | null; /** The button that it was opened for, until the server has it. */ button: string | undefined };

export class Terminals {
  #send: (message: ClientMessage) => boolean;
  #entries = new Map<number, Entry>();
  // Never reused, so late output cannot end up in a newer terminal.
  #next = 1;

  /** With several servers, `nextId` gives numbers that no two of them have. */
  constructor(send: (message: ClientMessage) => boolean, nextId?: () => number) {
    this.#send = send;
    if (nextId) this.nextId = nextId;
  }

  nextId = (): number => this.#next++;

  /** With a session, the shell starts in its folder. `button`: a command of its project, which runs in it once. */
  open(termId: number, mode: TermMode, sessionId: string | undefined, cols: number, rows: number, handlers: TerminalHandlers, button?: string): void {
    const entry: Entry = { handlers, mode, sessionId, cols, rows, opened: false, exited: false, command: null, button };
    this.#entries.set(termId, entry);
    entry.opened = this.#start(termId, entry, mode);
  }

  #start(termId: number, entry: Entry, mode: TermMode): boolean {
    const { sessionId, cols, rows, button } = entry;
    const sent = this.#send({ type: "term_open", termId, cols, rows, mode, ...(sessionId === undefined ? {} : { sessionId }), ...(button === undefined ? {} : { command: button }) });
    // After a lost connection, nothing runs again by itself.
    if (sent) entry.button = undefined;
    return sent;
  }

  /** For a terminal that the server opens as a part of a sign-in. Returns its number. */
  adopt(cols: number, rows: number, handlers: TerminalHandlers): number {
    const termId = this.nextId();
    this.#entries.set(termId, { handlers, mode: undefined, sessionId: undefined, cols, rows, opened: true, exited: false, command: null, button: undefined });
    return termId;
  }

  input(termId: number, data: string): void {
    this.#send({ type: "term_input", termId, data });
  }

  resize(termId: number, cols: number, rows: number): void {
    const entry = this.#entries.get(termId);
    if (!entry || (entry.cols === cols && entry.rows === rows)) return;
    entry.cols = cols;
    entry.rows = rows;
    this.#send({ type: "term_resize", termId, cols, rows });
  }

  ack(termId: number, bytes: number): void {
    this.#send({ type: "term_ack", termId, bytes });
  }

  close(termId: number): void {
    const entry = this.#entries.get(termId);
    this.#entries.delete(termId);
    if (entry?.mode) this.#send({ type: "term_close", termId });
  }

  /** The socket signed in. Terminals belong to a socket, so all of them have to be opened again. */
  connected(): void {
    for (const [termId, entry] of this.#entries) {
      if (entry.exited) continue;
      if (!entry.mode) {
        // The login ended with its connection. Only the user may start it again.
        this.#entries.delete(termId);
        continue;
      }
      if (entry.opened) entry.handlers.restarted();
      entry.command = null;
      entry.opened = this.#start(termId, entry, entry.mode);
    }
  }

  received(data: ArrayBuffer): void {
    if (data.byteLength < 4) return;
    const termId = new DataView(data).getUint32(0, true);
    this.#entries.get(termId)?.handlers.data(new Uint8Array(data, 4));
  }

  /** The command that runs in front of the shell, or null. Read it in onFrame. */
  command = (termId: number): string | null => this.#entries.get(termId)?.command ?? null;
  /** Says whether this is news. */
  runs(termId: number, command: string | null): boolean {
    const entry = this.#entries.get(termId);
    if (!entry || entry.exited || entry.command === command) return false;
    entry.command = command;
    return true;
  }

  exited(termId: number, code: number | null): void {
    const entry = this.#entries.get(termId);
    if (!entry) return;
    entry.exited = true;
    entry.command = null;
    entry.handlers.exit(code);
  }
}
