import type { Cache } from "./cache.ts";
import { AdeClient, serverOf, type ClientOptions, type Link, type PromptOptions, type PromptResult, type SessionView, type WaitingList } from "./client.ts";
import { FrameLoop, tell } from "./frame.ts";
import type { Names } from "./names.ts";
import type { AfterLimit, AllWritten, WayBack, SessionResult, CodeRef, Push, SeenPush, Agent, AgentCommand, AgentOption, Changes, CommandAnswer, Content, Endpoint, FileContent, Finds, Folder, FoundFiles, Image, Machine, PlacedImage, PlanEntry, SecretAnswer, Session, Shared, Waiting, Problem } from "./protocol.ts";
import type { AskRow, CardRow, QuestionRow, Runs } from "./session-state.ts";

// Several servers in one app. `docs/servers.md` is the contract. Each server has a client of its own, and this looks
// like one client for the rest of the app: what is about a session goes to the server of that session.

/** What the app remembers about a server, to show it before anything has answered. */
export type KnownServer = { id: string; name: string; lastSeen: number | null };
export type ServerState = "ready" | "connecting" | "reconnecting" | "offline" | "refused";
/** One server in the app. */
export type Server = {
  /**
   * "" for home. Otherwise its public key, and the ids of its sessions begin with it. Never a part of it: any machine of
   * the group can add one that begins the same.
   */
  key: string;
  /** Its public key. Home has one as soon as it has answered. */
  id: string | undefined;
  name: string;
  state: ServerState;
  /** When the app was last connected to it, or home heard of it. */
  lastSeen: number | null;
  machine: Machine | undefined;
  /** Which of its addresses answered. Only while the app is connected to it. */
  address?: string;
};

export type FleetOptions = Omit<ClientOptions, "scope" | "requestFrame" | "nextTerminal" | "maxDelay"> & {
  /** Where another server is, and a pass for it. Throws NotLetIn when its user has not let this app in. */
  other?: (machine: string, again: boolean) => Promise<Endpoint>;
  otherCache?: (key: string) => Cache;
  /** It is not in the group any more. */
  dropped?: (machine: string) => void;
  /** It is on a phone, which hears only the names of the servers. */
  phone?: boolean;
  /** The servers of the last time. */
  known?: { get: () => KnownServer[]; set: (servers: KnownServer[]) => void };
  /** What the app calls this computer. Without it, home's own name. */
  homeName?: string;
  /** False when this computer only controls others. Home then holds the group, and is no server for the user. */
  homeRuns?: boolean;
};

/** After this long without a connection, a server is not only away for a moment. */
const AWAY = 60_000;
/** Somewhere else, a server can be away for hours. */
const MAX_DELAY = 15_000;

type Listener = () => void;
type Changed = { sessionId: string; rows: number[] };
type Other = {
  client: AdeClient;
  cache: Cache | undefined;
  known: KnownServer;
  everConnected: boolean;
  /** When it was lost. */
  lostAt: number | undefined;
  timer: ReturnType<typeof setTimeout> | undefined;
  /** Where the last pass came from. */
  address?: string | undefined;
};

class Listeners {
  #all = new Set<Listener>();
  #news = false;
  subscribe = (listener: Listener): (() => void) => {
    this.#all.add(listener);
    return () => void this.#all.delete(listener);
  };
  note = (): void => void (this.#news = true);
  tell(): void {
    if (!this.#news) return;
    this.#news = false;
    tell(this.#all);
  }
}

export class Fleet {
  /** The server of this computer. */
  readonly home: AdeClient;
  readonly requestFrame: () => void;

  #options: FleetOptions;
  /** In the place of a server that is not in the app any more. */
  #gone = new AdeClient({
    endpoint: () => Promise.reject(new Error("This server is not in the app any more")),
    requestFrame: () => {},
  });
  #others = new Map<string, Other>();
  #shared: Shared | undefined;
  /** A newer question makes older answers worthless. */
  #asking = 0;
  /** The server with the session that is on screen. */
  #active: AdeClient;
  #nextTerminal = 1;
  #started = false;
  #homeWasThere = false;
  #homeLostAt: number | undefined;
  #homeTimer: ReturnType<typeof setTimeout> | undefined;

  #sessions: Session[] = [];
  /** The side chats, by the session that each one is about. */
  #sides = new Map<string, Session>();
  /** The lists that it was made of. */
  #lists: Session[][] = [];
  #servers: Server[] = [];
  #self: Server | undefined;
  #homeRuns: boolean;
  #listeners = { sessions: new Listeners(), connected: new Listeners(), agents: new Listeners(), requests: new Listeners(), servers: new Listeners(), problems: new Listeners(), shared: new Listeners() };
  #newsListeners = new Set<Listener>();
  #runListeners = new Set<(server: string) => void>();
  #frameListeners = new Set<(changed: Changed) => void>();

  constructor(options: FleetOptions) {
    this.#options = options;
    this.#homeRuns = options.homeRuns ?? true;
    this.requestFrame = new FrameLoop(() => this.#frame(), options.frameHost).request;
    this.home = this.#active = this.#client(options);
    this.home.onShared(() => void this.loadServers());
    for (const known of options.known?.get() ?? []) this.#add(known);
    this.#look();
  }

  #client(options: ClientOptions): AdeClient {
    const client = new AdeClient({ ...options, requestFrame: this.requestFrame, nextTerminal: () => this.#nextTerminal++ });
    client.subscribeSessions(this.#listeners.sessions.note);
    client.subscribeConnected(() => {
      this.#listeners.connected.note();
      // A server that comes back may have another list.
      if (client.isConnected()) void client.loadAgents();
    });
    client.subscribeAgents(this.#listeners.agents.note);
    client.subscribeProblems(this.#listeners.problems.note);
    client.subscribeRequests(this.#listeners.requests.note);
    client.onSessionNews(() => {
      // Also while nothing is drawn.
      this.#merge();
      tell(this.#newsListeners);
    });
    client.onRuns(() => {
      tell(this.#runListeners, options.scope ?? "");
    });
    return client;
  }

  #add(known: KnownServer): void {
    const key = known.id;
    const { other, otherCache, dropped: ___, phone: ____, onSignedOut: _, cache: __, ...options } = this.#options;
    if (!other || this.#others.has(key)) return;
    const cache = otherCache?.(key);
    const endpoint = async (again: boolean) => {
      const found = await other(known.id, again);
      const mine = this.#others.get(key);
      if (mine && mine.address !== found.address) {
        mine.address = found.address;
        this.requestFrame();
      }
      return found;
    };
    const client = this.#client({ ...options, endpoint, scope: key, maxDelay: MAX_DELAY, ...(cache ? { cache } : {}) });
    this.#others.set(key, { client, cache, known, everConnected: false, lostAt: undefined, timer: undefined });
    if (this.#started) client.start();
  }

  /** It is not in the group any more, so this app keeps nothing of it. */
  #drop(key: string): void {
    const other = this.#others.get(key);
    if (!other) return;
    this.#others.delete(key);
    clearTimeout(other.timer);
    if (this.#active === other.client) this.#active = this.home;
    void other.client.forget().catch((error: unknown) => console.warn("forget", error)).then(() => other.cache?.remove?.());
    this.#options.dropped?.(key);
    this.#listeners.sessions.note();
  }

  // Life

  start(): void {
    this.#started = true;
    for (const client of this.#all()) client.start();
  }

  stop(): void {
    this.#started = false;
    clearTimeout(this.#homeTimer);
    for (const client of this.#all()) client.stop();
  }

  wake(): void {
    for (const client of this.#all()) client.wake();
  }

  restart(): void {
    this.#started = true;
    for (const client of this.#all()) client.restart();
  }

  async save(): Promise<void> {
    await Promise.all(this.#all().map((client) => client.save()));
  }

  async forget(): Promise<void> {
    this.#started = false;
    // An answer that is on its way must not bring the names back.
    this.#asking++;
    this.#shared = undefined;
    for (const key of [...this.#others.keys()]) this.#drop(key);
    this.#options.known?.set([]);
    await this.home.forget();
  }

  #all(): AdeClient[] {
    return [this.home, ...[...this.#others.values()].map(({ client }) => client)];
  }

  // The servers

  /** Those that run agents, and home first when it does. A new list after each change. */
  servers = (): Server[] => this.#servers;
  /** This computer, also when it only controls others. */
  self = (): Server => this.#self!;
  homeRuns = (): boolean => this.#homeRuns;
  /** The user changed what this computer does, and its server runs in the new role. */
  setHomeRuns(runs: boolean): void {
    if (this.#homeRuns === runs) return;
    this.#homeRuns = runs;
    this.home.startAgain();
    // At once: whoever draws after this must not find the servers of the other role.
    this.#merge();
    if (this.#look()) this.#listeners.servers.note();
    this.#listeners.sessions.note();
    this.requestFrame();
  }
  subscribeServers = this.#listeners.servers.subscribe;
  /** What home says about the group. Undefined until it has answered. */
  shared = (): Shared | undefined => this.#shared;
  subscribeShared = this.#listeners.shared.subscribe;

  /** The client of one server. A server that is gone gives undefined. */
  server(key: string): AdeClient | undefined {
    return key === "" ? this.home : this.#others.get(key)?.client;
  }
  /** What is wrong with a server, as it last said. Nothing when it has been away for a while, because nobody knows. */
  problems(key: string): Problem[] {
    const lostAt = key === "" ? this.#homeLostAt : this.#others.get(key)?.lostAt;
    const isKnown = lostAt === undefined || Date.now() - lostAt < AWAY;
    return isKnown ? this.server(key)?.problems() ?? [] : [];
  }
  /** The same, for something that goes to this server and to no other one. When it is gone, every request fails. */
  at(key: string): AdeClient {
    return this.server(key) ?? this.#gone;
  }
  /** The client of a session. */
  of(sessionId: string): AdeClient {
    return this.at(serverOf(sessionId));
  }
  /** Whether this server can be used in the app. */
  has = (key: string): boolean => (key === "" ? this.#homeRuns : this.#others.has(key));
  /** The same for a session: its server, and the user has not deleted it. */
  knows = (sessionId: string): boolean => this.has(serverOf(sessionId)) && !this.of(sessionId).isGone(sessionId);

  /** Asks home which servers there are. Without an answer, the last list stays. */
  async loadServers(): Promise<void> {
    if (!this.#options.other) return;
    const turn = ++this.#asking;
    let shared: Shared;
    try {
      shared = await (this.#options.phone ? this.home.group() : this.home.shared());
    } catch (error) {
      console.warn("servers", error);
      return;
    }
    if (turn !== this.#asking) return;
    this.#shared = shared;
    this.#listeners.shared.note();
    const others = shared.machines.filter(({ id, client }) => id !== shared.me && client !== true);
    const keys = new Set(others.map(({ id }) => id));
    for (const key of this.#others.keys()) if (!keys.has(key)) this.#drop(key);
    for (const { id, name, lastSeen } of others) {
      const other = this.#others.get(id);
      if (other) other.known = { ...other.known, name, lastSeen: Math.max(lastSeen ?? 0, other.known.lastSeen ?? 0) || null };
      else this.#add({ id, name, lastSeen });
    }
    this.#remember();
    this.requestFrame();
  }

  #remember(): void {
    this.#options.known?.set([...this.#others.values()].map(({ known }) => known));
  }

  /** It is on this computer, so it is never far away: it starts, or starts again. */
  #homeState(): ServerState {
    if (this.home.connected) {
      this.#homeWasThere = true;
      this.#homeLostAt = undefined;
    } else if (this.#homeWasThere && this.#homeLostAt === undefined) {
      this.#homeLostAt = Date.now();
      clearTimeout(this.#homeTimer);
      this.#homeTimer = setTimeout(() => {
        this.#listeners.problems.note();
        this.requestFrame();
      }, AWAY + 10);
    }
    return this.home.connected ? "ready" : this.#homeWasThere || this.home.failed > 0 ? "reconnecting" : "connecting";
  }

  /** What is shown of each server. True when something is different. */
  #look(): boolean {
    const machines = new Map(this.#shared?.machines.map((machine) => [machine.id, machine]));
    const own = this.#shared && machines.get(this.#shared.me);
    const home: Server = { key: "", id: this.#shared?.me, name: this.#options.homeName ?? own?.name ?? "", state: this.#homeState(), lastSeen: null, machine: own };
    const servers = this.#homeRuns ? [home] : [];
    for (const [key, other] of this.#others) {
      const { client, known } = other;
      if (client.connected) {
        other.everConnected = true;
        other.lostAt = undefined;
      } else if (other.everConnected && other.lostAt === undefined) {
        other.lostAt = Date.now();
        other.known = { ...known, lastSeen: other.lostAt };
        this.#remember();
        clearTimeout(other.timer);
        other.timer = setTimeout(this.requestFrame, AWAY + 10);
      }
      const justLost = other.lostAt !== undefined && Date.now() - other.lostAt < AWAY;
      servers.push({ key, id: known.id, name: known.name, state: stateOf(client, other.everConnected, !justLost), lastSeen: other.known.lastSeen, machine: machines.get(known.id), ...(client.connected && other.address !== undefined ? { address: other.address } : {}) });
    }
    const same = JSON.stringify([home, servers]) === JSON.stringify([this.#self, this.#servers]);
    if (same) return false;
    this.#self = home;
    this.#servers = servers;
    return true;
  }

  // Everything together

  /** Without the side chats, which belong to another session and are in no list. */
  sessions = (): Session[] => this.#sessions;
  side = (sessionId: string): Session | undefined => this.#sides.get(sessionId);
  /** One session, also a side chat. */
  session = (sessionId: string | undefined): Session | undefined =>
    this.#sessions.find(({ id }) => id === sessionId) ?? [...this.#sides.values()].find(({ id }) => id === sessionId);
  subscribeSessions = this.#listeners.sessions.subscribe;
  onSessionNews = (listener: Listener): (() => void) => {
    this.#newsListeners.add(listener);
    return () => void this.#newsListeners.delete(listener);
  };
  /** With the key of the server whose list may have changed. */
  onRuns = (listener: (server: string) => void): (() => void) => {
    this.#runListeners.add(listener);
    return () => void this.#runListeners.delete(listener);
  };
  onFrame = (listener: (changed: Changed) => void): (() => void) => {
    this.#frameListeners.add(listener);
    return () => void this.#frameListeners.delete(listener);
  };
  subscribeConnected = this.#listeners.connected.subscribe;
  subscribeAgents = this.#listeners.agents.subscribe;
  subscribeProblems = this.#listeners.problems.subscribe;
  subscribeRequests = this.#listeners.requests.subscribe;

  #merge(): void {
    const lists = this.#all().filter((client) => this.#homeRuns || client !== this.home).map((client) => client.sessions());
    if (lists.length === this.#lists.length && lists.every((list, i) => list === this.#lists[i])) return;
    this.#lists = lists;
    // With one server, its own list, which changes only when something in it does.
    const all = lists.length === 1 ? lists[0]! : lists.flat();
    const sides = all.filter(({ side, asker }) => side && asker);
    this.#sides = new Map(sides.map((session) => [session.asker!, session]));
    this.#sessions = sides.length === 0 ? all : all.filter((session) => !sides.includes(session));
  }

  /** One update of the screen for all servers. */
  #frame(): void {
    const all = this.#all();
    for (const client of all) client.advance();
    if (this.#options.visible && !this.#options.visible()) return;
    const batch = this.#options.batch ?? ((update) => update());
    batch(() => {
      let changed: Changed = { sessionId: "", rows: [] };
      for (const client of all) {
        const drawn = client.draw();
        if (client === this.#active) changed = drawn;
      }
      this.#merge();
      if (this.#look()) this.#listeners.servers.note();
      for (const listeners of Object.values(this.#listeners)) listeners.tell();
      tell(this.#frameListeners, changed);
    });
  }

  // For the speed test

  get connected(): boolean {
    return this.home.connected;
  }
  get reconnects(): number {
    return this.#all().reduce((sum, client) => sum + client.reconnects, 0);
  }
  get ledger(): { gaps: number; duplicates: number } {
    const all = this.#all().map((client) => client.ledger);
    return { gaps: all.reduce((sum, { gaps }) => sum + gaps, 0), duplicates: all.reduce((sum, { duplicates }) => sum + duplicates, 0) };
  }
  resetCounters(): void {
    for (const client of this.#all()) client.resetCounters();
  }
  lastSeqs(): Record<string, number> {
    return Object.assign({}, ...this.#all().map((client) => client.lastSeqs())) as Record<string, number>;
  }

  // One session. Each of these is explained in AdeClient.

  open(sessionId: string): SessionView {
    const client = this.of(sessionId);
    if (client !== this.#active) this.#active.leave();
    this.#active = client;
    return client.open(sessionId);
  }

  follow = (sessionId: string): SessionView => this.of(sessionId).follow(sessionId);
  hold = (sessionId: string): (() => void) => this.of(sessionId).hold(sessionId);

  /** Whether the server of this session is there. Without one, home. */
  isConnected = (sessionId = ""): boolean => this.of(sessionId).isConnected();
  link = (sessionId = ""): Link => this.of(sessionId).link();
  canAnswer = (id: string): boolean => this.of(id).canAnswer(id);
  agents = (sessionId = ""): Agent[] | undefined => this.of(sessionId).agents();
  isSending = (id: string): boolean => this.of(id).isSending(id);
  problem = (id: string): string => this.of(id).problem(id);
  picked = (id: string, rowId: string): string | undefined => this.of(id).picked(id, rowId);
  card = (id: string): CardRow | undefined => this.of(id).card(id);
  ask = (id: string): AskRow | undefined => this.of(id).ask(id);
  question = (id: string): QuestionRow | undefined => this.of(id).question(id);
  askCount = (id: string): number => this.of(id).askCount(id);
  turnEnded = (id: string): boolean => this.of(id).turnEnded(id);
  waiting = (id: string): WaitingList => this.of(id).waiting(id);
  plan = (id: string): PlanEntry[] | null => this.of(id).plan(id);

  prompt = (id: string, text: string, options?: PromptOptions): Promise<PromptResult> => this.of(id).prompt(id, text, options);
  removeWaiting = (id: string, message: string): boolean => this.of(id).removeWaiting(id, message);
  sendWaitingNow = (id: string, message: string): boolean => this.of(id).sendWaitingNow(id, message);
  resumeWaiting = (id: string): boolean => this.of(id).resumeWaiting(id);
  takeWaiting = (id: string, message: string): Promise<Waiting | undefined> => this.of(id).takeWaiting(id, message);
  answer = (id: string, rowId: string, optionId: string): boolean => this.of(id).answer(id, rowId, optionId);
  reply = (id: string, rowId: string, result: "answered" | "declined", content?: Content): boolean => this.of(id).reply(id, rowId, result, content);
  answerSecret = (id: string, rowId: string, answer: SecretAnswer): Promise<PromptResult> => this.of(id).answerSecret(id, rowId, answer);
  answerCommand = (id: string, rowId: string, answer: CommandAnswer, changes: number | null): Promise<PromptResult> => this.of(id).answerCommand(id, rowId, answer, changes);
  answerProposal = (id: string, rowId: string, state: "sent" | "declined", url?: string | null): Promise<PromptResult> => this.of(id).answerProposal(id, rowId, state, url);
  pushable = (id: string): Promise<Push> => this.of(id).pushable(id);
  pushBranch = (id: string, seen: SeenPush): Promise<void> => this.of(id).pushBranch(id, seen);
  addItem = (id: string, item: CodeRef): Promise<unknown> => this.of(id).addItem(id, item);
  bringIn = (id: string, rowId: string): Promise<number> => this.of(id).bringIn(id, rowId);
  askAgain = (id: string): Promise<unknown> => this.of(id).askAgain(id);
  askSide = (id: string, text: string): Promise<PromptResult> => this.of(id).askSide(id, text);
  endSide = (id: string): Promise<PromptResult> => this.of(id).endSide(id);
  settle = (id: string, settled: boolean): Promise<void> => this.of(id).settle(id, settled);
  snooze = (id: string, until: number | null): Promise<string> => this.of(id).snooze(id, until);
  stopTurn = (id: string): boolean => this.of(id).stopTurn(id);
  retry = (id: string): boolean => this.of(id).retry(id);
  afterLimit = (id: string, then: AfterLimit): boolean => this.of(id).afterLimit(id, then);

  options = (id: string): AgentOption[] | undefined => this.of(id).options.get(id);
  loadOptions = (id: string): Promise<void> => this.of(id).options.load(id);
  setOption = (id: string, optionId: string, value: string): boolean => this.of(id).setOption(id, optionId, value);
  commands = (id: string): AgentCommand[] | undefined => this.of(id).commands.get(id);
  names = (id: string): Names | undefined => this.of(id).names.get(id);
  loadNames = (id: string): Promise<void> => this.of(id).names.load(id);
  loadCommands = (id: string): Promise<void> => this.of(id).commands.load(id);

  need = (view: SessionView, start: number, end: number, runs?: Runs): void => this.of(view.id).need(view, start, end, runs);
  output = (id: string, rowId: string): Promise<string> => this.of(id).output(id, rowId);
  fullText = (id: string, rowId: string): ReturnType<AdeClient["fullText"]> => this.of(id).fullText(id, rowId);
  files = (id: string, path?: string, signal?: AbortSignal): Promise<Folder> => this.of(id).files(id, path, signal);
  file = (id: string, path: string, signal?: AbortSignal): Promise<FileContent> => this.of(id).file(id, path, signal);
  find = (id: string, query: string, signal?: AbortSignal): Promise<FoundFiles> => this.of(id).find(id, query, signal);
  result = (id: string): Promise<SessionResult> => this.of(id).result(id);
  keep = (id: string): Promise<{ id: string; why: string }[]> => this.of(id).keep(id);
  wayBack = (id: string, row: number): Promise<WayBack> => this.of(id).wayBack(id, row);
  goBack = (id: string, row: { index: number; id: string }, last: string, now: string | null): Promise<void> => this.of(id).goBack(id, row, last, now);
  written = (id: string, before?: number): Promise<AllWritten> => this.of(id).written(id, before);
  searchText = (id: string, text: string, signal?: AbortSignal): Promise<Finds> => this.of(id).searchText(id, text, signal);
  changes = (id: string): Promise<Changes> => this.of(id).changes(id);
  images = (id: string): Promise<PlacedImage[]> => this.of(id).images(id);
  /** Images are kept by server, like everything else. */
  image = (id: string, image: Image, signal?: AbortSignal): Promise<Blob> => this.of(id).image(image, signal);
}

/** `longAgo`: it was lost some time ago, or it was never there. */
function stateOf(client: AdeClient, everConnected: boolean, longAgo: boolean): ServerState {
  if (client.connected) return "ready";
  if (client.refused) return "refused";
  if (!everConnected) return client.failed > 0 ? "offline" : "connecting";
  return longAgo ? "offline" : "reconnecting";
}
