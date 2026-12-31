/**
 * Counts what really reached the app's state.
 *
 * The ledger does not trust the filter in SessionState. It keeps its own last number for each
 * session and is told about every event at the moment it is folded into state, so a bug in the
 * filter shows up here instead of being hidden by it.
 */
export class Ledger {
  gaps = 0;
  duplicates = 0;
  #last = new Map<string, number>();

  /** State was replaced by content that includes everything up to `seq`. */
  rebase(sessionId: string, seq: number): void {
    this.#last.set(sessionId, seq);
  }

  folded(sessionId: string, seq: number): void {
    const last = this.#last.get(sessionId) ?? 0;
    if (seq <= last) {
      this.duplicates++;
      return;
    }
    this.gaps += seq - last - 1;
    this.#last.set(sessionId, seq);
  }

  forget(sessionId: string): void {
    this.#last.delete(sessionId);
  }

  reset(): void {
    this.gaps = 0;
    this.duplicates = 0;
  }
}
