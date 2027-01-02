/** How long something must stand still before a click on it counts. A guess: long enough to see it and react. */
export const SETTLE = 500;

/**
 * Tells a click that the user meant from one that landed here because the page just moved.
 *
 * It compares with the time of the click itself. A click can wait behind other work, and by the
 * time it is handled, something else may be under the pointer.
 */
export class ClickGuard {
  #since: number;
  #place: number[] | undefined;

  constructor(now: number) {
    this.#since = now;
  }

  /** Say where its edges are now. Returns true when it moved or changed size. */
  at(edges: number[], now: number): boolean {
    const old = this.#place;
    if (old && edges.every((edge, i) => Math.abs(edge - old[i]!) < 1)) return false;
    this.#place = edges;
    this.#since = now;
    return true;
  }

  /** Something else moved it. */
  again(now: number): void {
    this.#since = now;
  }

  allows(clickedAt: number): boolean {
    return clickedAt - this.#since >= SETTLE;
  }
}
