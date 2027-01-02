import { createHash } from "node:crypto";
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { WebSocketServer, type WebSocket } from "ws";
import type { PhoneDoor } from "./fake-phone-door.ts";
import type { AdeEvent, Agent, AgentCommand, AgentOption, Changes, ClientMessage, CopiesSpace, FolderInfo, FoundSecrets, FoundSetup, Image, NamedAgent, NamedServer, NewChosen, NewSession, NewVariable, PlanEntry, Problem, Project, Row, SecretAnswer, ServerMessage, SavedSetup, Session, Shared, TerminalRun, Turn, Use, Variable, Waiting } from "../src/protocol.ts";

type NewEvent = AdeEvent extends infer E ? (E extends unknown ? Omit<E, "seq" | "ts"> : never) : never;

/** The contracts from docs/speed-test.md, docs/real-agent.md, docs/phone.md, docs/sessions.md, docs/chat.md and docs/variables.md, kept in memory, with ways to misbehave. */
export class FakeServer {
  readonly token = "test-token";
  url = "";
  resetAfter = 2_000;
  /** Changes what a client gets. Return [] to lose the events. */
  tamper: (events: AdeEvent[]) => AdeEvent[] = (events) => events;
  /** Runs before rows are answered, after they were read. */
  beforeRows: () => Promise<void> = async () => {};
  /** Refuses the next messages of this type, as when the agent is still working. */
  refuse: ClientMessage["type"] | undefined;
  /** Loses messages of this type without a word. */
  lose: ClientMessage["type"] | undefined;
  status: Session["status"] = "running";
  agents: Agent[] = [{ id: "claude", name: "Claude" }];
  /** Changes what the list says about a session. */
  readonly about = new Map<string, Partial<Session>>();
  readonly changes = new Map<string, Changes>();
  /** The choices of every agent and session. */
  options: AgentOption[] = [];
  /** The commands of every agent. */
  commands: AgentCommand[] = [];
  /** The files in the folder of every session, the one that changed last first. */
  files: string[] = [];
  /** Whom its agents can give work to. Nothing while it is too old for that. */
  names: { agents: NamedAgent[]; servers: NamedServer[] } | undefined;
  /** The agents of the other servers. */
  there = new Map<string, NamedAgent[]>();
  /** Folders that exist. */
  readonly folders = new Map<string, FolderInfo>([["/work", { git: false, branch: null, dirty: false, project: "work" }]]);
  /** What is wrong with it. An older server says nothing about that. */
  problems: Problem[] | undefined;
  /** The separate copies, all together. */
  space: CopiesSpace = { count: 0, bytes: 0 };
  readonly created: (NewSession | NewChosen)[] = [];
  setups: SavedSetup[] = [];
  /** What this server says about every setup. */
  foundSetup: FoundSetup = { folder: null, agent: null, apps: null, appNames: null, missing: [] };
  /** Files of images, by id. */
  readonly images = new Map<string, { image: Image; data: Buffer }>();
  readonly turns = new Map<string, Turn[]>();
  readonly plans = new Map<string, PlanEntry[]>();
  /** Sessions whose agent works, so that a message waits. */
  readonly busy = new Set<string>();
  /** Full texts by row, for approvals that are too long for one event. */
  readonly texts = new Map<string, string>();
  readonly requests: string[] = [];
  readonly received: ClientMessage[] = [];
  variables: Variable[] = [];
  projects: Project[] = [];
  broken: string[] = [];
  uses: Use[] = [];
  /** Commands from a terminal that wait, and what the user answered. */
  runs: TerminalRun[] = [];
  allowed: TerminalRun[] = [];
  readonly runAnswers: [id: string, answer: string][] = [];
  /** What came in from a message that held a key. */
  readonly found: FoundSecrets[] = [];
  /** The values that came in, by the name of the variable or the id of the row. The real server never gives them back. */
  readonly values = new Map<string, string>();
  /** What a command prints, and how often a value was taken out of it. */
  command = { output: "", hidden: 0, exitCode: 0, ms: 4_100 };
  /** The group of this computer. Without one, this is an older server that knows nothing of groups. */
  shared: Shared | undefined;
  /** Where phones connect, if there is such a place. */
  phones: PhoneDoor | undefined;

  #waiting = new Map<string, { paused: boolean; messages: Waiting[] }>();
  #events = new Map<string, AdeEvent[]>();
  #sockets = new Map<WebSocket, Set<string>>();
  #http: Server;
  #ws: WebSocketServer;

  constructor() {
    this.#http = createServer(async (req, res) => {
      const url = new URL(req.url!, "http://127.0.0.1");
      // For the real app, which is a page with another origin.
      for (const name of ["origin", "headers"]) res.setHeader(`access-control-allow-${name}`, name === "origin" ? "*" : "authorization, content-type");
      if (req.method === "OPTIONS") return void res.writeHead(204).end();
      this.requests.push(url.pathname + url.search);
      if (req.headers.authorization !== `Bearer ${this.token}`) return void res.writeHead(401).end();
      if (url.pathname.startsWith("/phones")) {
        const [status, body] = this.phones?.manage(req.method!, url.pathname) ?? (url.pathname === "/phones" ? [200, { address: null, port: null, phones: [] }] : [409, { error: "Phones are off" }]);
        return void res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
      }
      // Not for a phone.
      if (url.pathname === "/shared") return void res.writeHead(this.shared ? 200 : 404, { "content-type": "application/json" }).end(JSON.stringify(this.shared ?? {}));
      if (url.pathname === "/runs") return void res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ runs: this.runs, allowed: this.allowed }));
      if (/^\/(variables|runs)/.test(url.pathname) || /^\/sessions\/[^/]+\/(secrets|commands|proposals)\//.test(url.pathname)) {
        const body = Buffer.concat(await req.toArray()).toString();
        const [status, answer] = req.method === "GET" ? [200, { variables: this.variables, projects: this.projects, broken: this.broken, uses: this.uses, programs: "/data/ade/bin" }] : this.#change(url.pathname, body === "" ? {} : JSON.parse(body));
        return void res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(answer));
      }
      await this.handle(req, res, url);
    });
    this.#ws = new WebSocketServer({ server: this.#http, path: "/ws" });
    this.#ws.on("connection", (socket) => this.accept(socket));
  }

  #change(path: string, body: any): [number, object] {
    const [, place, id, kind, rowId] = path.split("/");
    if (place === "runs" && kind === "forget") {
      this.allowed = this.allowed.filter((run) => run.id !== id);
      this.tellRuns(this.runs);
      return [200, { ok: true }];
    }
    if (place === "runs") {
      if (!this.runs.some((run) => run.id === id)) return [409, { error: "This is not open any more" }];
      this.runAnswers.push([id!, body.answer]);
      this.tellRuns(this.runs.filter((run) => run.id !== id));
      return [200, { ok: true }];
    }
    if (path === "/variables/found") {
      const found = body as FoundSecrets;
      const names = found.secrets.filter(({ name, value }) => this.variables.some((v) => v.name === name) && this.values.get(name) !== value).map(({ name }) => name);
      if (names.length > 0) return [409, { error: `${names.join(", ")} exists already, with another value`, names }];
      this.found.push(found);
      for (const one of found.secrets) this.#store(this.variables.find((v) => v.name === one.name), { ...one, kind: "secret", project: found.allProjects ? null : (this.projects[0]?.key ?? null), environment: found.environment });
      this.send({ type: "variables" });
      return [200, { ok: true }];
    }
    if (place === "variables" && id === undefined) {
      const { variables, replace } = body as { variables: NewVariable[]; replace: boolean };
      const same = ({ name, project, environment }: NewVariable) => this.variables.find((v) => v.name === name && (v.project?.key ?? null) === project && v.environment === environment);
      const names = variables.filter(same).map(({ name }) => name);
      if (names.length > 0 && !replace) return [409, { error: "They exist already", names }];
      for (const one of variables) this.#store(same(one), one);
    } else if (place === "variables") {
      const variable = this.variables.find((v) => v.id === id);
      if (!variable) return [404, { error: "This variable is not there any more" }];
      if (kind === "remove") this.variables = this.variables.filter((v) => v !== variable);
      else if (kind === "accept") this.variables = this.variables.map((v) => (v === variable ? { ...v, unseen: false } : v));
      else if (variable.kind === "secret" && body.kind === "plain") return [400, { error: "A secret can't become plain" }];
      else this.#store(variable, { name: variable.name, kind: variable.kind, value: variable.value ?? "", ...body });
    } else {
      const row = this.rows(id!).find((r) => r.id === rowId);
      if (row?.type === "proposal" && row.state === "waiting") {
        this.add(id!, { kind: "proposal_end", rowId: row.id, state: body.state, url: body.url });
        return [200, { ok: true }];
      }
      if (row?.type === "proposal") return [409, { error: "This is not open any more" }];
      if (row?.type !== "secret" && row?.type !== "command") return [404, { error: "This is not there any more" }];
      if (row.state !== "waiting") return [409, { error: "This is not open any more" }];
      const changes = this.about.get(id!)?.changes ?? null;
      if (row.type === "command" && body.answer !== "no" && body.changes !== (changes?.rev ?? null)) {
        this.tell(id!, { changes });
        return [400, { error: "Files have changed since this was shown. Look at them, and then answer again" }];
      }
      if (row.type === "secret") {
        const answer = body as SecretAnswer;
        if (answer.result !== "declined") this.values.set(row.id, answer.value);
        this.add(id!, { kind: "secret_end", rowId: row.id, state: answer.result, savedFor: answer.result === "saved" ? { allProjects: answer.allProjects, environment: answer.environment } : null });
        if (answer.result === "saved") this.#store(undefined, { name: row.name, kind: "secret", value: answer.value, project: answer.allProjects ? null : (this.projects[0]?.key ?? null), environment: answer.environment });
      } else if (body.answer === "no") this.add(id!, { kind: "command_end", rowId: row.id, state: "refused", exitCode: null, ms: null, hidden: 0 });
      else {
        const { output, ...end } = this.command;
        this.texts.set(row.id, output);
        this.add(id!, { kind: "command_start", rowId: row.id }, { kind: "command_end", rowId: row.id, state: "done", ...end });
      }
    }
    this.send({ type: "variables" });
    return [200, { ok: true }];
  }

  tellRuns(runs: TerminalRun[]): void {
    this.runs = runs;
    this.send({ type: "runs" });
  }

  #store(old: Variable | undefined, { name, kind, value, project, environment }: Pick<NewVariable, "name" | "kind" | "value"> & Partial<NewVariable>): void {
    const at = Date.now();
    this.values.set(name, value);
    const variable: Variable = {
      id: old?.id ?? `v${this.values.size}-${this.variables.length}`, name, kind, value: kind === "plain" ? value : null,
      project: old ? old.project : (this.projects.find(({ key }) => key === project) ?? null), environment: old ? old.environment : (environment ?? null),
      createdAt: old?.createdAt ?? at, updatedAt: at, usedAt: null, unseen: false,
    };
    this.broken = this.broken.filter((id) => id !== variable.id);
    this.variables = old ? this.variables.map((v) => (v === old ? variable : v)) : [...this.variables, variable];
  }

  /** Answers what the desktop and a phone may both ask, and making a session. */
  async handle(req: IncomingMessage, res: ServerResponse, url: URL): Promise<void> {
    const json = (status: number, body: unknown) => void res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
    if (url.pathname === "/agents") return json(200, { agents: this.agents });
    if (url.pathname === "/setups" && req.method === "GET") return json(200, { setups: this.setups });
    if (url.pathname === "/setups/check") return json(200, this.foundSetup);
    const again = /^\/sessions\/([^/]+)\/ask-again$/.exec(url.pathname)?.[1];
    if (again) {
      this.tell(again, { permission: "ask" });
      return json(200, { ok: true });
    }
    if ((url.pathname === "/sessions" || url.pathname === "/sessions/setup") && req.method === "POST") {
      const wanted = JSON.parse(Buffer.concat(await req.toArray()).toString()) as NewSession | NewChosen;
      const { folder, text } = wanted;
      if (!this.folders.has(folder)) return json(400, { error: "This folder does not exist" });
      this.created.push(wanted);
      const id = `new${this.#events.size}`;
      if ("permission" in wanted) this.about.set(id, { setup: wanted.setup, permission: wanted.permission, apps: wanted.apps });
      this.add(id, { kind: "user", rowId: "u1", text, ...this.#imagesOf(wanted.images) });
      return json(200, { session: this.session(id) });
    }
    if (url.pathname === "/copies/space") return json(200, this.space);
    if (url.pathname === "/projects") return json(200, { projects: [...this.folders].map(([path, { project }]) => ({ path, name: project })) });
    if (url.pathname === "/folder") {
      const info = this.folders.get(url.searchParams.get("path") ?? "");
      return info ? json(200, info) : json(400, { error: "This folder does not exist" });
    }
    if (/^\/(sessions|agents)\/[^/]+\/options$/.test(url.pathname)) return json(200, { options: this.options });
    if (/^\/sessions\/[^/]+\/commands$/.test(url.pathname)) return json(200, { commands: this.commands });
    if (/^\/sessions\/[^/]+\/helpers$/.test(url.pathname) && this.names) {
      const agents = this.there.get(url.searchParams.get("server") ?? "");
      if (!url.searchParams.has("server")) return json(200, this.names);
      return agents ? json(200, { agents }) : json(400, { error: "mac-mini does not answer" });
    }
    if (/^\/sessions\/[^/]+\/find$/.test(url.pathname)) return json(200, { paths: this.files.filter((path) => path.includes(url.searchParams.get("q") ?? "")), more: false });
    const brings = /^\/sessions\/([^/]+)\/bring-in$/.exec(url.pathname)?.[1];
    if (brings && req.method === "POST") {
      const { rowId } = JSON.parse(Buffer.concat(await req.toArray()).toString()) as { rowId: string };
      const row = this.rows(brings).find(({ id }) => id === rowId);
      if (row?.type !== "command" || !row.helper?.work || row.helper.work.brought) return json(409, { error: "There is nothing to bring in" });
      this.add(brings, { kind: "helper", rowId, helper: { ...row.helper, work: { ...row.helper.work, brought: true } } });
      return json(200, { files: row.helper.work.files });
    }
    const snooze = /^\/sessions\/([^/]+)\/snooze$/.exec(url.pathname)?.[1];
    if (snooze && req.method === "POST") {
      const { until } = JSON.parse(Buffer.concat(await req.toArray()).toString()) as { until: number | null };
      this.tell(snooze, { snoozed: until === null ? null : { until, since: Date.now() } });
      return json(200, { session: this.session(snooze) });
    }
    const settle = /^\/sessions\/([^/]+)\/settle$/.exec(url.pathname)?.[1];
    if (settle && req.method === "POST") {
      const { settled } = JSON.parse(Buffer.concat(await req.toArray()).toString()) as { settled: boolean };
      if (this.session(settle).status !== "done") return json(409, { error: "Only a finished session can be settled" });
      this.tell(settle, { settled });
      return json(200, { session: this.session(settle) });
    }
    if (url.pathname === "/images" && req.method === "POST") {
      const image = this.keep(url.searchParams.get("name") ?? "", Buffer.concat(await req.toArray()));
      return image ? json(200, { image }) : json(400, { error: "This is not a PNG, JPEG, GIF or WebP image" });
    }
    const wanted = this.images.get(/^\/images\/(\w+)$/.exec(url.pathname)?.[1] ?? "");
    if (wanted) return void res.writeHead(200, { "content-type": wanted.image.type, "cache-control": "private, max-age=31536000, immutable" }).end(wanted.data);
    const turns = /^\/sessions\/([^/]+)\/turns$/.exec(url.pathname)?.[1];
    if (turns) return json(200, { turns: this.turns.get(turns) ?? [] });
    const shown = /^\/sessions\/([^/]+)\/images$/.exec(url.pathname)?.[1];
    if (shown) return json(200, { images: this.rows(shown).flatMap((row) => ("images" in row ? (row.images ?? []) : []).map((image) => ({ row: row.index, image }))) });
    const changed = /^\/sessions\/([^/]+)\/changes$/.exec(url.pathname)?.[1];
    if (changed) return json(200, this.changes.get(changed) ?? { git: false });
    const output = /^\/sessions\/[^/]+\/rows\/([^/]+)\/output$/.exec(url.pathname);
    if (output && this.texts.has(output[1]!)) return void res.writeHead(200).end(this.texts.get(output[1]!));
    const match = /^\/sessions\/([^/]+)\/rows$/.exec(url.pathname);
    if (!match) return void res.writeHead(404).end();
    const id = match[1]!;
    const all = this.rows(id);
    const limit = Math.min(200, Number(url.searchParams.get("limit") ?? 100));
    const start = url.searchParams.has("start") ? Number(url.searchParams.get("start")) : Math.max(0, all.length - limit);
    const body = JSON.stringify({ session: this.session(id), rows: all.slice(start, start + limit), seq: this.lastSeq(id), plan: this.plans.get(id) ?? null, open: all.filter((row) => (row.type === "secret" || row.type === "command" || row.type === "proposal") && row.state === "waiting") });
    await this.beforeRows();
    res.writeHead(200, { "content-type": "application/json" }).end(body);
  }

  /** With `known`, the cookie was right, so `hello` has no token. */
  accept(socket: WebSocket, known = false, allowed?: ReadonlySet<ClientMessage["type"]>): void {
    socket.on("error", () => {});
    socket.on("message", (data) => {
      const message = JSON.parse(String(data)) as ClientMessage;
      if (!allowed || allowed.has(message.type)) return this.#message(socket, message, known);
      this.received.push(message);
      socket.send(JSON.stringify({ type: "error", message: "A phone can't do this" } satisfies ServerMessage));
    });
    socket.on("close", () => this.#sockets.delete(socket));
  }

  async start(): Promise<this> {
    await new Promise<void>((resolve) => this.#http.listen(0, "127.0.0.1", resolve));
    this.url = `http://127.0.0.1:${(this.#http.address() as AddressInfo).port}`;
    return this;
  }

  async stop(): Promise<void> {
    this.drop();
    this.#ws.close();
    this.#http.closeAllConnections();
    await new Promise((resolve) => this.#http.close(resolve));
  }

  /** Cut every socket without a closing handshake. */
  drop(): void {
    for (const socket of this.#sockets.keys()) socket.terminate();
    this.#sockets.clear();
  }

  close(code: number): void {
    for (const socket of this.#sockets.keys()) socket.close(code);
  }

  get connections(): number {
    return this.#sockets.size;
  }

  add(sessionId: string, ...events: NewEvent[]): void {
    const list = this.#events.get(sessionId) ?? [];
    this.#events.set(sessionId, list);
    const added = events.map((event, i) => ({ ...event, seq: list.length + i + 1, ts: event.kind === "tool_start" && event.compaction ? Date.now() : 0 }) as AdeEvent);
    list.push(...added);
    for (const [socket, subscribed] of this.#sockets) if (subscribed.has(sessionId)) this.#sendEvents(socket, sessionId, added);
  }

  /** Keeps a PNG, and reads its size from its header. */
  keep(name: string, data: Buffer): Image | undefined {
    if (data.readUInt32BE(0) !== 0x89504e47) return undefined;
    const image: Image = { id: createHash("sha256").update(data).digest("hex"), type: "image/png", width: data.readUInt32BE(16), height: data.readUInt32BE(20), bytes: data.length, name };
    this.images.set(image.id, { image, data });
    return image;
  }

  #imagesOf(ids: string[] | undefined): { images?: Image[] } {
    return ids?.length ? { images: ids.map((id) => this.images.get(id)!.image) } : {};
  }

  /** A turn starts or ends. */
  turn(sessionId: string, turn: Turn): void {
    this.turns.set(sessionId, [...(this.turns.get(sessionId) ?? []).filter(({ start }) => start !== turn.start), turn]);
    this.send({ type: "turn", sessionId, turn });
  }

  waiting = (id: string) => this.#waiting.get(id) ?? { paused: false, messages: [] };
  /** Changes what waits, and tells everybody. */
  wait(sessionId: string, messages: Waiting[], paused = false): void {
    this.#waiting.set(sessionId, { paused, messages });
    this.send({ type: "waiting", sessionId, paused, messages });
  }
  /** The agent gets one of them. */
  deliver(sessionId: string, id: string): void {
    const { messages } = this.waiting(sessionId);
    const { text, images, files } = messages.find((m) => m.id === id)!;
    this.add(sessionId, { kind: "user", rowId: `u${this.lastSeq(sessionId) + 1}`, text, ...(images.length > 0 ? { images } : {}), ...(files ? { files } : {}) });
    this.wait(sessionId, messages.filter((m) => m.id !== id));
  }

  /** Forget a session, as if the server's data was replaced. */
  replace(sessionId: string, ...events: NewEvent[]): void {
    this.#events.set(sessionId, []);
    this.add(sessionId, ...events);
  }

  /** The user deletes sessions. */
  remove(...sessionIds: string[]): void {
    for (const id of sessionIds) this.#events.delete(id);
    this.send({ type: "gone", sessionIds });
  }

  /** Changes what the list says about a session, and sends it. */
  tell(id: string, part: Partial<Session>): void {
    this.about.set(id, { ...this.about.get(id), ...part });
    this.send({ type: "session", session: this.session(id) });
  }

  send(message: ServerMessage): void {
    for (const socket of this.#sockets.keys()) socket.send(JSON.stringify(message));
  }

  print(termId: number, text: string): void {
    const id = Buffer.alloc(4);
    id.writeUInt32LE(termId);
    for (const socket of this.#sockets.keys()) socket.send(Buffer.concat([id, Buffer.from(text)]));
  }

  lastSeq(id: string): number {
    return this.#events.get(id)?.length ?? 0;
  }

  /** Rows made in the plainest way, to compare the client with. */
  rows(id: string): Row[] {
    const rows: Row[] = [];
    const find = (rowId: string) => rows.find((r) => r.id === rowId)!;
    for (const e of this.#events.get(id) ?? []) {
      if (e.kind === "status") continue;
      const base = { id: e.rowId, index: rows.length, firstSeq: e.seq, lastSeq: e.seq, ts: e.ts };
      if (e.kind === "user") rows.push({ ...base, type: "user", text: e.text, ...(e.images ? { images: e.images } : {}), ...(e.files ? { files: e.files } : {}), ...(e.named ? { named: e.named } : {}), ...(e.from ? { from: e.from } : {}), ...(e.outside ? { outside: e.outside } : {}) });
      else if (e.kind === "plan" && !find(e.rowId)) rows.push({ ...base, type: "plan", entries: e.entries });
      else if (e.kind === "image" && !find(e.rowId)) rows.push({ ...base, type: "images", images: [e.image] });
      else if (e.kind === "page") rows.push({ ...base, type: "page", title: e.title, height: e.height });
      else if (e.kind === "text_start") rows.push({ ...base, type: "text", text: "", done: false });
      else if (e.kind === "tool_start")
        rows.push({ ...base, type: "tool", verb: e.verb, target: e.target, state: "running", result: "", preview: "", outputBytes: 0, ...(e.app ? { app: e.app } : {}), ...(e.compaction ? { compaction: e.compaction } : {}), ...(e.thought ? { thought: true } : {}) });
      else if (e.kind === "ask")
        rows.push({ ...base, type: "ask", title: e.title, detail: e.detail, detailBytes: e.detailBytes, options: e.options, state: "open", answer: null, ...(e.tool === undefined ? {} : { tool: e.tool }) });
      else if (e.kind === "question") rows.push({ ...base, type: "question", message: e.message, fields: e.fields, state: "open", content: null });
      else if (e.kind === "secret") rows.push({ ...base, type: "secret", name: e.name, reason: e.reason, usedFor: e.usedFor, environment: e.environment, project: e.project, state: "waiting", savedFor: null });
      else if (e.kind === "command") rows.push({ ...base, type: "command", command: e.command, names: e.names, environment: e.environment, folder: e.folder, state: e.state, exitCode: null, ms: null, hidden: 0, ...(({ write, server, code, again }) => ({ write, server, code, again }))(e), ...(e.helper ? { helper: e.helper } : {}) });
      else if (e.kind === "proposal") rows.push({ ...base, type: "proposal", what: e.what, title: e.title, text: e.text, to: e.to, commentId: e.commentId, item: e.item, state: "waiting", url: null });
      else if (e.kind === "notice") rows.push({ ...base, type: "notice", level: e.level, text: e.text, ...(e.action ? { action: e.action } : {}) });
      else {
        const row = find(e.rowId);
        row.lastSeq = e.seq;
        if (e.kind === "text_delta" && row.type === "text") row.text += e.text;
        if (e.kind === "text_end" && row.type === "text") row.done = true;
        if (e.kind === "helper" && row.type === "command") row.helper = e.helper;
        if (e.kind === "tool_update" && row.type === "tool") Object.assign(row, { verb: e.verb, target: e.target, ...(e.app ? { app: e.app } : {}) });
        if (e.kind === "ask_end" && row.type === "ask") Object.assign(row, { state: e.answer === null ? "cancelled" : "answered", answer: e.answer });
        if (e.kind === "question_end" && row.type === "question") Object.assign(row, { state: e.result, content: e.content });
        if (e.kind === "secret_end" && row.type === "secret") Object.assign(row, { state: e.state, savedFor: e.savedFor });
        if (e.kind === "proposal_end" && row.type === "proposal") Object.assign(row, { state: e.state, url: e.url });
        if (e.kind === "command_start" && row.type === "command") row.state = "running";
        if (e.kind === "command_away" && row.type === "command" && row.server) Object.assign(row, { server: { ...row.server, stage: e.stage, session: e.session ?? row.server.session }, ...(e.code ? { code: e.code } : {}) });
        if (e.kind === "command_end" && row.type === "command") Object.assign(row, { state: e.state, exitCode: e.exitCode, ms: e.ms, hidden: e.hidden, ...(e.problem ? { problem: e.problem } : {}) });
        if (e.kind === "tool_end" && row.type === "tool")
          Object.assign(row, { state: e.ok ? "ok" : "failed", result: e.result, preview: e.preview, outputBytes: e.outputBytes, ...(e.ms === undefined ? {} : { ms: e.ms }), ...(e.images ? { images: e.images } : {}), ...(e.compaction ? { compaction: e.compaction } : {}) });
        if (e.kind === "plan" && row.type === "plan") row.entries = e.entries;
        if (e.kind === "image" && row.type === "images") row.images = [...row.images, e.image];
      }
    }
    return rows;
  }

  session(id: string): Session {
    return {
      id, title: id, project: "demo", agent: this.agents[0]!.id, status: this.status,
      lastSeq: this.lastSeq(id), rowCount: this.rows(id).length, updatedAt: 0, live: true,
      statusAt: 0, waiting: null, settled: false, branch: null, worktree: false, changes: null, exposed: null, model: null, folder: "/work", steers: false, seesImages: true, ...this.about.get(id),
    };
  }

  #sendEvents(socket: WebSocket, sessionId: string, events: AdeEvent[]): void {
    const sent = this.tamper(events);
    if (sent.length > 0) socket.send(JSON.stringify({ type: "events", sessionId, events: sent } satisfies ServerMessage));
  }

  #message(socket: WebSocket, message: ClientMessage, known: boolean): void {
    this.received.push(message);
    const subscribed = this.#sockets.get(socket);
    if (message.type === "hello") {
      if (known ? message.token !== undefined : message.token !== this.token) return socket.terminate();
      this.#sockets.set(socket, new Set());
      socket.send(JSON.stringify({ type: "ready", sessions: [...this.#events.keys()].map((id) => this.session(id)), problems: this.problems } satisfies ServerMessage));
    } else if (!subscribed) {
      socket.terminate();
    } else if (message.type === this.lose) {
      // Lost.
    } else if (message.type === "ping") {
      socket.send(JSON.stringify({ type: "pong", id: message.id } satisfies ServerMessage));
    } else if (message.type === this.refuse) {
      // Says what it is about: a session, or a sign-in and its terminal.
      const { sessionId, agent, termId } = message as { sessionId?: string; agent?: string; termId?: number };
      socket.send(JSON.stringify({ type: "error", message: "The agent is still working", sessionId, agent, termId } satisfies ServerMessage));
    } else if (message.type === "subscribe") {
      const { sessionId, afterSeq } = message;
      const last = this.lastSeq(sessionId);
      if (last - afterSeq > this.resetAfter || afterSeq > last) {
        socket.send(JSON.stringify({ type: "reset", sessionId, seq: last } satisfies ServerMessage));
        return;
      }
      subscribed.add(sessionId);
      if (last > afterSeq) this.#sendEvents(socket, sessionId, this.#events.get(sessionId)!.slice(afterSeq));
      socket.send(JSON.stringify({ type: "waiting", sessionId, ...this.waiting(sessionId) } satisfies ServerMessage));
    } else if (message.type === "unsubscribe") {
      subscribed.delete(message.sessionId);
    } else if (message.type === "prompt") {
      const { sessionId, text, when = "after_turn" } = message;
      const files = { ...(message.files ? { files: message.files } : {}), ...(message.named ? { named: message.named } : {}), ...(message.comments ? { comments: message.comments } : {}) };
      const images = this.#imagesOf(message.images);
      if (this.busy.has(sessionId)) this.wait(sessionId, [...this.waiting(sessionId).messages, { id: `w${this.received.length}`, text, images: images.images ?? [], ...files, when }]);
      else this.add(sessionId, { kind: "user", rowId: `u${this.lastSeq(sessionId) + 1}`, text, ...images, ...files });
    } else if (message.type === "waiting_remove") {
      this.wait(message.sessionId, this.waiting(message.sessionId).messages.filter(({ id }) => id !== message.id), this.waiting(message.sessionId).paused);
    } else if (message.type === "waiting_now") {
      this.deliver(message.sessionId, message.id);
    } else if (message.type === "waiting_resume") {
      this.deliver(message.sessionId, this.waiting(message.sessionId).messages[0]!.id);
    } else if (message.type === "answer") {
      this.add(message.sessionId, { kind: "ask_end", rowId: message.rowId, answer: message.optionId });
    } else if (message.type === "reply") {
      const row = this.rows(message.sessionId).find((r) => r.id === message.rowId);
      if (row?.type === "question" && row.state === "open") this.add(message.sessionId, { kind: "question_end", rowId: message.rowId, result: message.result, content: message.content ?? null });
    } else if (message.type === "set_option") {
      this.options = this.options.map((option) => (option.id === message.optionId ? { ...option, value: message.value } : option));
      this.send({ type: "options", sessionId: message.sessionId });
    } else if (message.type === "stop") {
      for (const row of this.rows(message.sessionId)) {
        if (row.type === "question" && row.state === "open") this.add(message.sessionId, { kind: "question_end", rowId: row.id, result: "cancelled", content: null });
        if (row.type === "ask" && row.state === "open") this.add(message.sessionId, { kind: "ask_end", rowId: row.id, answer: null });
        if (row.type === "secret" && row.state === "waiting") this.add(message.sessionId, { kind: "secret_end", rowId: row.id, state: "cancelled", savedFor: null });
        if (row.type === "command" && (row.state === "waiting" || row.state === "running")) this.add(message.sessionId, { kind: "command_end", rowId: row.id, state: "cancelled", exitCode: null, ms: null, hidden: 0 });
      }
    }
  }
}
