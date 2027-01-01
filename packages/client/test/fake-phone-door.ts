import { randomBytes } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { extname, join } from "node:path";
import { WebSocketServer, type WebSocket } from "ws";
import type { ClientMessage, Phone } from "../src/protocol.ts";
import type { FakeServer } from "./fake-server.ts";
import { Wire } from "./wire.ts";

const TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8",
  ".png": "image/png", ".webmanifest": "application/manifest+json",
};
const ALLOWED = new Set<ClientMessage["type"]>(["hello", "subscribe", "unsubscribe", "prompt", "answer", "reply", "stop", "ping", "waiting_remove", "waiting_now", "waiting_resume"]);
const LETTERS = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/** The phone's port from docs/phone.md. */
export class PhoneDoor {
  readonly phones: (Phone & { key: string })[] = [];
  code: { code: string; expiresAt: number } | undefined;
  tries = 0;
  lifetime = 5 * 60_000;
  address = "";
  /** What the desktop hears instead, to look at a real-looking address. */
  shownAddress: string | undefined;
  port = 0;
  /** Stands between the phone and the server. */
  readonly wire = new Wire(() => (this.#http.address() as AddressInfo).port);

  #server: FakeServer;
  #files = new Map<string, Buffer>();
  #http: Server;
  #ws = new WebSocketServer({ noServer: true });
  #sockets = new Map<WebSocket, string>();

  constructor(server: FakeServer, files: string) {
    this.#server = server;
    server.phones = this;
    for (const entry of readdirSync(files, { withFileTypes: true })) if (entry.isFile()) this.#files.set(`/${entry.name}`, readFileSync(join(files, entry.name)));
    this.#http = createServer((req, res) => void this.#answer(req, res));
    this.#http.on("upgrade", (req, socket, head) => {
      const phone = this.#who(req);
      if (!this.#rightPlace(req) || req.headers.origin !== this.address || !phone) return void socket.end("HTTP/1.1 401 Unauthorized\r\n\r\n");
      this.#ws.handleUpgrade(req, socket, head, (ws) => {
        this.#sockets.set(ws, phone.id);
        phone.connected = true;
        phone.lastSeenAt = Date.now();
        ws.on("close", () => {
          this.#sockets.delete(ws);
          phone.connected = [...this.#sockets.values()].includes(phone.id);
        });
        server.accept(ws, true, ALLOWED);
      });
    });
  }

  async start(): Promise<this> {
    await new Promise<void>((resolve) => this.#http.listen(0, "127.0.0.1", resolve));
    this.port = await this.wire.listen();
    this.address = `http://localhost:${this.port}`;
    return this;
  }

  async stop(): Promise<void> {
    await this.wire.close();
    this.#http.closeAllConnections();
    await new Promise((resolve) => this.#http.close(resolve));
  }

  get connections(): number {
    return this.#sockets.size;
  }

  /** The requests about phones on the desktop's port. */
  manage(method: string, path: string): [number, unknown] {
    if (path === "/phones" && method === "GET") return [200, { address: this.shownAddress ?? this.address, port: this.port, phones: this.phones.map(({ key: _, ...phone }) => phone) }];
    if (path === "/phones/code" && method === "POST") return [200, this.newCode()];
    const id = /^\/phones\/([^/]+)\/remove$/.exec(path)?.[1];
    if (!id || method !== "POST" || !this.remove(id)) return [404, { error: "No such phone" }];
    return [200, { ok: true }];
  }

  newCode() {
    this.tries = 0;
    const code = Array.from(randomBytes(6), (byte) => LETTERS[byte % LETTERS.length]).join("");
    return (this.code = { code, expiresAt: Date.now() + this.lifetime });
  }

  remove(id: string): boolean {
    const at = this.phones.findIndex((phone) => phone.id === id);
    if (at < 0) return false;
    this.phones.splice(at, 1);
    for (const [socket, owner] of this.#sockets) if (owner === id) socket.close(4401);
    return true;
  }

  #who(req: IncomingMessage) {
    const key = /(?:^|; )ade=([^;]+)/.exec(req.headers.cookie ?? "")?.[1];
    return key && this.phones.find((phone) => phone.key === key);
  }

  #rightPlace = (req: IncomingMessage): boolean =>
    `http://${req.headers.host}` === this.address && (req.headers.origin === undefined || req.headers.origin === this.address);

  async #answer(req: IncomingMessage, res: ServerResponse): Promise<void> {
    const path = new URL(req.url!, this.address).pathname;
    const same = req.headers["sec-fetch-site"];
    const headers = {
      "content-security-policy":
        `default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; manifest-src 'self'; connect-src 'self' ${this.address.replace("http", "ws")}; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`,
      "referrer-policy": "no-referrer", "x-content-type-options": "nosniff",
    };
    for (const [name, value] of Object.entries(headers)) res.setHeader(name, value);
    const json = (status: number, body: unknown, more = {}) => void res.writeHead(status, { "content-type": "application/json", "cache-control": "no-store", ...more }).end(JSON.stringify(body));
    if (!this.#rightPlace(req) || (req.method === "POST" && req.headers.origin !== this.address)) return json(403, { error: "Wrong address" });
    const file = this.#files.get(path === "/" ? "/index.html" : path);
    if (file && req.method === "GET") return void res.writeHead(200, { "content-type": TYPES[extname(path)] ?? TYPES[".html"]!, "cache-control": "no-cache" }).end(file);
    if (same !== undefined && same !== "same-origin") return json(403, { error: "Wrong address" });
    this.#server.requests.push(`phone ${req.method} ${path}`);
    if (path === "/health") return json(200, { ok: true });
    if (path === "/pair" && req.method === "POST") return this.#pair(JSON.parse(Buffer.concat(await req.toArray()).toString()), json);
    const phone = this.#who(req);
    if (!phone) return json(401, { error: "Not connected" });
    if (path === "/me") return json(200, { name: phone.name });
    if (path === "/leave" && req.method === "POST") {
      this.remove(phone.id);
      return json(200, { ok: true }, { "set-cookie": "ade=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0" });
    }
    const open = req.method === "POST" ? path === "/images" : req.method === "GET" && (path === "/agents" || /^\/images\/\w+$/.test(path) || /^\/sessions\/[^/]+\/(rows|turns$|images$|find$|commands$)/.test(path));
    if (!open) return json(404, { error: "Not here" });
    await this.#server.handle(req, res, new URL(req.url!, this.address));
  }

  #pair({ code, name }: { code: string; name: string }, json: (status: number, body: unknown, more?: object) => void): void {
    const right = this.code && this.code.expiresAt > Date.now() && this.code.code === code;
    if (!right) {
      if (++this.tries >= 5) this.code = undefined;
      return json(403, { error: "That code didn't work. Check it, or make a new one on your computer" });
    }
    this.code = undefined;
    const key = randomBytes(32).toString("hex");
    const now = Date.now();
    this.phones.push({ id: `p${now}${this.phones.length}`, name, addedAt: now, lastSeenAt: now, connected: false, key });
    json(200, { ok: true }, { "set-cookie": `ade=${key}; Path=/; HttpOnly; SameSite=Strict; Max-Age=34560000` });
  }
}
