import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { WebSocketServer, type WebSocket } from "ws";
import type { AdeEvent, ClientMessage, Row, ServerMessage, Session } from "../src/protocol.ts";

type NewEvent = AdeEvent extends infer E ? (E extends unknown ? Omit<E, "seq" | "ts"> : never) : never;

/** The contract from docs/speed-test.md, kept in memory, with ways to misbehave. */
export class FakeServer {
  readonly token = "test-token";
  url = "";
  resetAfter = 2_000;
  /** Changes what a client gets. Return [] to lose the events. */
  tamper: (events: AdeEvent[]) => AdeEvent[] = (events) => events;
  /** Runs before rows are answered, after they were read. */
  beforeRows: () => Promise<void> = async () => {};
  readonly requests: string[] = [];
  readonly received: ClientMessage[] = [];

  #events = new Map<string, AdeEvent[]>();
  #sockets = new Map<WebSocket, Set<string>>();
  #http: Server;
  #ws: WebSocketServer;

  constructor() {
    this.#http = createServer(async (req, res) => {
      const url = new URL(req.url!, "http://127.0.0.1");
      this.requests.push(url.pathname + url.search);
      if (req.headers.authorization !== `Bearer ${this.token}`) return void res.writeHead(401).end();
      const match = /^\/sessions\/([^/]+)\/rows$/.exec(url.pathname);
      if (!match) return void res.writeHead(404).end();
      const id = match[1]!;
      const all = this.rows(id);
      const limit = Math.min(200, Number(url.searchParams.get("limit") ?? 100));
      const start = url.searchParams.has("start") ? Number(url.searchParams.get("start")) : Math.max(0, all.length - limit);
      const body = JSON.stringify({ session: this.session(id), rows: all.slice(start, start + limit), seq: this.lastSeq(id) });
      await this.beforeRows();
      res.writeHead(200, { "content-type": "application/json" }).end(body);
    });
    this.#ws = new WebSocketServer({ server: this.#http, path: "/ws" });
    this.#ws.on("connection", (socket) => {
      socket.on("error", () => {});
      socket.on("message", (data) => this.#message(socket, JSON.parse(String(data)) as ClientMessage));
      socket.on("close", () => this.#sockets.delete(socket));
    });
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

  get connections(): number {
    return this.#sockets.size;
  }

  add(sessionId: string, ...events: NewEvent[]): void {
    const list = this.#events.get(sessionId) ?? [];
    this.#events.set(sessionId, list);
    const added = events.map((event, i) => ({ ...event, seq: list.length + i + 1, ts: 0 }) as AdeEvent);
    list.push(...added);
    for (const [socket, subscribed] of this.#sockets) if (subscribed.has(sessionId)) this.#sendEvents(socket, sessionId, added);
  }

  /** Forget a session, as if the server's data was replaced. */
  replace(sessionId: string, ...events: NewEvent[]): void {
    this.#events.set(sessionId, []);
    this.add(sessionId, ...events);
  }

  send(message: ServerMessage): void {
    for (const socket of this.#sockets.keys()) socket.send(JSON.stringify(message));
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
      if (e.kind === "user") rows.push({ ...base, type: "user", text: e.text });
      else if (e.kind === "text_start") rows.push({ ...base, type: "text", text: "", done: false });
      else if (e.kind === "tool_start")
        rows.push({ ...base, type: "tool", verb: e.verb, target: e.target, state: "running", result: "", preview: "", outputBytes: 0 });
      else {
        const row = find(e.rowId);
        row.lastSeq = e.seq;
        if (e.kind === "text_delta" && row.type === "text") row.text += e.text;
        if (e.kind === "text_end" && row.type === "text") row.done = true;
        if (e.kind === "tool_end" && row.type === "tool")
          Object.assign(row, { state: e.ok ? "ok" : "failed", result: e.result, preview: e.preview, outputBytes: e.outputBytes });
      }
    }
    return rows;
  }

  session(id: string): Session {
    return {
      id, title: id, project: "demo", agent: "claude", status: "running",
      lastSeq: this.lastSeq(id), rowCount: this.rows(id).length, updatedAt: 0,
    };
  }

  #sendEvents(socket: WebSocket, sessionId: string, events: AdeEvent[]): void {
    const sent = this.tamper(events);
    if (sent.length > 0) socket.send(JSON.stringify({ type: "events", sessionId, events: sent } satisfies ServerMessage));
  }

  #message(socket: WebSocket, message: ClientMessage): void {
    this.received.push(message);
    const subscribed = this.#sockets.get(socket);
    if (message.type === "hello") {
      if (message.token !== this.token) return socket.terminate();
      this.#sockets.set(socket, new Set());
      socket.send(JSON.stringify({ type: "ready", sessions: [...this.#events.keys()].map((id) => this.session(id)) }));
    } else if (!subscribed) {
      socket.terminate();
    } else if (message.type === "subscribe") {
      const { sessionId, afterSeq } = message;
      const last = this.lastSeq(sessionId);
      if (last - afterSeq > this.resetAfter || afterSeq > last) {
        socket.send(JSON.stringify({ type: "reset", sessionId, seq: last } satisfies ServerMessage));
        return;
      }
      subscribed.add(sessionId);
      if (last > afterSeq) this.#sendEvents(socket, sessionId, this.#events.get(sessionId)!.slice(afterSeq));
    } else if (message.type === "unsubscribe") {
      subscribed.delete(message.sessionId);
    } else if (message.type === "prompt") {
      this.add(message.sessionId, { kind: "user", rowId: `u${this.lastSeq(message.sessionId) + 1}`, text: message.text });
    }
  }
}
