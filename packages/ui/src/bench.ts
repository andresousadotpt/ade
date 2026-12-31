// Imported before react-dom, because React looks for the hook below only once, when it loads.
import type { Endpoint, Row } from "@ade/client";

export type Shell = { bench: boolean; connection: () => Promise<Endpoint>; pickFolder: () => Promise<string | null>; openLink: (address: string) => Promise<boolean> };
declare global {
  interface Window {
    /** Put here by Electron's preload script. */
    ade: Shell;
    __adeBench?: {
      stats: () => BenchStats;
      resetStats: () => void;
      scrollToIndex: (index: number) => void;
    };
    __REACT_DEVTOOLS_GLOBAL_HOOK__?: unknown;
  }
}

export type BenchStats = {
  rowsInDom: number;
  maxRowsInDom: number;
  gaps: number;
  duplicates: number;
  lastSeq: Record<string, number>;
  maxCommitsPerFrame: number;
  otherRowRenders: number;
  connected: boolean;
  reconnects: number;
};

const countRows = () => document.querySelectorAll('[data-testid="row"]').length;

/** Counts what React and the page really did. It asks the app for nothing. */
class Probe {
  maxRowsInDom = 0;
  maxCommitsPerFrame = 0;
  otherRowRenders = 0;
  #frame: CSSNumberish | null = null;
  #commits = 0;

  /** React calls this for every commit, whoever asked for it. */
  commit = (): void => {
    // The page's clock stands still within a frame, so an equal time means the same frame.
    const frame = document.timeline.currentTime;
    this.#commits = frame === this.#frame ? this.#commits + 1 : 1;
    this.#frame = frame;
    this.maxCommitsPerFrame = Math.max(this.maxCommitsPerFrame, this.#commits);
    this.maxRowsInDom = Math.max(this.maxRowsInDom, countRows());
  };

  /** A row that is on screen was drawn again. If it shows the same as before, another row caused it. */
  redrawn(before: Row | undefined, after: Row | undefined): void {
    if (JSON.stringify({ ...before, lastSeq: 0 }) === JSON.stringify({ ...after, lastSeq: 0 })) this.otherRowRenders++;
  }

  reset(): void {
    this.maxRowsInDom = countRows();
    this.maxCommitsPerFrame = 0;
    this.otherRowRenders = 0;
  }
}

export const probe = window.ade.bench ? new Probe() : undefined;
export { countRows };

if (probe) {
  window.__REACT_DEVTOOLS_GLOBAL_HOOK__ = {
    supportsFiber: true,
    renderers: new Map(),
    inject: () => 1,
    onCommitFiberRoot: probe.commit,
    onCommitFiberUnmount: () => {},
    checkDCE: () => {},
  };
}

/** Marks a moment that the user can see: two animation frames after the update. */
export function markPainted(name: string, detail?: object): void {
  requestAnimationFrame(() => requestAnimationFrame(() => performance.mark(name, { detail })));
}
