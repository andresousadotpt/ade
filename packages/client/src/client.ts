import type { Cache } from "./cache.ts";
import { readUsed, readCleaned, readCleanup, readProcesses, readTailnet, knownProblems, readComputer, readSpace, readUsage, readYear, readNext, readRunsOf, readScheduleKey, readSchedules, readAbout, readAboutSetup, readFoundSetup, readSetupChoices, readSetups, readAgents, readBackup, readCodeAbout, readCodeAccount, readCodeAccounts, readCodeChecks, readCodeComment, readCodeComments, readCodeDetail, readCodeItem, readCodeItems, readCodeProgram, readCodeProject, readCodeProjects, readCodeWatches, readMore, readPushable, readBackupFiles, readCommands, readOffered, readFolder, readOptions, readGroup, readLinks, readPage, readProjectCommands, readAllSaid, readAllWritten, readWayBack, readResult, readLeft, readProjects, readPush, readRestored, readRuns, readSaved, readSession, readSessions, readShared, readBrought, readFoundApps, readAsked, readMade, readMarketAgents, readMarketApps, readStarted, readToolApps, readTurns, readVariables } from "./check.ts";
import { Commands } from "./commands.ts";
import { NamesOf } from "./names.ts";
import { Connection, type SocketLike } from "./connection.ts";
import { FrameLoop, tell, type FrameHost } from "./frame.ts";
import { Options } from "./options.ts";
import type { AllSaid, AllWritten, WayBack, SessionResult, NewSeveral, AfterLimit, Used, Cleaned, Cleanup, Processes, CopiesSpace, Problem, Access, Usage, Year, Run, Schedule, Schedules, Times, AllowedCommand, Links, CodeAbout, CodeAccount, CodeChecks, CodeComment, CodeDetail, CodeHostKind, CodeItem, CodeList, CodeProgram, CodeProject, CodeRef, CodeWanted, CodeWatch, NewWatch, NewChange, NewComment, NewGuarded, NewChosen, AboutSetup, FoundSetup, SavedSetup, Setup, SetupChoices, Outside, Push, SeenPush, About, AdeEvent, Agent, BackupFiles, BackupState, Changes, ClientMessage, CommandAnswer, Computer, Content, DiffFile, Endpoint, FileContent, Finds, Folder, FolderInfo, FoundFiles, FoundSecrets, Image, ImageComment, Named, Install, Invitation, NewSession, NewVariable, PhoneCode, Phones, PlacedImage, PlanEntry, ProjectCommand, ProjectCommands, ProjectFolder, PushState, Restored, Row, RunAnswer, SealedBox, SecretAnswer, ServerMessage, Session, Shared, Signed, Tailnet, TerminalRuns, AskedTool, ToolPlace, BroughtBack, MadeAccount, MarketAgents, MarketApps, NewTool, StartedSignIn, ToolApps, ToolRule, ToolSignIn, Variable, Variables, Waiting, When } from "./protocol.ts";
import { PAGE_SIZE, SessionState, TAIL_ROWS, type AskRow, type CardRow, type QuestionRow, type Runs, type Snapshot } from "./session-state.ts";
import { SignIns } from "./sign-ins.ts";
import { Ledger } from "./stats.ts";
import { Terminals } from "./terminals.ts";
import { Turns } from "./turns.ts";
import { uploadImage, type Upload } from "./upload.ts";

export type ClientOptions = {
  endpoint: (again: boolean) => Promise<Endpoint>;
  /**
   * For a server beside the first one: what its session ids begin with in this app, so that two servers never mix. The
   * server never sees it. See serverOf().
   */
  scope?: string;
  /** The server no longer knows this device. The connection has stopped, and forget() deletes the rest. */
  onSignedOut?: () => void;
  cache?: Cache;
  /** Wraps every screen update of a frame, so that React can draw them together. */
  batch?: (update: () => void) => void;
  /** Nothing is drawn while this is false. State still moves on. */
  visible?: () => boolean;
  frameHost?: FrameHost;
  /** For several clients in one page, which draw in one frame. Their owner then calls advance() and draw(). */
  requestFrame?: () => void;
  nextTerminal?: () => number;
  /** The longest wait between two attempts to connect. */
  maxDelay?: number;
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
const BROKEN = "ADE can't read what the server sent for this session";
const PROMPT_TIMEOUT = 10_000;
/** As many as a server sends. */
const MOST_PORTS = 200;
/** A pass that ends this soon is not used for a new request. */
const PASS_MARGIN = 60_000;
const OFFLINE = "Not sent. Reconnecting";
const MAYBE_STARTED = "The connection was lost. The session may have started, so look in the list before you try again";

/** "unreachable" after an attempt that failed. Before that, an answer may still come. */
export type Link = "connected" | "connecting" | "unreachable";
/** `late`: the connection was lost in between, so by now something else can be true. */
export type PromptResult = { ok: true; late?: true } | { ok: false; message: string };
/** `bytes` is the size as the server sent it, to compare with the size that a row promises. */
export type FullText = { text: string; bytes: number };

/** A message that the server has not confirmed yet. */
type Sending = {
  text: string;
  images: string[];
  afterSeq: number;
  /** Messages that waited already, so they are not this one. */
  waited: ReadonlySet<string>;
  /** Once it waits: don't let it wait. */
  now: boolean;
  lost: boolean;
  done: (result: PromptResult) => void;
};
/** A message that the user takes back to change it. */
type Taking = { message: Waiting; afterSeq: number; done: (message: Waiting | undefined) => void };
type CodePlace = Pick<CodeItem, "project" | "kind" | "number">;
export type PromptOptions = { images?: string[]; /** Paths that the user chose, inside the folder of the session. */ files?: string[]; /** Models, agents and servers that the user chose. */ named?: Named[]; /** On images of this message. */ comments?: ImageComment[]; when?: When; /** What other people wrote. It always waits for the end of the turn. */ outside?: Outside; /** Stops the agent, or lets it read this at the next step. */ now?: boolean };
/** Messages that wait for the agent. Paused: nothing starts by itself. */
export type WaitingList = { paused: boolean; messages: Waiting[] };
const NOTHING_WAITS: WaitingList = { paused: false, messages: [] };
const TOO_OLD = "ADE there is too old for text of other people. Update it first";
const OLD = "ADE there is too old for this. Update it first";
const TAKE_TIMEOUT = 10_000;

const sameMessage = (a: { text: string; images: string[] }, text: string, images: Image[] | undefined): boolean =>
  text.trim() === a.text && (images ?? []).map(({ id }) => id).join() === a.images.join();

/** The server of a session: "" for the first one, and otherwise what its ids begin with. */
export const serverOf = (sessionId: string): string => sessionId.slice(0, Math.max(0, sessionId.indexOf("~")));

/** Some of these variables are there already, and nothing was saved. */
export class VariablesExist extends Error {
  readonly names: string[];
  constructor(message: string, names: string[]) {
    super(message);
    this.names = names;
  }
}
/** More commits would go along than the user saw, and nothing was pushed. */
export class MoreCommits extends Error {
  readonly commits: Push["commits"];
  readonly more: number;
  constructor(message: string, { commits, more }: Pick<Push, "commits" | "more">) {
    super(message);
    this.commits = commits;
    this.more = more;
  }
}
/** The server read it and said no. After every other error, nobody knows whether it was done. */
export const wasRefused = (error: unknown): boolean => {
  const { status } = error as { status?: unknown };
  return typeof status === "number" && status >= 400 && status < 500;
};
/** An error with a word for the app, such as `certificate`. Its message can be shown. */
export class CodeError extends Error {
  readonly code: string;
  /** The app says how to sign in with the browser, and where. */
  readonly browser: boolean;
  readonly server: string | undefined;
  /** The last lines of a program that did not start. */
  readonly printed: string;
  constructor(message: string, code: string, { browser, server, printed }: { browser?: unknown; server?: unknown; printed?: unknown } = {}) {
    super(message);
    this.code = code;
    this.browser = browser === true;
    this.server = typeof server === "string" && server !== "" ? server : undefined;
    this.printed = typeof printed === "string" ? printed : "";
  }
}
/** What the user sees for an error of a request. It never holds what was sent. */
const wordsOf = (error: unknown): string => (error instanceof TypeError ? "The server did not answer" : (error as Error).message);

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
  /** The session's last event when this connection began. Before that, what is on screen may be old. */
  target = Number.POSITIVE_INFINITY;
  /** Subscribed, and past `target`. */
  current = false;

  readonly turns = new Turns();
  /** The rows that the screen needs. They are never forgotten. */
  needed: Runs = [];
  waiting = NOTHING_WAITS;
  /** The server said on this connection what waits. */
  waitingKnown = false;
  taking: Taking | undefined;

  sending: Sending | undefined;
  /** What the session waits for, until the server says it with the whole session. */
  asked: Session["waiting"] = null;
  /** What the user answered, by row, until the server confirms or refuses. */
  readonly answering = new Map<string, string>();
  answersLost = false;
  /** What the server said the last time it refused something. */
  problem = "";
  /** An event of it could not be read. Nothing more is applied until the next connection. */
  broken = false;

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
      tell(this.#rowListeners.get(index) ?? []);
    }
    return rows;
  }
}

export class AdeClient {
  readonly ledger = new Ledger();
  readonly terminals: Terminals;
  readonly signIns: SignIns;
  readonly options: Options;
  readonly commands: Commands;
  readonly names: NamesOf;
  readonly requestFrame: () => void;

  #options: ClientOptions;
  #connection: Connection;
  /** Before each session id of this server. */
  #prefix: string;
  /** Undefined: nobody asks. */
  #watching: boolean | undefined;
  #endpoint: Promise<Endpoint> | undefined;
  #renewing: Promise<Endpoint> | undefined;

  #sessions: Session[] = [];
  #sessionsChanged = false;
  #sessionListeners = new Set<Listener>();
  #newsListeners = new Set<Listener>();
  #linkShown: Link = "connecting";
  #connectedListeners = new Set<Listener>();

  #agents: Agent[] | undefined;
  #agentsChanged = false;
  #agentListeners = new Set<Listener>();

  #variableListeners = new Set<Listener>();
  #runListeners = new Set<Listener>();
  #sharedListeners = new Set<Listener>();
  #codeListeners = new Set<Listener>();
  #problems: Problem[] = [];
  #problemListeners = new Set<Listener>();
  #toolListeners = new Set<Listener>();
  #marketListeners = new Set<Listener>();

  #requestsChanged = false;
  #requestListeners = new Set<Listener>();

  /** Sessions that the user deleted. */
  #gone = new Set<string>();
  /** Warm sessions, oldest use first. */
  #views = new Map<string, SessionView>();
  #active: SessionView | undefined;
  /** Sessions that something in the open one shows, and how often. They are not closed. */
  #held = new Map<string, number>();

  #queue: { sessionId: string; events: AdeEvent[] }[] = [];
  #queued = 0;

  #frameListeners = new Set<(changed: { sessionId: string; rows: number[] }) => void>();
  #toSave = new Set<SessionView>();
  #saveTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(options: ClientOptions) {
    this.#options = options;
    this.#prefix = options.scope ? `${options.scope}~` : "";
    this.#connection = new Connection({
      endpoint: (again) => (this.#endpoint = options.endpoint(again)),
      createSocket: options.createSocket,
      random: options.random,
      ...(options.maxDelay === undefined ? {} : { maxDelay: options.maxDelay }),
      onMessage: (message) => this.#received(this.#scoped(message)),
      onBinary: (data) => this.terminals.received(data),
      onClose: () => this.#disconnected(),
      onFailed: () => this.requestFrame(),
      ...(options.onSignedOut ? { onSignedOut: options.onSignedOut } : {}),
    });
    this.terminals = new Terminals((message) => this.#send(message), options.nextTerminal);
    this.signIns = new SignIns((message) => this.#send(message), () => this.#requestChange());
    this.options = new Options((message) => this.#send(message), async (path) => readOptions((await this.#json<{ options: unknown }>(path)).options), () => this.#requestChange());
    this.commands = new Commands(async (id) => readCommands((await this.#json<{ commands: unknown }>(`/sessions/${encodeURIComponent(id)}/commands`)).commands), () => this.#requestChange());
    this.names = new NamesOf(async (id, server) => readOffered(await this.#json(`/sessions/${encodeURIComponent(id)}/helpers${server === undefined ? "" : `?server=${encodeURIComponent(server)}`}`)), () => this.#requestChange());
    this.requestFrame = options.requestFrame ?? new FrameLoop(() => this.#frame(), options.frameHost).request;
  }

  // The ids of sessions. Everything that comes in gets the prefix, and everything that goes out loses it.

  #in(id: string): string {
    return this.#prefix + id;
  }
  #own(session: Session): Session {
    if (!this.#prefix) return session;
    return { ...session, id: this.#in(session.id), ...(session.asker ? { asker: this.#in(session.asker) } : {}), ...(session.several ? { several: { ...session.several, id: this.#in(session.several.id) } } : {}) };
  }
  #out(id: string): string {
    return id.startsWith(this.#prefix) ? id.slice(this.#prefix.length) : id;
  }
  #scoped(message: ServerMessage): ServerMessage {
    if (!this.#prefix) return message;
    if (message.type === "ready") return { ...message, sessions: message.sessions.map((session) => this.#own(session)) };
    if (message.type === "session") return { ...message, session: this.#own(message.session) };
    if (message.type === "gone") return { ...message, sessionIds: message.sessionIds.map((id) => this.#in(id)) };
    return "sessionId" in message && message.sessionId !== undefined ? { ...message, sessionId: this.#in(message.sessionId) } : message;
  }
  #send(message: ClientMessage): boolean {
    const own = this.#prefix && "sessionId" in message && message.sessionId !== undefined;
    return this.#connection.send(own ? { ...message, sessionId: this.#out(message.sessionId!) } : message);
  }
  /** The path of a request, as the server knows it. */
  #path(path: string): string {
    const start = `/sessions/${this.#prefix}`;
    return this.#prefix && path.startsWith(start) ? `/sessions/${path.slice(start.length)}` : path;
  }

  // Life

  start(): void {
    void this.#options.cache?.sessions().then((sessions) => {
      if (sessions && this.#sessions.length === 0) this.#setSessions(readSessions(sessions));
    }).catch((error: unknown) => console.warn("cache", error));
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

  /** The page slept, so nothing that was under way can be trusted. */
  restart(): void {
    for (const view of this.#views.values()) this.#abortPages(view);
    this.#connection.restart();
    this.requestFrame();
  }

  /** The server starts again, and can have other agents then. */
  startAgain(): void {
    this.#agents = undefined;
    this.#agentsChanged = true;
    this.restart();
    // It can be back before the next frame, and then nobody would ask for its agents.
    if (this.#linkShown === "connecting") return;
    this.#linkShown = "connecting";
    tell(this.#connectedListeners);
  }

  /** Stops, and deletes everything that this device knows, in memory and on the disk. It can start again after that. */
  async forget(): Promise<void> {
    this.#connection.stop();
    clearTimeout(this.#saveTimer);
    this.#saveTimer = undefined;
    this.#toSave.clear();
    for (const view of this.#views.values()) {
      view.syncTurn++;
      this.#abortPages(view);
      this.#sent(view, { ok: false, message: "" });
      this.#took(view, undefined);
      this.ledger.forget(view.id);
    }
    this.#views.clear();
    this.options.forget();
    this.commands.forget();
    this.names.forget();
    this.#setProblems([]);
    this.#active = undefined;
    this.#sessions = [];
    this.#agents = undefined;
    this.#sessionsChanged = this.#agentsChanged = this.#requestsChanged = true;
    this.requestFrame();
    await this.#options.cache?.clear();
  }

  #abortPages(view: SessionView): void {
    for (const request of view.pages.values()) request.abort();
    view.pages.clear();
  }

  get connected(): boolean {
    return this.#connection.connected;
  }

  /** The user of that server has not let this app in, or not any more. */
  get refused(): boolean {
    return this.#connection.refused;
  }
  /** Attempts to connect that failed since the last time it worked. */
  get failed(): number {
    return this.#connection.failed;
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
  /** Runs at once when the server says something about a session, also while the window is hidden and nothing is drawn. */
  onSessionNews = (listener: Listener) => subscribeTo(this.#newsListeners, listener);
  isConnected = (): boolean => this.#linkShown === "connected";
  link = (): Link => this.#linkShown;
  /** For the two functions above. */
  subscribeConnected = (listener: Listener) => subscribeTo(this.#connectedListeners, listener);

  /** What is wrong with the server, as it last said. */
  problems = (): Problem[] => this.#problems;
  subscribeProblems = (listener: Listener) => subscribeTo(this.#problemListeners, listener);

  /** Undefined until loadAgents() has an answer. */
  agents = (): Agent[] | undefined => this.#agents;
  subscribeAgents = (listener: Listener) => subscribeTo(this.#agentListeners, listener);
  /** For what the user asked and the server did not answer yet: the four functions below. */
  subscribeRequests = (listener: Listener) => subscribeTo(this.#requestListeners, listener);
  isSending = (sessionId: string): boolean => this.#views.get(sessionId)?.sending !== undefined;
  problem = (sessionId: string): string => this.#views.get(sessionId)?.problem ?? "";
  /** The option that was picked for an approval, or the answer in a card, while the server has not confirmed it. */
  picked = (sessionId: string, rowId: string): string | undefined => this.#views.get(sessionId)?.answering.get(rowId);
  /** What waits for the user in a card: a question, a value or a command. */
  card = (sessionId: string): CardRow | undefined => this.#views.get(sessionId)?.state.card;
  ask = (sessionId: string): AskRow | undefined => this.#views.get(sessionId)?.state.ask;
  question = (sessionId: string): QuestionRow | undefined => this.#views.get(sessionId)?.state.question;
  askCount = (sessionId: string): number => this.#views.get(sessionId)?.state.askCount ?? 0;
  /** The last turn is over. Read it in onFrame. */
  turnEnded = (sessionId: string): boolean => (this.#views.get(sessionId)?.turns.last?.end ?? null) !== null;
  /** The messages that wait for the agent. */
  waiting = (sessionId: string): WaitingList => this.#views.get(sessionId)?.waiting ?? NOTHING_WAITS;
  /** The plan of the running turn. Read it in onFrame. */
  plan = (sessionId: string): PlanEntry[] | null => this.#views.get(sessionId)?.state.plan ?? null;
  /** False while the server is away, or while the rows on screen may be older than the server's. */
  canAnswer = (sessionId: string): boolean => this.connected && this.#views.get(sessionId)?.current === true;

  /** Runs inside the one screen update of each frame, after rows were told about changes. */
  onFrame = (listener: (changed: { sessionId: string; rows: number[] }) => void): (() => void) => {
    this.#frameListeners.add(listener);
    return () => void this.#frameListeners.delete(listener);
  };

  // Sessions

  open(sessionId: string): SessionView {
    const previous = this.#active;
    let view = this.#views.get(sessionId);
    if (view) {
      // Move to the "newest" end.
      this.#views.delete(sessionId);
      this.#views.set(sessionId, view);
    } else {
      view = this.#newView(sessionId);
    }
    this.#active = view;
    if (previous && previous !== view) this.#rest(previous);
    this.#closeOld(view);
    this.requestFrame();
    return view;
  }

  /** The end of another session, next to the one that is open. Something in the open one shows a part of it. */
  follow(sessionId: string): SessionView {
    const known = this.#views.get(sessionId);
    if (known) return known;
    const view = this.#newView(sessionId);
    this.#closeOld(view);
    return view;
  }
  /** Keeps a followed session until the returned function runs. */
  hold(sessionId: string): () => void {
    this.#held.set(sessionId, (this.#held.get(sessionId) ?? 0) + 1);
    return () => {
      const left = this.#held.get(sessionId)! - 1;
      if (left > 0) this.#held.set(sessionId, left);
      else this.#held.delete(sessionId);
    };
  }

  #newView(sessionId: string): SessionView {
    const view = new SessionView(new SessionState(sessionId, this.#options.maxRows ?? 1_500, this.ledger));
    this.#views.set(sessionId, view);
    view.cacheRead = this.#readCache(view);
    void this.#sync(view, false);
    return view;
  }

  #closeOld(view: SessionView): void {
    const limit = this.#options.maxWarmSessions ?? 8;
    for (const old of this.#views.values()) {
      if (this.#views.size <= limit) break;
      if (old !== view && old !== this.#active && !this.#held.has(old.id) && !old.sending && !old.taking) this.#close(old);
    }
  }

  /** Another server has the session on screen now. This one keeps its own warm. */
  leave(): void {
    const view = this.#active;
    if (!view) return;
    this.#active = undefined;
    this.#rest(view);
  }

  /** It is not on screen any more. */
  #rest(view: SessionView): void {
    view.center = Number.POSITIVE_INFINITY;
    view.state.trim(view.state.rowCount, TAIL_ROWS * 2);
    this.#saveLater(view);
  }

  #close(view: SessionView): void {
    this.#views.delete(view.id);
    view.syncTurn++;
    this.#abortPages(view);
    if (view.subscribed) this.#send({ type: "unsubscribe", sessionId: view.id });
    this.#toSave.delete(view);
    this.#store(view);
    this.ledger.forget(view.id);
    this.options.forget(view.id);
    this.commands.forget(view.id);
    this.names.forget(view.id);
  }

  // What the user asks. Nothing is kept to send later: by then it could mean something else.

  /** Ends when the message is in the session, or when it is certain or likely that it is not. */
  prompt(sessionId: string, text: string, { images = [], files = [], named = [], comments = [], when, outside, now = false }: PromptOptions = {}): Promise<PromptResult> {
    const view = this.#views.get(sessionId);
    if (!view) return Promise.resolve({ ok: false, message: "This session is not open" });
    // It would leave the text out, and say nothing.
    if (outside && this.#sessions.find((s) => s.id === sessionId)?.guarded === undefined) return Promise.resolve({ ok: false, message: TOO_OLD });
    if (view.sending) return Promise.resolve({ ok: false, message: "The last message is still on its way" });
    this.#setProblem(view, "");
    const known = this.#sessions.find((s) => s.id === sessionId);
    const afterSeq = view.state.loaded ? view.state.lastSeq : (known?.lastSeq ?? 0);
    if (!this.#send({ type: "prompt", sessionId, text, ...(images.length > 0 ? { images } : {}), ...(files.length > 0 ? { files } : {}), ...(named.length > 0 ? { named } : {}), ...(comments.length > 0 ? { comments } : {}), ...(when ? { when } : {}), ...(outside ? { outside } : {}) })) {
      this.#setProblem(view, OFFLINE);
      return Promise.resolve({ ok: false, message: OFFLINE });
    }
    this.#connection.check();
    return new Promise((resolve) => {
      const timer = setTimeout(() => this.#sent(view, { ok: false, message: "The server did not confirm the message" }), PROMPT_TIMEOUT);
      const waited = new Set(view.waiting.messages.map(({ id }) => id));
      view.sending = { text: text.trim(), images, afterSeq, waited, now, lost: false, done: (result) => { clearTimeout(timer); resolve(result); } };
      this.#requestChange();
    });
  }

  #sent(view: SessionView, result: PromptResult): void {
    const { sending } = view;
    if (!sending) return;
    view.sending = undefined;
    sending.done(result.ok && sending.lost ? { ok: true, late: true } : result);
    if (!result.ok) this.#setProblem(view, result.message);
    this.#requestChange();
  }

  // Messages that wait for the agent

  removeWaiting(sessionId: string, id: string): boolean {
    return this.#ask(sessionId, { type: "waiting_remove", sessionId, id });
  }
  /** The agent reads it at the next step. If it can't, it is stopped and gets this next. */
  sendWaitingNow(sessionId: string, id: string): boolean {
    return this.#ask(sessionId, { type: "waiting_now", sessionId, id });
  }
  /** After a pause: goes on with the first one. */
  resumeWaiting(sessionId: string): boolean {
    return this.#ask(sessionId, { type: "waiting_resume", sessionId });
  }
  /** Removes one and gives it back, so that it can be changed. Undefined when the agent got it first, or when nobody knows. */
  takeWaiting(sessionId: string, id: string): Promise<Waiting | undefined> {
    const view = this.#views.get(sessionId);
    const message = view?.waiting.messages.find((m) => m.id === id);
    if (!view || !message || view.taking || !this.removeWaiting(sessionId, id)) return Promise.resolve(undefined);
    return new Promise((resolve) => {
      const timer = setTimeout(() => this.#took(view, undefined), TAKE_TIMEOUT);
      view.taking = { message, afterSeq: view.state.lastSeq, done: (taken) => { clearTimeout(timer); resolve(taken); } };
    });
  }

  #took(view: SessionView, message: Waiting | undefined): void {
    const { taking } = view;
    view.taking = undefined;
    taking?.done(message);
  }

  #ask(sessionId: string, message: ClientMessage): boolean {
    const view = this.#views.get(sessionId);
    const sent = this.#send(message);
    if (sent) this.#connection.check();
    if (view) this.#setProblem(view, sent ? "" : OFFLINE);
    return sent;
  }

  #waits(view: SessionView, list: WaitingList): void {
    // The rows first: they say which messages the agent already has.
    this.#drain();
    view.waiting = list;
    view.waitingKnown = true;
    const { sending, taking } = view;
    if (sending) {
      const mine = list.messages.find(({ id, text, images, from }) => !from && !sending.waited.has(id) && sameMessage(sending, text, images));
      if (mine) {
        this.#sent(view, { ok: true });
        if (sending.now && !sending.lost) this.sendWaitingNow(view.id, mine.id);
      }
    }
    if (taking && !list.messages.some(({ id }) => id === taking.message.id)) this.#took(view, taking.message);
    this.#caughtUp(view);
    this.#lost(view);
    this.#requestChange();
  }

  /** After a lost connection, and once the server said everything: the message never arrived. */
  #lost(view: SessionView): void {
    const live = this.#sessions.find((s) => s.id === view.id)?.live;
    if (view.current && view.sending?.lost && (view.waitingKnown || !live)) this.#sent(view, { ok: false, message: "Not sent. The connection was lost" });
  }

  /** Answers an approval once. The buttons stay off until the server confirms or refuses. */
  answer(sessionId: string, rowId: string, optionId: string): boolean {
    const view = this.#views.get(sessionId);
    if (!view || !this.canAnswer(sessionId) || view.answering.has(rowId)) return false;
    if (!this.#send({ type: "answer", sessionId, rowId, optionId })) return false;
    this.#connection.check();
    view.answering.set(rowId, optionId);
    this.#setProblem(view, "");
    this.#requestChange();
    return true;
  }

  /** Answers a question once, or leaves it to the agent. The server checks it, and only the first good one counts. */
  reply(sessionId: string, rowId: string, result: "answered" | "declined", content?: Content): boolean {
    const view = this.#views.get(sessionId);
    if (!view || !this.canAnswer(sessionId) || view.answering.has(rowId)) return false;
    if (!this.#send({ type: "reply", sessionId, rowId, result, ...(content ? { content } : {}) })) return false;
    this.#connection.check();
    view.answering.set(rowId, result);
    this.#setProblem(view, "");
    this.#requestChange();
    return true;
  }

  /**
   * Gives the agent's command a value, or not. The value goes straight to the server: it is not kept here, and never in
   * an error. The card stays until the server's event, and nothing is sent again by itself.
   */
  answerSecret(sessionId: string, rowId: string, answer: SecretAnswer): Promise<PromptResult> {
    return this.#answerCard(sessionId, rowId, answer.result, "secrets", answer);
  }
  /** Lets the server run a command with secrets, or not. */
  /** `changes` is the `rev` of the changed files that the user saw with it. */
  answerCommand(sessionId: string, rowId: string, answer: CommandAnswer, changes: number | null): Promise<PromptResult> {
    return this.#answerCard(sessionId, rowId, answer, "commands", { answer, changes });
  }
  /** It was sent, and this is where it is now. Or the user doesn't want to send it. */
  answerProposal(sessionId: string, rowId: string, state: "sent" | "declined", url: string | null = null): Promise<PromptResult> {
    return this.#answerCard(sessionId, rowId, state, "proposals", { state, url });
  }
  async #answerCard(sessionId: string, rowId: string, picked: string, kind: "secrets" | "commands" | "proposals", body: object): Promise<PromptResult> {
    const view = this.#views.get(sessionId);
    if (!view || !this.canAnswer(sessionId)) return { ok: false, message: OFFLINE };
    if (view.answering.has(rowId)) return { ok: false, message: "" };
    view.answering.set(rowId, picked);
    this.#setProblem(view, "");
    this.#requestChange();
    try {
      await this.#post(`/sessions/${encodeURIComponent(sessionId)}/${kind}/${encodeURIComponent(rowId)}`, body);
      return { ok: true };
    } catch (error) {
      view.answering.delete(rowId);
      this.#requestChange();
      return { ok: false, message: wordsOf(error) };
    }
  }

  /** Saves the model, or how hard it thinks. */
  setOption(sessionId: string, optionId: string, value: string): boolean {
    const view = this.#views.get(sessionId);
    const sent = this.options.set(sessionId, optionId, value);
    if (view) this.#setProblem(view, sent ? "" : OFFLINE);
    return sent;
  }

  /** The user decides that a finished session needs nothing more, or takes that back. */
  async settle(sessionId: string, settled: boolean): Promise<void> {
    const view = this.#views.get(sessionId);
    try {
      const { session } = await this.#post<{ session: Session }>(`/sessions/${encodeURIComponent(sessionId)}/settle`, { settled });
      this.#putSession(this.#own(readSession(session)));
      this.#saveSoon();
      this.requestFrame();
    } catch (error) {
      if (view) this.#setProblem(view, wordsOf(error));
    }
  }

  /** The session is out of the way until this time, in ms. `null`: it is back now. Says why when that is not possible. */
  async snooze(sessionId: string, until: number | null): Promise<string> {
    try {
      const { session } = await this.#post<{ session: Session }>(`/sessions/${encodeURIComponent(sessionId)}/snooze`, { until });
      this.#putSession(this.#own(readSession(session)));
      this.#saveSoon();
      this.requestFrame();
      return "";
    } catch (error) {
      return wordsOf(error);
    }
  }

  /** Asks about a session, next to its chat. Makes the side chat when there is none. Says why when that is not possible. */
  async askSide(sessionId: string, text: string): Promise<PromptResult> {
    try {
      const { session } = await this.#post<{ session: Session }>(`/sessions/${encodeURIComponent(sessionId)}/side`, { text });
      this.#putSession(this.#own(readSession(session)));
      this.requestFrame();
      return { ok: true };
    } catch (error) {
      return { ok: false, message: wordsOf(error) };
    }
  }
  /** Ends the side chat and deletes it. */
  async endSide(sessionId: string): Promise<PromptResult> {
    try {
      await this.#post(`/sessions/${encodeURIComponent(sessionId)}/side/end`, {});
      return { ok: true };
    } catch (error) {
      return { ok: false, message: wordsOf(error) };
    }
  }

  /** Changes the files of the session as a helper did in its copy: all of them, or none. */
  bringIn = async (sessionId: string, rowId: string): Promise<number> => (await this.#post<{ files: number }>(`/sessions/${encodeURIComponent(sessionId)}/bring-in`, { rowId })).files;

  stopTurn(sessionId: string): boolean {
    const view = this.#views.get(sessionId);
    if (view) this.#setProblem(view, "");
    return this.#send({ type: "stop", sessionId });
  }

  /** After a sign-in: sends the last message to the agent again. The server knows if there is one to send. */
  retry(sessionId: string): boolean {
    const view = this.#views.get(sessionId);
    const sent = this.#send({ type: "retry", sessionId });
    if (view) this.#setProblem(view, sent ? "" : OFFLINE);
    return sent;
  }

  /** What a session does that a limit has ended. */
  afterLimit(sessionId: string, then: AfterLimit): boolean {
    const view = this.#views.get(sessionId);
    const sent = this.#send({ type: "after_limit", sessionId, then });
    if (view) this.#setProblem(view, sent ? "" : OFFLINE);
    return sent;
  }

  #requestChange(): void {
    this.#requestsChanged = true;
    this.requestFrame();
  }

  #setProblem(view: SessionView, message: string): void {
    if (view.problem === message) return;
    view.problem = message;
    this.#requestChange();
  }

  /** An error names only the session, so everything that waits in this session is refused. */
  #refused(view: SessionView, message: string): void {
    if (view.sending) this.#sent(view, { ok: false, message });
    view.answering.clear();
    this.#took(view, undefined);
    this.options.refused(view.id);
    this.#setProblem(view, message);
    this.#requestChange();
  }

  /** After a lost connection: once every event is here, it is clear what the server never got. */
  #caughtUp(view: SessionView): void {
    if (view.current || !view.subscribed || view.state.lastSeq < view.target) return;
    view.current = true;
    if (view.problem === OFFLINE) this.#setProblem(view, "");
    this.#lost(view);
    if (view.answersLost) {
      view.answersLost = false;
      view.answering.clear();
    }
    this.#requestChange();
  }

  #confirm(view: SessionView, rows: Row[]): void {
    const { sending } = view;
    if (sending && rows.some((r) => r.type === "user" && !r.from && r.firstSeq > sending.afterSeq && sameMessage(sending, r.text, r.images))) {
      this.#sent(view, { ok: true });
    }
    for (const row of rows) if ("state" in row && row.state !== "open" && row.state !== "waiting") view.answering.delete(row.id);
  }

  async #readCache(view: SessionView): Promise<void> {
    const cached = await this.#options.cache?.rows(view.id);
    if (!cached || view.state.loaded || this.#views.get(view.id) !== view) return;
    try {
      if (cached.turns) view.turns.set(readTurns(cached.turns));
      this.#load(view, readSaved(cached), "cache");
    } catch (error) {
      console.warn("cache", error);
    }
  }

  /** The turns are only for folding, so without them the chat is just longer. */
  async #loadTurns(view: SessionView): Promise<void> {
    if (!this.#sessions.find((s) => s.id === view.id)?.live) return;
    const answer = view.turns.asking();
    try {
      answer(readTurns((await this.#json<{ turns: unknown }>(`/sessions/${encodeURIComponent(view.id)}/turns`)).turns));
      this.requestFrame();
    } catch (error) {
      console.warn("turns", error);
    }
  }

  #load(view: SessionView, snapshot: Snapshot, source: "cache" | "server") {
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
    view.broken = false;
    if (view.problem === BROKEN) this.#setProblem(view, "");
    const known = this.#sessions.find((s) => s.id === view.id);
    if (!view.current) view.target = known?.lastSeq ?? 0;
    // A number above the server's own means that the server lost or replaced its data.
    let snapshot = fresh || !view.state.loaded || (known !== undefined && view.state.lastSeq > known.lastSeq);
    while (snapshot) {
      try {
        // Together with the turns, so that a long one isn't shown open first.
        const [answer] = await Promise.all([this.#json<unknown>(`/sessions/${encodeURIComponent(view.id)}/rows?limit=${TAIL_ROWS}`), this.#loadTurns(view)]);
        if (!current()) return;
        const page = readPage(answer);
        const last = page.rows.at(-1);
        this.#load(view, { rows: page.rows, seq: page.seq, rowCount: last ? last.index + 1 : 0, plan: page.plan ?? null, ...(page.open ? { open: page.open } : {}), ...(page.back === undefined ? {} : { back: page.back }) }, "server");
        this.#confirm(view, page.rows);
        this.#saveLater(view);
        snapshot = false;
      } catch (error) {
        console.warn("snapshot", error);
        await new Promise((resolve) => setTimeout(resolve, RETRY_DELAY));
        if (!current()) return;
      }
    }
    if (view.subscribed) this.#send({ type: "unsubscribe", sessionId: view.id });
    view.subscribed = this.#send({ type: "subscribe", sessionId: view.id, afterSeq: view.state.lastSeq });
    // A turn can start or end between the answer and the subscription.
    if (view.subscribed) void this.#loadTurns(view);
    this.#caughtUp(view);
  }

  // Pages of older rows

  /** Ask for the rows from `start` to `end` that are missing. Cheap to call on every frame. With folded turns, `runs` are the parts that are not folded. */
  need(view: SessionView, start: number, end: number, runs: Runs = [[start, end]]): void {
    const { state } = view;
    if (!state.loaded) return;
    view.center = (start + end) / 2;
    view.needed = runs;
    const pagesOf = ([from, to]: Runs[number]) => [Math.floor(Math.max(0, from) / PAGE_SIZE), Math.floor((Math.min(to, state.rowCount) - 1) / PAGE_SIZE)] as const;
    for (const [page, request] of view.pages) {
      if (!runs.some((run) => { const [first, last] = pagesOf(run); return page >= first && page <= last; })) {
        request.abort();
        view.pages.delete(page);
      }
    }
    for (const run of runs) {
      const [first, last] = pagesOf(run);
      for (let page = first; page <= last; page++) {
        if (view.pages.size >= MAX_PAGE_REQUESTS) return;
        if (view.pages.has(page) || (view.pageRetryAt.get(page) ?? 0) > Date.now()) continue;
        const from = Math.max(run[0], page * PAGE_SIZE);
        const to = Math.min(run[1], state.rowCount, (page + 1) * PAGE_SIZE);
        for (let i = from; i < to; i++) {
          if (state.row(i)) continue;
          void this.#fetchPage(view, page);
          break;
        }
      }
    }
  }

  async #fetchPage(view: SessionView, page: number): Promise<void> {
    const request = new AbortController();
    view.pages.set(page, request);
    const end = view.state.beginRequest();
    try {
      const path = `/sessions/${encodeURIComponent(view.id)}/rows?start=${page * PAGE_SIZE}&limit=${PAGE_SIZE}`;
      const body = readPage(await this.#json(path, request.signal));
      this.#drain();
      view.state.addPage(body);
      view.state.trim(view.center, undefined, view.needed);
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

  /** Where the server is, with a token that still counts. */
  async #here(): Promise<Endpoint> {
    const now = await (this.#endpoint ?? this.#options.endpoint(false));
    if (now.until === undefined || now.until - Date.now() > PASS_MARGIN) return now;
    // The connection stays. Only new requests need the new one.
    this.#renewing ??= this.#options.endpoint(false).finally(() => (this.#renewing = undefined));
    const next = await this.#renewing;
    this.#endpoint = Promise.resolve(next);
    return next;
  }

  async #request(path: string, init: RequestInit = {}): Promise<Response> {
    const { url, token } = await this.#here();
    const headers = { ...(token === undefined ? {} : { Authorization: `Bearer ${token}` }), ...(init.body ? { "Content-Type": "application/json" } : {}) };
    return (this.#options.fetch ?? fetch)(url + this.#path(path), { cache: "no-store", redirect: "error", ...init, headers, credentials: token === undefined ? "same-origin" : "omit" });
  }

  async #get(path: string, signal?: AbortSignal): Promise<Response> {
    const response = await this.#request(path, { signal: signal ?? null });
    if (!response.ok) throw new Error(`GET ${path}: ${response.status}`);
    return response;
  }

  async #json<T>(path: string, signal?: AbortSignal): Promise<T> {
    return (await (await this.#get(path, signal)).json()) as T;
  }

  async output(sessionId: string, rowId: string): Promise<string> {
    return (await this.fullText(sessionId, rowId)).text;
  }

  /** The full output of a tool, or the full command or change of an approval. */
  async fullText(sessionId: string, rowId: string): Promise<FullText> {
    const response = await this.#get(`/sessions/${encodeURIComponent(sessionId)}/rows/${encodeURIComponent(rowId)}/output`);
    const data = await response.arrayBuffer();
    return { text: new TextDecoder("utf-8", { ignoreBOM: true }).decode(data), bytes: data.byteLength };
  }

  /** Asks which agents the server can start. After a failure, the last answer stays. */
  async loadAgents(): Promise<void> {
    try {
      this.#agents = readAgents((await this.#json<{ agents: unknown }>("/agents")).agents);
    } catch (error) {
      console.warn("agents", error);
      this.#agents ??= [];
    }
    this.#agentsChanged = true;
    this.requestFrame();
  }

  /** Makes a session and starts its agent. Throws an error whose message can be shown. */
  createSession = (wanted: NewSession): Promise<Session> => this.#createSession("/sessions", wanted);
  /** The same with text that other people wrote, and with the rules for it. */
  createGuarded = (wanted: NewGuarded): Promise<Session> => this.#createSession("/sessions/outside", wanted);
  /** The same with the choices of a setup. An older server says no, and doesn't start without a part of them. */
  createChosen = (wanted: NewChosen): Promise<Session> => this.#createSession("/sessions/setup", wanted);
  /** The same task for several models, each in its own copy. All of them start, or none. */
  createSeveral = async (wanted: NewSeveral): Promise<Session[]> => {
    const { sessions } = await this.#start<{ sessions: unknown }>("/sessions/several", wanted);
    const all = readSessions(sessions).map((session) => this.#own(session));
    for (const session of all) if (!this.#sessions.some((s) => s.id === session.id)) this.#putSession(session);
    this.requestFrame();
    return all;
  };
  /** What a session has done, to compare it with others. */
  result = async (sessionId: string): Promise<SessionResult> => readResult(await this.#look(`/sessions/${encodeURIComponent(sessionId)}/result`));
  /** Stops and settles the others that got the same task. Gives those that could not be settled, and why. */
  keep = async (sessionId: string): Promise<{ id: string; why: string }[]> =>
    readLeft((await this.#post<{ left: unknown }>(`/sessions/${encodeURIComponent(sessionId)}/keep`)).left).map(({ id, why }) => ({ id: this.#in(id), why }));
  /** From now on, the agent asks for each step again. */
  askAgain = (sessionId: string): Promise<unknown> => this.#post(`/sessions/${encodeURIComponent(sessionId)}/ask-again`);

  // Saved setups. Every server of the group has them all.

  setups = async (): Promise<SavedSetup[]> => readSetups((await this.#look<{ setups: unknown }>("/setups")).setups);
  /** Gives its id. */
  saveSetup = async (id: string | null, setup: Setup): Promise<string> => (await this.#post<{ id: string }>("/setups", { id, setup })).id;
  removeSetup = (id: string): Promise<unknown> => this.#post(`/setups/${encodeURIComponent(id)}/remove`);
  /** What it is on this server, and what is missing here. */
  checkSetup = async (setup: Setup): Promise<FoundSetup> => readFoundSetup(await this.#post("/setups/check", { setup }));
  /** The choices of a form or of a session, as other servers understand them. */
  aboutSetup = async (of: { folder: string; apps: string[] | null } | { session: string }): Promise<AboutSetup> => readAboutSetup(await this.#post("/setups/about", "session" in of ? { session: this.#out(of.session) } : of));
  setupChoices = async (folder: string): Promise<SetupChoices> => readSetupChoices(await this.#look(`/setups/choices?path=${encodeURIComponent(folder)}`));

  // Schedules. They live on the server that does the work. onShared says that they can have changed.

  schedules = async (): Promise<Schedules> => {
    const { schedules, ...rest } = readSchedules(await this.#look("/schedules"));
    return { ...rest, schedules: schedules.map((one) => ({ ...one, last: one.last && this.#ofRun(one.last) })) };
  };
  /** The newest first. */
  runsOf = async (id: string): Promise<Run[]> => readRunsOf((await this.#look<{ runs: unknown }>(`/schedules/${encodeURIComponent(id)}/runs`)).runs).map((run) => this.#ofRun(run));
  /** Gives its id. */
  saveSchedule = async (id: string | null, schedule: Schedule): Promise<string> => (await this.#post<{ id: string }>("/schedules", { id, schedule })).id;
  nextTimes = async (when: Times, zone: string): Promise<number[]> => readNext((await this.#post<{ next: unknown }>("/schedules/next", { when, zone })).next);
  /** `changed`: it was not so before. An older server doesn't say it. */
  pauseSchedule = (id: string, paused: boolean): Promise<{ changed?: boolean }> => this.#post(`/schedules/${encodeURIComponent(id)}/pause`, { paused });
  runNow = (id: string): Promise<unknown> => this.#post(`/schedules/${encodeURIComponent(id)}/run`);
  /** Makes a new key for requests, and the old one stops. Only this answer has it. */
  scheduleKey = async (id: string): Promise<{ address: string; key: string }> => readScheduleKey(await this.#post(`/schedules/${encodeURIComponent(id)}/key`));
  /** What ended this run may happen without asking from now on. */
  allowInSchedule = (id: string, run: number): Promise<unknown> => this.#post(`/schedules/${encodeURIComponent(id)}/allow`, { run });
  removeSchedule = (id: string): Promise<unknown> => this.#post(`/schedules/${encodeURIComponent(id)}/remove`);
  #ofRun(run: Run): Run {
    return run.session === null ? run : { ...run, session: this.#in(run.session) };
  }

  // How much the agents of this server worked. `zone`: whose days count.

  usage = async (zone: string, days: number): Promise<Usage> => {
    const usage = readUsage(await this.#look(`/usage?zone=${encodeURIComponent(zone)}&days=${days}`));
    return { ...usage, sessions: usage.sessions.map((one) => ({ ...one, id: this.#in(one.id) })) };
  };
  usageOfYear = async (zone: string, year: number): Promise<Year> => readYear(await this.#look(`/usage/year?zone=${encodeURIComponent(zone)}&year=${year}`));

  async #start<T>(path: string, wanted: object): Promise<T> {
    let response: Response;
    try {
      response = await this.#request(path, { method: "POST", body: JSON.stringify(wanted) });
    } catch {
      throw new Error(MAYBE_STARTED);
    }
    if (path !== "/sessions" && (response.status === 404 || response.status === 405)) throw new Error(path === "/sessions/outside" ? TOO_OLD : OLD);
    const body = (await response.json().catch(() => undefined)) as T & { error?: string } | undefined;
    if (!response.ok || !body) throw new Error(body?.error || `The server answered with an error (${response.status})`);
    return body;
  }

  async #createSession(path: string, wanted: NewSession): Promise<Session> {
    const body = await this.#start<{ session: unknown }>(path, wanted);
    const session = this.#own(readSession(body.session));
    // The socket may have told us about it already, and later than this answer.
    if (!this.#sessions.some((s) => s.id === session.id)) this.#putSession(session);
    this.requestFrame();
    return session;
  }

  /** What Git knows about a folder. Throws an error whose message can be shown. */
  async folder(path: string, signal?: AbortSignal): Promise<FolderInfo> {
    return readFolder(await this.#look(`/folder?path=${encodeURIComponent(path)}`, signal));
  }

  /** The projects with a session there, the last used first. A phone asks, because it can't look for folders. */
  projects = async (): Promise<ProjectFolder[]> => readProjects((await this.#look<{ projects: unknown }>("/projects")).projects);

  /** The commands of a project, by one of its folders or of its sessions. */
  commandsOf = async (of: { folder: string } | { session: string }): Promise<ProjectCommands> =>
    readProjectCommands(await this.#look(`/commands?${"session" in of ? `session=${encodeURIComponent(this.#out(of.session))}` : `folder=${encodeURIComponent(of.folder)}`}`));
  /** Only for one that the user wrote here. Without an id, it is new. */
  saveCommand = (folder: string, command: Pick<ProjectCommand, "name" | "command" | "when"> & { id?: string }): Promise<{ id: string }> => this.#post("/commands", { folder, ...command });
  removeCommand = (folder: string, id: string): Promise<unknown> => this.#post(`/commands/${encodeURIComponent(id)}/remove`, { folder });
  /** Whether a command of the repository may run. The id stands for everything that it says. */
  allowCommand = (folder: string, id: string, allow: boolean): Promise<unknown> => this.#post(`/commands/${encodeURIComponent(id)}/allow`, { folder, allow });

  // Notifications. Only a phone may ask.

  push = async (): Promise<PushState> => readPush(await this.#look("/push"));
  setPush = (subscription: object): Promise<unknown> => this.#post("/push", subscription);
  removePush = (): Promise<unknown> => this.#post("/push/off", {});
  /** Whether someone looks at the app. Every new connection says it again. */
  watch(on: boolean): void {
    this.#watching = on;
    this.#send({ type: "watching", on });
  }

  // The files of a session. Paths are relative to its folder. These throw an error whose message can be shown.

  files = (sessionId: string, path = "", signal?: AbortSignal): Promise<Folder> =>
    this.#look(`/sessions/${encodeURIComponent(sessionId)}/files${path === "" ? "" : `?path=${encodeURIComponent(path)}`}`, signal);
  file = (sessionId: string, path: string, signal?: AbortSignal): Promise<FileContent> =>
    this.#look(`/sessions/${encodeURIComponent(sessionId)}/file?path=${encodeURIComponent(path)}`, signal);
  find = (sessionId: string, query: string, signal?: AbortSignal): Promise<FoundFiles> =>
    this.#look(`/sessions/${encodeURIComponent(sessionId)}/find?q=${encodeURIComponent(query)}`, signal);

  /** Looks for a text in all rows and outputs of a session. */
  searchText = (sessionId: string, text: string, signal?: AbortSignal): Promise<Finds> =>
    this.#look(`/sessions/${encodeURIComponent(sessionId)}/search?q=${encodeURIComponent(text)}`, signal);

  /** What the user wrote in a session before that row, or at its end. */
  written = async (sessionId: string, before?: number): Promise<AllWritten> =>
    readAllWritten(await this.#look(`/sessions/${encodeURIComponent(sessionId)}/written${before === undefined ? "" : `?before=${before}`}`));

  /** What would happen if the user went back to the message in this row. */
  wayBack = async (sessionId: string, row: number): Promise<WayBack> =>
    readWayBack(await this.#look(`/sessions/${encodeURIComponent(sessionId)}/back?row=${row}`));
  /** That message and all after it leave the chat. `last` is the last row that the user saw. `now`: the files go back, too, and this is what the user saw the list for. */
  goBack = async (sessionId: string, row: { index: number; id: string }, last: string, now: string | null): Promise<void> => {
    await this.#post(`/sessions/${encodeURIComponent(sessionId)}/back`, { row: row.index, rowId: row.id, last, now });
  };

  /** Looks for what was said in all sessions of this server, the newest first. */
  searchAll = async (text: string, signal?: AbortSignal): Promise<AllSaid> => {
    const { finds, more } = readAllSaid(await this.#look(`/search?q=${encodeURIComponent(text)}`, signal));
    return { finds: finds.map((said) => ({ ...said, session: this.#in(said.session) })), more };
  };

  // Images

  /**
   * The file of an image. What is in it never decides how it is read. The browser keeps those of the first server. Those
   * of another one have to go away together with it.
   */
  async image({ id, type }: Image, signal?: AbortSignal): Promise<Blob> {
    const response = await this.#request(`/images/${encodeURIComponent(id)}`, { signal: signal ?? null, cache: this.#prefix ? "no-store" : "default" });
    if (!response.ok) throw new Error(`The server answered with an error (${response.status})`);
    return new Blob([await response.arrayBuffer()], { type });
  }
  uploadImage = async (file: Blob, upload: Upload): Promise<Image> => uploadImage(await this.#here(), file, upload);

  /** Every image of a session, in the order of the chat. */
  async images(sessionId: string): Promise<PlacedImage[]> {
    return (await this.#json<{ images: PlacedImage[] }>(`/sessions/${encodeURIComponent(sessionId)}/images`)).images;
  }

  // Settings

  /** Where sessions and copies are kept. */
  computer = async (): Promise<Computer> => {
    const computer = readComputer(await this.#look("/computer"));
    return { ...computer, copies: computer.copies.map((copy) => ({ ...copy, sessionId: copy.sessionId === null ? null : this.#in(copy.sessionId) })) };
  };
  /** What a clean-up would delete now, of settled sessions that nothing happened in for so many days. 0: all of them. */
  cleanup = async (days: 0 | 7 | 30 | 90): Promise<Cleanup> => {
    const { settled, go, stay } = readCleanup(await this.#look(`/cleanup?days=${days}`));
    const own = <T extends { id: string }>(all: T[]) => all.map((one) => ({ ...one, id: this.#in(one.id) }));
    return { settled, go: own(go), stay: own(stay) };
  };
  /** Deletes only these, and only when they can still go. */
  cleanUp = async (ids: string[]): Promise<Cleaned> => {
    const { gone, stay } = readCleaned(await this.#post("/cleanup", { ids: ids.map((id) => this.#out(id)) }));
    return { gone: gone.map((id) => this.#in(id)), stay: stay.map((one) => ({ ...one, id: this.#in(one.id) })) };
  };
  copiesSpace = async (): Promise<CopiesSpace> => readSpace(await this.#look("/copies/space"));
  /** Deletes a separate copy. With `lose`, also when that loses changes. */
  removeCopy = (path: string, lose: boolean): Promise<unknown> => this.#post("/copies/remove", { path, lose });

  // Variables. These throw an error whose message can be shown. Values are sent, and never kept or logged.

  variables = async (): Promise<Variables> => {
    const variables = readVariables(await this.#look("/variables"));
    // Without a session, the command came from a terminal.
    return { ...variables, uses: variables.uses.map((use) => (use.sessionId ? { ...use, sessionId: this.#in(use.sessionId) } : use)) };
  };
  /** Runs when something about them changed. */
  onVariables = (listener: Listener) => subscribeTo(this.#variableListeners, listener);
  /** All or none. Without `replace`, it throws VariablesExist when one of them is there already. */
  addVariables = (variables: NewVariable[], replace: boolean): Promise<void> => this.#save("/variables", { variables, replace });
  /** All or none. It throws VariablesExist when one of the names has another value. */
  saveFound = (found: FoundSecrets): Promise<void> =>
    this.#save("/variables/found", "session" in found.in ? { ...found, in: { session: this.#out(found.in.session) } } : found);
  async #save(path: string, content: object): Promise<void> {
    const response = await this.#request(path, { method: "POST", body: JSON.stringify(content) });
    if (response.status !== 409) return void (await this.#answer(response));
    const { error, names } = (await response.json().catch(() => ({}))) as { error?: string; names?: string[] };
    throw new VariablesExist(error || "They exist already", names ?? []);
  }
  changeVariable = (id: string, part: { value?: string; kind?: Variable["kind"] }): Promise<unknown> => this.#post(`/variables/${encodeURIComponent(id)}`, part);
  /** The user says that one from a terminal is right. */
  acceptVariable = (id: string): Promise<unknown> => this.#post(`/variables/${encodeURIComponent(id)}/accept`);
  /** A server that has it seals it for others. The value never comes here. `project` is its key on that server. */
  sealVariable = async (id: string, servers: { machine: string; project: string | null }[]): Promise<SealedBox[]> => (await this.#post<{ boxes: SealedBox[] }>(`/variables/${encodeURIComponent(id)}/seal`, { for: servers })).boxes;
  /** Tells the group what was sealed, or what is taken away. All or none. */
  giveBoxes = (boxes: SealedBox[]): Promise<unknown> => this.#post("/shared/variables", { boxes });
  removeVariable = (id: string): Promise<unknown> => this.#post(`/variables/${encodeURIComponent(id)}/remove`);

  /** The commands from a terminal that wait for the user. */
  runs = async (): Promise<TerminalRuns> => {
    const { runs, allowed } = await this.#look<Record<keyof TerminalRuns, unknown>>("/runs");
    return { runs: readRuns(runs), allowed: readRuns(allowed) };
  };
  forgetRun = (id: string): Promise<unknown> => this.#post(`/runs/${encodeURIComponent(id)}/forget`, {});
  answerRun = (id: string, answer: RunAnswer): Promise<unknown> => this.#post(`/runs/${encodeURIComponent(id)}`, { answer });
  /** Runs when that list may have changed, also after a new connection. */
  onRuns = (listener: Listener) => subscribeTo(this.#runListeners, listener);

  /** The approvals and the questions that wait at the end of a session, as far as they are among the last rows. */
  async openRows(sessionId: string): Promise<Extract<Row, { type: "ask" | "question" }>[]> {
    const { rows } = readPage(await this.#json(`/sessions/${encodeURIComponent(sessionId)}/rows?limit=${TAIL_ROWS}`));
    return rows.filter((row) => (row.type === "ask" || row.type === "question") && row.state === "open") as Extract<Row, { type: "ask" | "question" }>[];
  }

  /** What is different in the folder of a session since it started. */
  changes = (sessionId: string): Promise<Changes> => this.#json(`/sessions/${encodeURIComponent(sessionId)}/changes`);

  /** The made-up change for the speed test. */
  async diff(): Promise<DiffFile[]> {
    return (await this.#json<{ files: DiffFile[] }>("/diff/bench")).files;
  }

  // Phones that may connect. Only the desktop may ask this. Names and codes are never logged or saved.

  phones = (): Promise<Phones> => this.#json("/phones");
  newPhoneCode = (): Promise<PhoneCode> => this.#post("/phones/code");
  removePhone = (id: string): Promise<unknown> => this.#post(`/phones/${encodeURIComponent(id)}/remove`);

  // The group of this computer, and what it is. Only the app on a desktop may ask. An invitation is never logged or saved.

  shared = async (): Promise<Shared> => readShared(await this.#look("/shared"));
  /** The same for a phone, which hears only names. */
  group = async (): Promise<Shared> => readGroup(await this.#look("/shared"));
  /** Runs when something about the group changed. */
  onShared = (listener: Listener) => subscribeTo(this.#sharedListeners, listener);
  invite = (): Promise<Invitation> => this.#post("/shared/invite", {});
  /** `control`: the app of the computer that made the invitation may use this one. */
  join = (invitation: string, name: string, control: boolean): Promise<unknown> => this.#post("/shared/join", { invitation, name, control });
  /** The name counts for all. The addresses of another computer count only here. */
  setMachine = (machine: string, name: string, addresses: string[]): Promise<unknown> => this.#post("/shared/items", { item: `machine/${machine}`, content: { name, addresses } });
  /** What counts for the limits of use on this server. */
  used = async (): Promise<Used> => readUsed(await this.#look("/limits"));
  /** A setting that all computers of the group share, such as `app/text-size`. Null takes it away. */
  /** Says when the version is from that counts now. An older server doesn't say it. */
  setShared = async (name: string, content: unknown): Promise<number | undefined> => {
    const { at } = await this.#post<{ at?: unknown }>("/shared/items", { item: `setting/${name}`, content });
    return typeof at === "number" ? at : undefined;
  };
  setControl = (machine: string, allowed: boolean): Promise<unknown> => this.#post("/shared/control", { machine, allowed });
  removeMachine = (machine: string): Promise<unknown> => this.#post("/shared/remove", { machine });
  /** What agents of other servers may do here. */
  links = async (): Promise<Links> => readLinks(await this.#look("/links"));
  /** What agents on `from` may do on `to`. Only for the server itself this is also the yes. Otherwise more waits for one there. */
  setLink = (to: string, from: string, access: Access): Promise<unknown> => this.#post("/shared/items", { item: `access/${to}/${from}`, content: access });
  /** This command asks again. */
  forgetCommand = (from: string, command: AllowedCommand): Promise<unknown> => this.#post("/links/forget", { from, ...command });
  /** This computer is then alone, with a new key. */
  leaveGroup = (): Promise<unknown> => this.#post("/shared/leave", {});

  // A server on another computer, over the user's own ssh. Only the server of this app does this, and only for it.

  tailnet = async (): Promise<Tailnet> => readTailnet(await this.#look("/tailnet"));
  /** Connects, and looks at it. `machine` is a server of the group that should be there. */
  lookAt = (host: string, machine?: string): Promise<Install> => this.#post("/installs", { host, machine });
  install = (id: string): Promise<Install> => this.#look(`/installs/${encodeURIComponent(id)}`);
  runInstall = (id: string, task: "install" | "update" | "remove", { name, address }: { name: string; address: string }): Promise<Install> => this.#post(`/installs/${encodeURIComponent(id)}/go`, { task, name, address });
  /** Ends what it does there, and forgets it. */
  stopInstall = (id: string): Promise<unknown> => this.#post(`/installs/${encodeURIComponent(id)}/stop`);

  // Accounts at GitHub and GitLab. Only the app of this computer may ask. A token goes out here, and never comes back.

  codeAccounts = async (): Promise<CodeAccount[]> => readCodeAccounts((await this.#look<{ accounts: unknown }>("/code/accounts")).accounts);
  /** Runs when one of them changed. */
  onCode = (listener: Listener) => subscribeTo(this.#codeListeners, listener);
  codeProgram = async (kind: CodeHostKind, address: string): Promise<CodeProgram> => readCodeProgram(await this.#post("/code/program", { kind, address }));
  /** Asks the code host who this is, and saves nothing. */
  checkCode = async (wanted: CodeWanted): Promise<CodeAbout> => readCodeAbout((await this.#post<{ account: unknown }>("/code/check", wanted)).account);
  addCode = async (wanted: CodeWanted): Promise<CodeAccount> => readCodeAccount((await this.#post<{ account: unknown }>("/code/accounts", wanted)).account);
  renewCode = async (id: string, token: string): Promise<CodeAccount> => readCodeAccount((await this.#post<{ account: unknown }>(`/code/accounts/${encodeURIComponent(id)}/renew`, { token })).account);
  /** Nothing: it is called by its login again. */
  nameCode = (id: string, name: string): Promise<unknown> => this.#post(`/code/accounts/${encodeURIComponent(id)}/name`, { name });
  removeCode = (id: string): Promise<unknown> => this.#post(`/code/accounts/${encodeURIComponent(id)}/remove`, {});

  /** The requests that ADE looks at for sessions, also for those on other servers. `onCode` says when one changed. */
  codeWatches = async (): Promise<CodeWatch[]> => readCodeWatches((await this.#look<{ watches: unknown }>("/code/watches")).watches);
  watchCode = (wanted: NewWatch): Promise<unknown> => this.#post("/code/watches", wanted);
  /** Also takes one out of the list that has ended. */
  stopWatch = (id: string): Promise<unknown> => this.#post(`/code/watches/${encodeURIComponent(id)}/stop`, {});

  codeProjects = async (id: string, page: string | null = null): Promise<{ projects: CodeProject[]; next: string | null }> => readCodeProjects(await this.#code(id, "projects", { page }));
  codeItems = async (id: string, list: CodeList, page: string | null = null): Promise<{ items: CodeItem[]; next: string | null }> => readCodeItems(await this.#code(id, "items", { ...list, page }));
  codeItem = async (id: string, { project, kind, number }: CodePlace): Promise<CodeDetail> => readCodeDetail((await this.#code<{ item: unknown }>(id, "item", { project, kind, number })).item);
  codeComments = async (id: string, { project, kind, number }: CodePlace, page: string | null = null): Promise<{ comments: CodeComment[]; next: string | null }> => readCodeComments(await this.#code(id, "comments", { project, kind, number, page }));
  codeChecks = async (id: string, { project, number }: CodePlace, commit: string): Promise<CodeChecks> => readCodeChecks(await this.#code(id, "checks", { project, number, commit }));
  codeProject = async (id: string, project: string): Promise<CodeProject> => readCodeProject((await this.#code<{ project: unknown }>(id, "project", { project })).project);
  /** These two send something there. Nothing is ever sent again by itself. */
  createChange = async (id: string, change: NewChange): Promise<CodeItem> => readCodeItem((await this.#post<{ item: unknown }>(`/code/accounts/${encodeURIComponent(id)}/change`, change)).item);
  writeComment = async (id: string, comment: NewComment): Promise<CodeComment> => readCodeComment((await this.#post<{ comment: unknown }>(`/code/accounts/${encodeURIComponent(id)}/comment`, comment)).comment);
  #code<T>(id: string, what: string, asked: Record<string, string | number | null>): Promise<T> {
    const given = Object.entries(asked).filter(([, value]) => value !== null).map(([name, value]) => [name, String(value)]);
    return this.#look(`/code/accounts/${encodeURIComponent(id)}/${what}?${new URLSearchParams(given)}`);
  }

  // The marketplace: what the registries have, saved on this server, and the agents that it installs.

  marketApps = async (): Promise<MarketApps> => readMarketApps(await this.#look("/market/apps"));
  marketAgents = async (): Promise<MarketAgents> => readMarketAgents(await this.#look("/market/agents"));
  /** Runs when a list changed, or an agent that is being installed. */
  onMarket = (listener: Listener) => subscribeTo(this.#marketListeners, listener);
  /** Reads a list again when it is old, or always with `force`. */
  lookAtMarket = (what: "agents" | "apps", force = false): Promise<unknown> => this.#post("/market/look", { what, force });
  /** One app that a search found before. It can be gone. */
  lookAtMarketApp = (app: string): Promise<unknown> => this.#post("/market/look", { app });
  /** The picture of who made an app that a search found. The server asks for it at the site of the publisher, and saves it. An error when that gave no answer. */
  async marketLogo(app: string): Promise<Blob | undefined> {
    const response = await this.#get(`/market/logo?app=${encodeURIComponent(app)}`);
    const type = response.headers.get("content-type") ?? "";
    return response.status === 200 && /^image\/[\w.+-]+$/.test(type) ? new Blob([await response.arrayBuffer()], { type }) : undefined;
  }
  /** Sends these words to the registry. Gives the ids of what it found, which is saved. */
  searchMarket = async (words: string): Promise<string[]> => readFoundApps(await this.#post("/market/search", { text: words })).names;
  /** `print`: what the user saw. */
  installAgent = (id: string, print: string): Promise<unknown> => this.#marketAgent(id, "install", { print });
  stopAgentInstall = (id: string): Promise<unknown> => this.#marketAgent(id, "stop");
  removeAgent = (id: string): Promise<unknown> => this.#marketAgent(id, "remove");
  #marketAgent(id: string, what: string, content?: object): Promise<unknown> {
    return this.#post(`/market/agents/${encodeURIComponent(id)}/${what}`, content);
  }

  // Connected apps, whose tools the agents of this server can use. A value goes out here, and never comes back.

  toolApps = async (): Promise<ToolApps> => readToolApps(await this.#look("/tools"));
  /** Runs when one of them changed. */
  onTools = (listener: Listener) => subscribeTo(this.#toolListeners, listener);
  /** What an address says about itself. Nothing is saved. */
  askTool = async (place: ToolPlace, signal?: AbortSignal): Promise<AskedTool> => readAsked(await this.#post("/tools/ask", { place }, signal));
  /** Asks the app for its tools, and saves it when that works. */
  addTool = async (wanted: NewTool): Promise<MadeAccount> => readMade(await this.#post("/tools", wanted));
  startToolSignIn = async (wanted: ToolSignIn): Promise<StartedSignIn> => readStarted(await this.#post("/tools/sign-in", wanted));
  finishToolSignIn = async (id: string, brought: { state: string; code: string; iss: string | null }): Promise<MadeAccount> => readMade(await this.#post(`/tools/sign-in/${encodeURIComponent(id)}`, brought));
  cancelToolSignIn = (id: string): Promise<unknown> => this.#post(`/tools/sign-in/${encodeURIComponent(id)}/cancel`);
  /** Waits for the browser. Only the server on this computer hears it. */
  awaitBrowser = async (state: string, signal: AbortSignal): Promise<BroughtBack> => readBrought(await this.#answer(await this.#request("/tools/await", { method: "POST", body: JSON.stringify({ state }), signal })));
  renewTool = async (account: string, fields: [name: string, value: string][]): Promise<MadeAccount> => readMade(await this.#toolAccount(account, "renew", { fields }));
  /** Nothing: it is called like its app again. */
  nameToolAccount = (account: string, name: string): Promise<unknown> => this.#toolAccount(account, "name", { name });
  giveTool = (account: string, projects: string[]): Promise<unknown> => this.#toolAccount(account, "projects", { projects });
  /** Null is all agents. With projects, both change at once, or nothing does. */
  giveToolTo = (account: string, agents: string[] | null, projects?: string[]): Promise<unknown> => this.#toolAccount(account, "agents", { agents, ...(projects ? { projects } : {}) });
  lookAtTool = (account: string): Promise<unknown> => this.#toolAccount(account, "look");
  removeTool = (account: string): Promise<unknown> => this.#toolAccount(account, "remove");
  nameToolApp = (app: string, name: string): Promise<unknown> => this.#post(`/tools/apps/${encodeURIComponent(app)}/name`, { name });
  /** `prints`: what the user saw. The server refuses a tool that changed since then. */
  ruleTools = (app: string, rules: { tool: string; rule: ToolRule; prints: string[] }[]): Promise<unknown> => this.#post(`/tools/apps/${encodeURIComponent(app)}/rules`, { rules });
  #toolAccount<T>(id: string, what: string, content?: object): Promise<T> {
    return this.#post(`/tools/accounts/${encodeURIComponent(id)}/${what}`, content);
  }

  // From a session to a request. Its own server pushes, with the sign-in of that computer.

  pushable = async (sessionId: string): Promise<Push> => readPushable(await this.#look(`/sessions/${encodeURIComponent(sessionId)}/push`));
  /** Only when the commit and the address are still those that the user saw. It throws MoreCommits when there are others. */
  async pushBranch(sessionId: string, seen: SeenPush): Promise<void> {
    const response = await this.#request(`/sessions/${encodeURIComponent(sessionId)}/push`, { method: "POST", body: JSON.stringify(seen) });
    if (response.status === 409) {
      const answer = (await response.clone().json().catch(() => ({}))) as { error?: string; commits?: unknown };
      if (Array.isArray(answer.commits)) throw new MoreCommits(answer.error ?? "", readMore(answer));
    }
    await this.#answer(response);
  }
  /** The session belongs to this, and the lists show it there. */
  addItem = (sessionId: string, item: CodeRef): Promise<unknown> => this.#post(`/sessions/${encodeURIComponent(sessionId)}/items`, { item });

  // Backups of this computer. Only its own app may ask. The words of the user never go to a server.

  backup = async (): Promise<BackupState> => readBackup(await this.#look("/backup"));
  setKit = async (kit: { recipient: string; signer: string; permit: Signed }): Promise<BackupState> => readBackup(await this.#post("/backup/kit", kit));
  /** Ends the backups, also those to the repository. What was saved stays where it is. */
  removeKit = async (): Promise<BackupState> => readBackup(await this.#post("/backup/kit/remove"));
  /** An encrypted file. */
  async backupFile(): Promise<Blob> {
    const response = await this.#request("/backup/file", { method: "POST" });
    return response.ok ? new Blob([await response.arrayBuffer()], { type: "application/octet-stream" }) : this.#answer(response);
  }
  /** Saves a first backup there. When that doesn't work, nothing is changed. */
  setRepository = async (url: string | null): Promise<BackupState> => readBackup(await this.#post("/backup/repository", { url }));
  saveBackup = async (): Promise<BackupState> => readBackup(await this.#post("/backup/save"));
  fetchBackups = async (url: string): Promise<BackupFiles> => readBackupFiles(await this.#post("/backup/fetch", { url }));
  /** What is there already stays as it is. All or none of the rest. */
  restoreBackup = async (parts: { settings: { item: string; content: string }[]; variables: NewVariable[] }): Promise<Restored> => readRestored(await this.#post("/backup/restore", parts));

  about = async (): Promise<About> => readAbout(await this.#look("/about"));
  /** What the agents use, and where programs listen. An older server doesn't know it. */
  processes = async (): Promise<Processes> => {
    const { sessions, ports, more } = readProcesses(await this.#look("/processes"));
    return {
      sessions: Object.fromEntries(Object.entries(sessions).map(([id, bytes]) => [this.#in(id), bytes])),
      ports: ports.slice(0, MOST_PORTS).map((port) => ({ ...port, session: port.session === null ? null : this.#in(port.session) })), more: more || ports.length > MOST_PORTS,
    };
  };

  /** Throws an error whose message can be shown. */
  async #post<T>(path: string, content?: object, signal?: AbortSignal): Promise<T> {
    return this.#answer(await this.#request(path, { method: "POST", ...(signal ? { signal } : {}), ...(content ? { body: JSON.stringify(content) } : {}) }));
  }

  /** Like #post(), without changing anything. */
  async #look<T>(path: string, signal?: AbortSignal): Promise<T> {
    return this.#answer(await this.#request(path, { signal: signal ?? null }));
  }

  async #answer<T>(response: Response): Promise<T> {
    const body = (await response.json().catch(() => ({}))) as T & { error?: string; code?: unknown; browser?: unknown; server?: unknown; printed?: unknown };
    const problem = body.error || `The server answered with an error (${response.status})`;
    if (!response.ok) throw Object.assign(typeof body.code === "string" ? new CodeError(problem, body.code, body) : new Error(problem), { status: response.status });
    return body;
  }

  #setProblems(problems: Problem[]): void {
    this.#problems = knownProblems(problems);
    tell(this.#problemListeners);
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
        this.#forgetMissing(message.sessions);
        this.#setSessions(message.sessions);
        this.#setProblems(message.problems ?? []);
        if (this.#watching !== undefined) this.#send({ type: "watching", on: this.#watching });
        for (const view of this.#views.values()) void this.#sync(view, false);
        this.terminals.connected();
        this.options.connected();
        this.commands.connected();
        tell([...this.#runListeners, ...this.#sharedListeners]);
        this.#news();
        break;
      case "reset": {
        this.#drain();
        const view = this.#views.get(message.sessionId);
        if (!view) break;
        view.subscribed = false;
        view.current = false;
        void this.#sync(view, true);
        break;
      }
      case "session":
        this.#putSession(message.session);
        this.#news();
        break;
      case "gone":
        this.#forgetSessions(message.sessionIds);
        this.#news();
        break;
      case "waiting": {
        const view = this.#views.get(message.sessionId);
        if (view) this.#waits(view, { paused: message.paused, messages: message.messages });
        break;
      }
      case "turn": {
        // The rows before it belong to the turn before it.
        this.#drain();
        const view = this.#views.get(message.sessionId);
        if (view?.turns.put(message.turn)) view.state.plan = null;
        if (view) this.#saveLater(view);
        break;
      }
      case "variables":
        tell(this.#variableListeners);
        break;
      case "runs":
        tell(this.#runListeners);
        break;
      case "shared":
        tell(this.#sharedListeners);
        break;
      case "code":
        tell(this.#codeListeners);
        break;
      case "problems":
        this.#setProblems(message.problems);
        break;
      case "tools":
        tell(this.#toolListeners);
        break;
      case "market":
        tell(this.#marketListeners);
        if (message.agents) void this.loadAgents();
        break;
      case "options":
        this.options.stale(message.sessionId);
        break;
      case "commands":
        this.commands.stale(message.sessionId);
        break;
      case "term_runs":
        if (this.terminals.runs(message.termId, message.command)) this.requestFrame();
        break;
      case "term_exit":
        this.terminals.exited(message.termId, message.code);
        break;
      case "sign_in":
        this.signIns.received(message.agent, message.state);
        break;
      case "error":
        // It can hold the agent's words about an account, so it is never logged, also when it comes too late.
        if (message.agent !== undefined) {
          this.signIns.refused(message.agent, message.message, message.termId);
          break;
        }
        console.warn("server", message.message, message.sessionId ?? message.termId ?? "");
        // First what came before it: that can already confirm what the user asked.
        this.#drain();
        for (const view of this.#views.values()) if (view.id === message.sessionId) this.#refused(view, message.message);
        break;
    }
    this.requestFrame();
  }

  #news(): void {
    tell(this.#newsListeners);
  }

  #disconnected(): void {
    // Fold what already arrived, so that the resume point is exact.
    this.#drain();
    for (const view of this.#views.values()) {
      view.subscribed = false;
      view.current = false;
      view.syncTurn++;
      view.waitingKnown = false;
      if (view.sending) view.sending.lost = true;
      view.answersLost = view.answering.size > 0;
    }
    this.signIns.disconnected();
    this.#requestsChanged = true;
    this.requestFrame();
  }

  #drain(): void {
    if (this.#queue.length === 0) return;
    const queue = this.#queue;
    this.#queue = [];
    this.#queued = 0;
    for (const { sessionId, events } of queue) {
      const view = this.#views.get(sessionId);
      if (!view?.state.loaded || view.broken) continue;
      try {
        this.#apply(view, events);
      } catch (error) {
        this.#broke(view, error);
      }
    }
  }

  /** The other sessions go on. */
  #broke(view: SessionView, error: unknown): void {
    console.error("session", error);
    view.broken = true;
    this.#setProblem(view, BROKEN);
  }

  #apply(view: SessionView, events: AdeEvent[]): void {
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
      if (event.kind === "status") {
        this.#setStatus(view.id, event.status, event.ts, view.asked);
        this.#setProblem(view, "");
      } else if (event.kind === "back") {
        view.turns.cut(event.row);
      } else if (event.kind === "user") {
        const { sending, taking } = view;
        if (sending && !event.from && event.seq > sending.afterSeq && sameMessage(sending, event.text, event.images)) this.#sent(view, { ok: true });
        // The agent was faster than the user who wanted to change it.
        if (taking && event.seq > taking.afterSeq && sameMessage({ text: taking.message.text.trim(), images: taking.message.images.map(({ id }) => id) }, event.text, event.images)) this.#took(view, undefined);
      } else if (event.kind === "ask") view.asked = "approval";
      else if (event.kind === "question") view.asked = "question";
      else if (event.kind === "secret") view.asked = "value";
      else if (event.kind === "command" && event.state === "waiting") view.asked = "command";
      else if (event.kind === "proposal") view.asked = "proposal";
      else if ((event.kind === "ask_end" || event.kind === "question_end" || event.kind === "secret_end" || event.kind === "proposal_end" || event.kind === "command_start" || event.kind === "command_end") && view.answering.delete(event.rowId)) this.#requestChange();
    }
    if (gap) this.#gap(view);
    else this.#caughtUp(view);
    if (!applied) return;
    if (!gap) view.resyncStarted = 0;
    view.state.trim(view === this.#active ? view.center : view.state.rowCount, view === this.#active ? undefined : TAIL_ROWS * 2, view === this.#active ? view.needed : []);
    this.#saveLater(view);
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

  /** This device knew them, and they were deleted while it was away. */
  #forgetMissing(sessions: Session[]): void {
    const there = new Set(sessions.map(({ id }) => id));
    // A server whose data was brought back has them again.
    for (const id of there) this.#gone.delete(id);
    const known = new Set([...this.#sessions.map(({ id }) => id), ...this.#views.keys()]);
    this.#forgetSessions([...known].filter((id) => !there.has(id)));
  }

  /** The user deleted them, so nothing of them stays, also not on the disk of this device. */
  #forgetSessions(ids: string[]): void {
    if (ids.length === 0) return;
    const gone = new Set(ids);
    for (const id of gone) {
      this.#gone.add(id);
      const view = this.#views.get(id);
      if (view === this.#active) this.#active = undefined;
      if (view) this.#close(view);
      this.options.forget(id);
      this.commands.forget(id);
      this.names.forget(id);
      void this.#options.cache?.removeRows(id).catch((error: unknown) => console.warn("cache", error));
    }
    this.#sessions = this.#sessions.filter(({ id }) => !gone.has(id));
    void this.#options.cache?.saveSessions(this.#sessions).catch((error: unknown) => console.warn("cache", error));
    this.#sessionsChanged = true;
    this.requestFrame();
  }
  /** Whether the user deleted this session. */
  isGone = (sessionId: string): boolean => this.#gone.has(sessionId);

  #putSession(session: Session): void {
    // A server tells only about one that it has.
    this.#gone.delete(session.id);
    const index = this.#sessions.findIndex((s) => s.id === session.id);
    this.#sessions = index < 0 ? [session, ...this.#sessions] : this.#sessions.with(index, session);
    this.#sessionsChanged = true;
  }

  /** The event comes before the message with the whole session, which then has the last word. */
  #setStatus(sessionId: string, status: Session["status"], statusAt: number, asked: Session["waiting"]): void {
    const session = this.#sessions.find((s) => s.id === sessionId);
    if (!session || session.status === status) return;
    this.#putSession(readSession({ ...session, status, statusAt, waiting: status === "needs_you" ? asked : null, settled: session.settled && status === "done" }));
  }

  // Drawing

  #frame(): void {
    this.#drain();
    if (this.#options.visible && !this.#options.visible()) return;
    const batch = this.#options.batch ?? ((update) => update());
    batch(() => void this.draw());
  }

  /** Applies what came in since the last frame. */
  advance(): void {
    this.#drain();
  }

  /** Tells everybody who shows something of this server. Gives the rows that changed in the open session. */
  draw(): { sessionId: string; rows: number[] } {
    let changed = { sessionId: "", rows: [] as number[] };
    // Changes in other sessions are read when they are opened.
    for (const view of this.#views.values()) {
      if (view.broken) continue;
      try {
        const rows = view.notify();
        if (view === this.#active) changed = { sessionId: view.id, rows };
      } catch (error) {
        this.#broke(view, error);
      }
    }
    if (this.#sessionsChanged) {
      this.#sessionsChanged = false;
      tell(this.#sessionListeners);
    }
    const link = this.connected ? "connected" : this.#connection.failed > 0 ? "unreachable" : "connecting";
    if (this.#linkShown !== link) {
      this.#linkShown = link;
      tell(this.#connectedListeners);
    }
    if (this.#agentsChanged) {
      this.#agentsChanged = false;
      tell(this.#agentListeners);
    }
    if (this.#requestsChanged) {
      this.#requestsChanged = false;
      tell(this.#requestListeners);
    }
    tell(this.#frameListeners, changed);
    return changed;
  }

  // Cache

  #saveLater(view: SessionView): void {
    if (!this.#options.cache) return;
    this.#toSave.add(view);
    this.#saveSoon();
  }

  /** At least the list, such as after a decision of the user. */
  #saveSoon(): void {
    if (this.#options.cache) this.#saveTimer ??= setTimeout(() => void this.save(), SAVE_DELAY);
  }

  #store(view: SessionView): Promise<void> | undefined {
    if (!view.state.loaded) return;
    return this.#options.cache?.saveRows({ ...view.state.tail(), ...(view.turns.all ? { turns: view.turns.all } : {}), sessionId: view.id, savedAt: Date.now() });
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
