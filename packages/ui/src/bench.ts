// Imported before react-dom, because React looks for the hook below only once, when it loads.
import type { Endpoint, Fleet, Row } from "@ade/client";
import type { ChatList } from "./chat-list.ts";

export type Installed = {
  /** If the computer starts ADE. Null where ADE can't do that. */
  autostart: boolean | null;
  /** If ADE looks for new versions. Null without a place to look. */
  looks: boolean | null;
  /** A version that can be had. */
  newer: string | null;
  /** A version that is installed, and not yet running. */
  waiting: string | null;
  lookedAt: number | null;
  /** The last try had no answer. */
  failed: boolean;
};
export type Shell = {
  bench: boolean;
  version: string;
  connection: () => Promise<Endpoint>;
  setup: () => { /** Null while the user has not chosen. */ role: "server" | "client" | null; step: "role" | "start" | "done"; /** Someone else started the server, so the role can't be changed here. */ fixed: boolean };
  setRole: (role: "server" | "client") => Promise<void>;
  setStep: (step: "role" | "start" | "done") => Promise<void>;
  /** A way to another server of the group, and a pass for it. `refused` when its user has not let this app in. */
  server: (machine: string) => Promise<Endpoint | { refused: true }>;
  leaveServer: (machine: string) => Promise<void>;
  pickFolder: () => Promise<string | null>;
  /** The name of the folder of a file, or nothing. */
  folderOf: (file: File) => string;
  openLink: (address: string) => Promise<boolean>;
  /** The part of storage that the page beside this session is made with. */
  pagePart: (sessionId: string) => Promise<string>;
  /** Opens a page of this computer in the user's browser. */
  openPage: (address: string) => Promise<boolean>;
  /** Runs when a page beside the chat wants to go to an address that doesn't open there. Gives a way to stop. */
  onPageLeaves: (listener: (part: string, address: string) => void) => () => void;
  /** Opens the app of Tailscale. Only on a Mac. */
  openTailscale: () => Promise<boolean>;
  /** What only an installed ADE can do. Null for one from the source code. docs/installed-app.md is the contract. */
  installed: () => Promise<Installed | null>;
  setAutostart: (on: boolean) => Promise<Installed>;
  setLooking: (on: boolean) => Promise<Installed>;
  lookNow: () => Promise<Installed>;
  /** Opens the page with the newest version in the user's browser. */
  getVersion: () => Promise<boolean>;
  /** Asks first when agents work. */
  quit: () => Promise<void>;
  onInstalled: (listener: (state: Installed) => void) => void;
  setTextSize: (size: "small" | "normal" | "large") => void;
  notify: (notice: { sessionId: string; title: string; state: "approval" | "question" | "value" | "command" | "proposal" | "done" | "left" | "limit" | "back" }) => void;
  onOpenSession: (listener: (sessionId: string) => void) => void;
  /** Esc while a page of an agent has the keys. */
  onPageEscape: (listener: () => void) => void;
};
declare global {
  interface Window {
    /** Put here by Electron's preload script. A phone has none. */
    ade?: Shell;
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

/** With the lines of folded turns, which are rows without a number. */
const countRows = () => document.querySelectorAll('.rows > .row').length;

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

/** On a phone there is no shell that says so, only whoever tests it. */
const wanted = window.ade ? window.ade.bench : localStorage.getItem("ade:bench") === "1";
export const probe = wanted ? new Probe() : undefined;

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

export function installBench(client: Fleet, list: ChatList): void {
  if (!probe) return;
  window.__adeBench = {
    stats: () => ({
      rowsInDom: countRows(),
      maxRowsInDom: Math.max(probe.maxRowsInDom, countRows()),
      gaps: client.ledger.gaps,
      duplicates: client.ledger.duplicates,
      lastSeq: client.lastSeqs(),
      maxCommitsPerFrame: probe.maxCommitsPerFrame,
      otherRowRenders: probe.otherRowRenders,
      connected: client.connected,
      reconnects: client.reconnects,
    }),
    resetStats: () => {
      probe.reset();
      client.resetCounters();
    },
    scrollToIndex: (index) => list.scrollToIndex(index),
  };
}
