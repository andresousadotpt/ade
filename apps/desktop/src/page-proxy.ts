import { createHash, randomBytes, timingSafeEqual } from "node:crypto";
import { lookup, type LookupAddress } from "node:dns";
import { Agent, createServer, request, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import { createSocket } from "node:dgram";
import { BlockList, connect, isIP, isIPv6, type LookupFunction } from "node:net";
import { networkInterfaces } from "node:os";
import type { Duplex } from "node:stream";
import { isLoopback } from "./page-address.ts";

// How a page of another server gets here. docs/beside-the-chat.md is the contract.

/** A connection to a port of that server. */
export type Tunnel = (port: number) => Promise<Duplex>;
type Target = { host: string; port: number };

const USER = "ade";
const CONNECT_TIMEOUT = 15_000;
/** Chromium opens up to 32 connections to one proxy. */
const MOST_SOCKETS = 32;
/** These are between two programs, and not for the one behind. `Proxy-Authorization` has the password. */
const OWN_HEADERS = new Set(["connection", "keep-alive", "proxy-authenticate", "proxy-authorization", "proxy-connection", "te", "trailer", "transfer-encoding", "upgrade"]);

const LOOPBACK = new BlockList();
LOOPBACK.addSubnet("127.0.0.0", 8);
LOOPBACK.addSubnet("0.0.0.0", 8);
LOOPBACK.addAddress("::1", "ipv6");
LOOPBACK.addAddress("::", "ipv6");

const familyOf = (address: string) => (isIPv6(address) ? "ipv6" : "ipv4");

/**
 * The address that this computer would use towards another one. For an address of its own, that is the
 * same one. This sends nothing, and it also knows addresses that `networkInterfaces` leaves out, such
 * as the one of a network for containers while no container runs.
 */
export function nearSide(address: string): Promise<string | undefined> {
  return new Promise((resolve) => {
    const socket = createSocket(isIPv6(address) ? "udp6" : "udp4");
    const done = (near?: string) => {
      socket.removeAllListeners();
      socket.on("error", () => {});
      socket.close();
      resolve(near);
    };
    socket.once("error", () => done());
    socket.connect(9, address, () => done(socket.address().address));
  });
}

/** Does this address lead to this computer? A name of the web can lead there, too. */
export async function isThisComputer(address: string): Promise<boolean> {
  const plain = address.split("%")[0]!;
  const own = new BlockList();
  const near = await nearSide(address);
  for (const one of [...Object.values(networkInterfaces()).flatMap((all) => all ?? []).map(({ address }) => address), ...(near ? [near] : [])]) {
    const name = one.split("%")[0]!;
    own.addAddress(name, familyOf(name));
  }
  return LOOPBACK.check(plain, familyOf(plain)) || own.check(plain, familyOf(plain));
}

/** Looks up a name, and leaves out what leads to this computer. The connection goes to what was checked here. */
const lookUp: LookupFunction = (host, options, answer) => {
  lookup(host, { ...options, all: true }, async (error, found) => {
    const all = await Promise.all((error ? [] : found).map(async (one) => ({ one, own: await isThisComputer(one.address) })));
    const [first, ...rest] = all.flatMap(({ one, own }) => (own ? [] : [one]));
    if (!first) return answer(error ?? new Error("this name leads to this computer"), "", 0);
    if (options.all) (answer as (error: null, all: LookupAddress[]) => void)(null, [first, ...rest]);
    else answer(null, first.address, first.family);
  });
};

/** `host:port`, and the host without the brackets of IPv6. */
function readTarget(text: string, port: number): Target | undefined {
  const url = URL.parse(`http://${text}`);
  if (!url || url.hostname === "" || url.username || url.password || url.pathname !== "/" || url.search || url.hash) return undefined;
  // `URL` leaves out port 80, because it is the usual one of `http`.
  const said = /:(\d+)$/.exec(text)?.[1];
  return { host: url.hostname.replace(/^\[(.*)\]$/, "$1"), port: said === undefined ? port : Number(said) };
}

/**
 * All requests of a page come here. Those for the names of a computer itself go to the server of the
 * session, and the rest to the web, but never to a program on this computer. Only Chromium knows the
 * password, so other programs here can't use the way.
 */
export class PageProxy {
  readonly user = USER;
  readonly password = randomBytes(32).toString("hex");
  readonly port: Promise<number>;
  #tunnel: Tunnel;
  #server: Server;
  #open = new Set<Duplex>();
  #agents: { there: Agent; web: Agent };

  constructor(tunnel: Tunnel) {
    this.#tunnel = tunnel;
    const agent = (open: (target: Target) => Promise<Duplex>) => Object.assign(new Agent({ keepAlive: true, maxSockets: MOST_SOCKETS, maxFreeSockets: MOST_SOCKETS }), {
      createConnection: (options: Target, done: (error: Error | null, socket?: Duplex) => void) => void open(options).then((socket) => done(null, socket), (error: Error) => done(error)),
    });
    this.#agents = { there: agent(({ port }) => this.#there(port)), web: agent((target) => this.#web(target)) };
    this.#server = createServer((ask, answer) => this.#pass(ask, answer));
    this.#server.on("connect", (ask, near, head) => void this.#connect(ask, near, head));
    this.#server.on("connection", (socket) => this.#watch(socket));
    this.port = new Promise((resolve, reject) => {
      this.#server.once("error", reject);
      this.#server.listen(0, "127.0.0.1", () => resolve((this.#server.address() as { port: number }).port));
    });
  }

  close(): void {
    this.#server.close();
    for (const agent of Object.values(this.#agents)) agent.destroy();
    for (const socket of this.#open) socket.destroy();
  }

  #watch<T extends Duplex>(socket: T): T {
    this.#open.add(socket);
    socket.on("error", () => socket.destroy());
    socket.once("close", () => this.#open.delete(socket));
    return socket;
  }

  #there = async (port: number): Promise<Duplex> => this.#watch(await this.#tunnel(port));

  #web = async ({ host, port }: Target): Promise<Duplex> => {
    // Nobody looks up what is an address already.
    if (isIP(host) !== 0 && await isThisComputer(host)) throw new Error("this address leads to this computer");
    return new Promise((resolve, reject) => {
      const socket = this.#watch(connect({ host, port, lookup: lookUp, noDelay: true, timeout: CONNECT_TIMEOUT }));
      socket.once("timeout", () => socket.destroy(new Error("no answer")));
      socket.once("error", reject);
      socket.once("connect", () => {
        socket.setTimeout(0);
        socket.off("error", reject);
        resolve(socket);
      });
    });
  };

  #knows({ headers }: IncomingMessage): boolean {
    const hash = (text: string) => createHash("sha256").update(text).digest();
    return timingSafeEqual(hash(headers["proxy-authorization"] ?? ""), hash(`Basic ${Buffer.from(`${USER}:${this.password}`).toString("base64")}`));
  }

  #pass(ask: IncomingMessage, answer: ServerResponse): void {
    if (!this.#knows(ask)) {
      answer.writeHead(407, { "Proxy-Authenticate": 'Basic realm="ADE"' }).end();
      return;
    }
    const [, place = "", path = ""] = /^http:\/\/([^/?#]+)(.*)$/is.exec(ask.url ?? "") ?? [];
    const target = readTarget(place, 80);
    if (!target) {
      answer.writeHead(400).end();
      return;
    }
    // In pairs, so that names stay as they are and one can be there more than once.
    const named = new Set((ask.headers.connection ?? "").toLowerCase().split(",").map((name) => name.trim()));
    const keep = (raw: string[]) => raw.flatMap((name, i) => (i % 2 === 0 && !OWN_HEADERS.has(name.toLowerCase()) && !named.has(name.toLowerCase()) ? [name, raw[i + 1]!] : []));
    const headers = keep(ask.rawHeaders);
    // A body without a length comes in pieces.
    if (ask.headers["transfer-encoding"] !== undefined) headers.push("Transfer-Encoding", "chunked");
    const agent = isLoopback(target.host) ? this.#agents.there : this.#agents.web;
    const next = request({ ...target, method: ask.method, path: path.startsWith("/") ? path : `/${path}`, headers, agent, setHost: false });
    next.on("response", (said) => {
      // A program can send a status that Node itself doesn't. Its words are only for people, and can have anything in them.
      try {
        answer.writeHead(said.statusCode!, keep(said.rawHeaders));
      } catch {
        next.destroy();
        answer.destroy();
        return;
      }
      said.pipe(answer);
      // Cut off in the middle is not the same as done.
      said.on("error", () => answer.destroy());
    });
    // Nobody asked for one, because `Upgrade` doesn't get through here.
    next.on("upgrade", (_said, socket) => {
      socket.destroy();
      answer.destroy();
    });
    // Without an answer, Chromium says itself that the page is not there.
    next.on("error", () => answer.destroy());
    answer.on("close", () => next.destroy());
    ask.pipe(next);
  }

  /** For https and for WebSockets: from here on, this only carries bytes. */
  async #connect(ask: IncomingMessage, near: Duplex, head: Buffer): Promise<void> {
    if (!this.#knows(ask)) return void near.end('HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm="ADE"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n');
    const target = readTarget(ask.url ?? "", 443);
    try {
      if (!target) throw new Error("no address");
      const far = await (isLoopback(target.host) ? this.#there(target.port) : this.#web(target));
      if (near.destroyed) return void far.destroy();
      near.write("HTTP/1.1 200 Connection established\r\n\r\n");
      if (head.length > 0) far.write(head);
      for (const [one, other] of [[near, far], [far, near]] as const) {
        one.pipe(other);
        one.once("close", () => other.destroy());
      }
    } catch {
      near.end("HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
  }
}

/** Opens a connection to a port through the server at `url`. The status is there when that server said no. */
export class NoTunnel extends Error {
  readonly status: number | undefined;
  constructor(status?: number) {
    super("no connection to this port");
    this.status = status;
  }
}
export function openTunnel({ url, token }: { url: string; token: string }, port: number): Promise<Duplex> {
  return new Promise((resolve, reject) => {
    const ask = request(`${url}/port/${port}`, { agent: false, headers: { Connection: "Upgrade", Upgrade: "ade-port", Authorization: `Bearer ${token}` }, timeout: CONNECT_TIMEOUT });
    ask.once("timeout", () => ask.destroy(new NoTunnel()));
    ask.once("error", reject);
    ask.once("response", (answer) => {
      answer.resume();
      reject(new NoTunnel(answer.statusCode));
    });
    ask.once("upgrade", (_answer, socket, head) => {
      socket.setTimeout(0);
      socket.setNoDelay(true);
      if (head.length > 0) socket.unshift(head);
      resolve(socket);
    });
    ask.end();
  });
}
