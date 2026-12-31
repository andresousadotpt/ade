import type { Cache } from "./cache.ts";
import { Connection, type SocketLike } from "./connection.ts";
import { FrameLoop, type FrameHost } from "./frame.ts";
import type { AdeEvent, DiffFile, Endpoint, RowsPage, ServerMessage, Session } from "./protocol.ts";
import { PAGE_SIZE, SessionState, TAIL_ROWS } from "./session-state.ts";
import { Ledger } from "./stats.ts";
import { Terminals } from "./terminals.ts";

export type ClientOptions = {
  endpoint: () => Promise<Endpoint>;
  cache?: Cache;
  /** Wraps every screen update of a frame, so that React can draw them together. */
  batch?: (update: () => void) => void;
  /** Nothing is drawn while this is false. State still moves on. */
  visible?: () => boolean;
  frameHost?: FrameHost;
  createSocket?: (url: string) => SocketLike;
  fetch?: typeof fetch;
  random?: () => number;
  /** Rows kept in memory for the open session. */
  maxRows?: number;
  /** Sessions that stay subscribed after you leave them. */
  maxWarmSessions?: number;
  /** Events that may wait for a frame before they are applied without one. */
  maxQueuedEvents?: number;
};

const SAVE_DELAY = 2_000;
const MAX_PAGE_REQUESTS = 2;
const RETRY_DELAY = 1_000;
const RESYNC_TIMEOUT = 1_000;

type Listener = () => void;

function subscribeTo(set: Set<Listener>, listener: Listener): () => void {
  set.add(listener);
  return () => void set.delete(listener);
}

/** One session in memory, and who is watching it. */
export class SessionView {
  readonly state: SessionState;
  /** Goes up each time the content is replaced from the cache or the server. */
  loads = 0;
  source: "cache" | "server" = "cache";
  /** The row in the middle of the screen. Rows far from it are forgotten first. */
  center = Number.POSITIVE_INFINITY;

  subscribed = false;
  cacheRead: Promise<void> = Promise.resolve();
  /** A newer sync makes older ones stop. */
  syncTurn = 0;
  resyncStarted = 0;
  readonly pages = new Map<number, AbortController>();
  readonly pageRetryAt = new Map<number, number>();

  readonly #rowListeners = new Map<number, Set<Listener>>();

  constructor(state: SessionState) {
    this.state = state;
  }

  get id(): string {
    return this.state.id;
  }

  subscribeRow(index: number, listener: Listener): () => void {
    let set = this.#rowListeners.get(index);
    if (!set) this.#rowListeners.set(index, (set = new Set()));
    set.add(listener);
    return () => {
      set.delete(listener);
      if (set.size === 0 && this.#rowListeners.get(index) === set) this.#rowListeners.delete(index);
    };
  }

  /** Tells the drawn rows about their changes. Returns the changed indexes. */
  notify(): number[] {
    const { rows } = this.state.takeChanges();
    for (const index of rows) {
      for (const listener of this.#rowListeners.get(index) ?? []) listener();
    }
    return rows;
  }
}

export class AdeClient {
  readonly ledger = new Ledger();
  readonly terminals: Terminals;
  readonly requestFrame: () => void;

  #options: ClientOptions;
  #connection: Connection;
  #loop: FrameLoop;
  #endpoint: Promise<Endpoint> | undefined;

  #sessions: Session[] = [];
  #sessionsChanged = false;
  #sessionListeners = new Set<Listener>();
  #connectedShown = false;
  #connectedListeners = new Set<Listener>();

  /** Warm sessions, oldest use first. */
  #views = new Map<string, SessionView>();
  #active: SessionView | undefined;

  #queue: { sessionId: string; events: AdeEvent[] }[] = [];
  #queued = 0;

  #frameListeners = new Set<(changed: { sessionId: string; rows: number[] }) => void>();
  #toSave = new Set<SessionView>();
  #saveTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(options: ClientOptions) {
    this.#options = options;
    this.#connection = new Connection({
      endpoint: () => (this.#endpoint = options.endpoint()),
      createSocket: options.createSocket,
      random: options.random,
      onMessage: (message) => this.#received(message),
      onBinary: (data) => this.terminals.received(data),
      onClose: () => this.#disconnected(),
    });
    this.terminals = new Terminals((message) => this.#connection.send(message));
    this.#loop = new FrameLoop(() => this.#frame(), options.frameHost);
    this.requestFrame = this.#loop.request;
  }

  // Life

  start(): void {
    void this.#options.cache?.sessions().then((sessions) => {
      if (sessions && this.#sessions.length === 0) this.#setSessions(sessions);
    });
    this.#connection.start();
  }

  stop(): void {
    this.#connection.stop();
    void this.save();
  }

  /** The window came back or the network changed. */
  wake(): void {
    this.#connection.kick();
    this.requestFrame();
  }

  get connected(): boolean {
    return this.#connection.connected;
  }

  get reconnects(): number {
    return this.#connection.reconnects;
  }

  resetCounters(): void {
    this.ledger.reset();
    this.#connection.reconnects = 0;
  }

  lastSeqs(): Record<string, number> {
    const all: Record<string, number> = {};
    for (const view of this.#views.values()) if (view.state.loaded) all[view.id] = view.state.lastSeq;
    return all;
  }

  // Reading, for React

  sessions = (): Session[] => this.#sessions;
  subscribeSessions = (listener: Listener) => subscribeTo(this.#sessionListeners, listener);
  isConnected = (): boolean => this.#connectedShown;
  subscribeConnected = (listener: Listener) => subscribeTo(this.#connectedListeners, listener);

  /** Runs inside the one screen update of each frame, after rows were told about changes. */
  onFrame(listener: (changed: { sessionId: string; rows: number[] }) => void): () => void {
    this.#frameListeners.add(listener);
    return () => void this.#frameListeners.delete(listener);
  }

  // Sessions

  open(sessionId: string): SessionView {
    const previous = this.#active;
    let view = this.#views.get(sessionId);
    if (view) {
      // Move to the "newest" end.
      this.#views.delete(sessionId);
      this.#views.set(sessionId, view);
    } else {
      view = new SessionView(new SessionState(sessionId, this.#options.maxRows ?? 1_500, this.ledger));
      this.#views.set(sessionId, view);
      view.cacheRead = this.#readCache(view);
      void this.#sync(view, false);
    }
    this.#active = view;
    if (previous && previous !== view) {
      previous.center = Number.POSITIVE_INFINITY;
      previous.state.trim(previous.state.rowCount, TAIL_ROWS * 2);
      this.#saveLater(previous);
    }
    const limit = this.#options.maxWarmSessions ?? 8;
    for (const old of this.#views.values()) {
      if (this.#views.size <= limit) break;
      if (old !== view) this.#close(old);
    }
    this.requestFrame();
    return view;
  }

  #close(view: SessionView): void {
    this.#views.delete(view.id);
    view.syncTurn++;
    for (const request of view.pages.values()) request.abort();
    if (view.subscribed) this.#connection.send({ type: "unsubscribe", sessionId: view.id });
    this.#toSave.delete(view);
    this.#store(view);
    this.ledger.forget(view.id);
  }

  prompt(sessionId: string, text: string): boolean {
    return this.#connection.send({ type: "prompt", sessionId, text });
  }

  async #readCache(view: SessionView): Promise<void> {
    const cached = await this.#options.cache?.rows(view.id);
    if (!cached || view.state.loaded || this.#views.get(view.id) !== view) return;
    this.#load(view, cached, "cache");
  }

  #load(view: SessionView, snapshot: { rows: RowsPage["rows"]; seq: number; rowCount: number }, source: "cache" | "server") {
    view.state.loadTail(snapshot);
    view.source = source;
    view.loads++;
    this.requestFrame();
  }

  /** Bring a session up to date: resume by number when possible, otherwise start from the last rows. */
  async #sync(view: SessionView, fresh: boolean): Promise<void> {
    const turn = ++view.syncTurn;
    const current = () => turn === view.syncTurn && this.#connection.connected;
    await view.cacheRead;
    if (!current()) return;
    const known = this.#sessions.find((s) => s.id === view.id);
    // A number above the server's own means that the server lost or replaced its data.
    let snapshot = fresh || !view.state.loaded || (known !== undefined && view.state.lastSeq > known.lastSeq);
    while (snapshot) {
      try {
        const page = await this.#json<RowsPage>(`/sessions/${encodeURIComponent(view.id)}/rows?limit=${TAIL_ROWS}`);
        if (!current()) return;
        const last = page.rows.at(-1);
        this.#load(view, { rows: page.rows, seq: page.seq, rowCount: last ? last.index + 1 : 0 }, "server");
        this.#saveLater(view);
        snapshot = false;
      } catch (error) {
        console.warn("snapshot", error);
        await new Promise((resolve) => setTimeout(resolve, RETRY_DELAY));
        if (!current()) return;
      }
    }
    if (view.subscribed) this.#connection.send({ type: "unsubscribe", sessionId: view.id });
    view.subscribed = this.#connection.send({ type: "subscribe", sessionId: view.id, afterSeq: view.state.lastSeq });
  }

  // Pages of older rows

  /** Ask for the rows from `start` to `end` that are missing. Cheap to call on every frame. */
  need(view: SessionView, start: number, end: number): void {
    const { state } = view;
    if (!state.loaded) return;
    view.center = (start + end) / 2;
    const first = Math.floor(Math.max(0, start) / PAGE_SIZE);
    const last = Math.floor((Math.min(end, state.rowCount) - 1) / PAGE_SIZE);
    for (const [page, request] of view.pages) {
      if (page < first || page > last) {
        request.abort();
        view.pages.delete(page);
      }
    }
    for (let page = first; page <= last; page++) {
      if (view.pages.size >= MAX_PAGE_REQUESTS) return;
      if (view.pages.has(page) || (view.pageRetryAt.get(page) ?? 0) > Date.now()) continue;
      const from = Math.max(start, page * PAGE_SIZE);
      const to = Math.min(end, state.rowCount, (page + 1) * PAGE_SIZE);
      for (let i = from; i < to; i++) {
        if (state.row(i)) continue;
        void this.#fetchPage(view, page);
        break;
      }
    }
  }

  async #fetchPage(view: SessionView, page: number): Promise<void> {
    const request = new AbortController();
    view.pages.set(page, request);
    const end = view.state.beginRequest();
    try {
      const path = `/sessions/${encodeURIComponent(view.id)}/rows?start=${page * PAGE_SIZE}&limit=${PAGE_SIZE}`;
      const body = await this.#json<RowsPage>(path, request.signal);
      this.#drain();
      view.state.addPage(body);
      view.state.trim(view.center);
      view.pageRetryAt.delete(page);
    } catch (error) {
      if (!request.signal.aborted) {
        console.warn("page", error);
        view.pageRetryAt.set(page, Date.now() + RETRY_DELAY);
        setTimeout(this.requestFrame, RETRY_DELAY + 10);
      }
    } finally {
      end();
      if (view.pages.get(page) === request) view.pages.delete(page);
      this.requestFrame();
    }
  }

  // HTTP

  async #get(path: string, signal?: AbortSignal): Promise<Response> {
    const { url, token } = await (this.#endpoint ?? this.#options.endpoint());
    const request = this.#options.fetch ?? fetch;
    const response = await request(url + path, {
      headers: { Authorization: `Bearer ${token}` }, cache: "no-store", credentials: "omit", signal: signal ?? null,
    });
    if (!response.ok) throw new Error(`GET ${path}: ${response.status}`);
    return response;
  }

  async #json<T>(path: string, signal?: AbortSignal): Promise<T> {
    return (await (await this.#get(path, signal)).json()) as T;
  }

  async output(sessionId: string, rowId: string): Promise<string> {
    return (await this.#get(`/sessions/${encodeURIComponent(sessionId)}/rows/${encodeURIComponent(rowId)}/output`)).text();
  }

  async diff(): Promise<DiffFile[]> {
    return (await this.#json<{ files: DiffFile[] }>("/diff/bench")).files;
  }

  // Socket

  #received(message: ServerMessage): void {
    switch (message.type) {
      case "events": {
        this.#queue.push(message);
        this.#queued += message.events.length;
        // Frames stop when the window is hidden or the page is busy. Fold without drawing instead of piling up.
        if (this.#queued >= (this.#options.maxQueuedEvents ?? 2_000)) this.#drain();
        break;
      }
      case "ready":
        this.#setSessions(message.sessions);
        for (const view of this.#views.values()) void this.#sync(view, false);
        this.terminals.connected();
        break;
      case "reset": {
        this.#drain();
        const view = this.#views.get(message.sessionId);
        if (!view) break;
        view.subscribed = false;
        void this.#sync(view, true);
        break;
      }
      case "session":
        this.#putSession(message.session);
        break;
      case "term_exit":
        this.terminals.exited(message.termId, message.code);
        break;
      case "error":
        console.warn("server", message.message, message.sessionId ?? message.termId ?? "");
        break;
    }
    this.requestFrame();
  }

  #disconnected(): void {
    // Fold what already arrived, so that the resume point is exact.
    this.#drain();
    for (const view of this.#views.values()) {
      view.subscribed = false;
      view.syncTurn++;
    }
    this.requestFrame();
  }

  #drain(): void {
    if (this.#queue.length === 0) return;
    const queue = this.#queue;
    this.#queue = [];
    this.#queued = 0;
    for (const { sessionId, events } of queue) {
      const view = this.#views.get(sessionId);
      if (!view?.state.loaded) continue;
      let applied = false;
      let gap = false;
      for (const event of events) {
        const result = view.state.apply(event);
        if (result === "gap") {
          gap = true;
          break;
        }
        if (result === "ignored") continue;
        applied = true;
        if (event.kind === "status") this.#setStatus(sessionId, event.status);
      }
      if (gap) this.#gap(view);
      if (!applied) continue;
      if (!gap) view.resyncStarted = 0;
      view.state.trim(view === this.#active ? view.center : view.state.rowCount, view === this.#active ? undefined : TAIL_ROWS * 2);
      this.#saveLater(view);
    }
  }

  /** Something is missing. Never fold past a hole: ask again from the last good event. */
  #gap(view: SessionView): void {
    const now = Date.now();
    // Events sent before the server saw the new request still arrive. They are not a second gap.
    if (!view.subscribed || (view.resyncStarted && now - view.resyncStarted < RESYNC_TIMEOUT)) return;
    view.resyncStarted = now;
    void this.#sync(view, false);
  }

  #setSessions(sessions: Session[]): void {
    // Keep the order on screen: a list that moves under the pointer is hard to use.
    const place = new Map(this.#sessions.map((s, i) => [s.id, i]));
    this.#sessions = [...sessions].sort(
      (a, b) => (place.get(a.id) ?? -1) - (place.get(b.id) ?? -1) || b.updatedAt - a.updatedAt,
    );
    this.#sessionsChanged = true;
    this.requestFrame();
  }

  #putSession(session: Session): void {
    const index = this.#sessions.findIndex((s) => s.id === session.id);
    this.#sessions = index < 0 ? [session, ...this.#sessions] : this.#sessions.with(index, session);
    this.#sessionsChanged = true;
  }

  #setStatus(sessionId: string, status: Session["status"]): void {
    const session = this.#sessions.find((s) => s.id === sessionId);
    if (session && session.status !== status) this.#putSession({ ...session, status });
  }

  // Drawing

  #frame(): void {
    this.#drain();
    if (this.#options.visible && !this.#options.visible()) return;
    const batch = this.#options.batch ?? ((update) => update());
    batch(() => {
      let changed = { sessionId: "", rows: [] as number[] };
      // Changes in other sessions are read when they are opened.
      for (const view of this.#views.values()) {
        const rows = view.notify();
        if (view === this.#active) changed = { sessionId: view.id, rows };
      }
      if (this.#sessionsChanged) {
        this.#sessionsChanged = false;
        for (const listener of this.#sessionListeners) listener();
      }
      if (this.#connectedShown !== this.connected) {
        this.#connectedShown = this.connected;
        for (const listener of this.#connectedListeners) listener();
      }
      for (const listener of this.#frameListeners) listener(changed);
    });
  }

  // Cache

  #saveLater(view: SessionView): void {
    if (!this.#options.cache) return;
    this.#toSave.add(view);
    this.#saveTimer ??= setTimeout(() => void this.save(), SAVE_DELAY);
  }

  #store(view: SessionView): Promise<void> | undefined {
    if (!view.state.loaded) return;
    return this.#options.cache?.saveRows({ ...view.state.tail(), sessionId: view.id, savedAt: Date.now() });
  }

  async save(): Promise<void> {
    clearTimeout(this.#saveTimer);
    this.#saveTimer = undefined;
    const views = [...this.#toSave];
    this.#toSave.clear();
    const work = views.map((view) => this.#store(view));
    if (this.#sessions.length > 0) work.push(this.#options.cache?.saveSessions(this.#sessions));
    await Promise.all(work);
  }
}
