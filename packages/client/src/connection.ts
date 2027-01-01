import { readMessage } from "./check.ts";
import type { ClientMessage, Endpoint, ServerMessage } from "./protocol.ts";

export type SocketLike = Pick<WebSocket, "send" | "close" | "readyState" | "binaryType"> & {
  onopen: ((e: any) => any) | null;
  onmessage: ((e: any) => any) | null;
  onclose: ((e: any) => any) | null;
  onerror: ((e: any) => any) | null;
};

/** The server closes with this code when it no longer knows this device. */
const REMOVED = 4401;
/** Thrown by `endpoint` when the server no longer knows this device. The connection then stops. */
export class SignedOut extends Error {}
/** Thrown by `endpoint` when the user of that server has not let this app in. It can be tried again. */
export class NotLetIn extends Error {}

export type ConnectionOptions = {
  /** `again` is true when the last attempt failed. A page can't see why, so it may have to ask. */
  endpoint: (again: boolean) => Promise<Endpoint>;
  /** An error in it ends the connection, and the next attempt waits longer. */
  onMessage: (message: ServerMessage) => void;
  onBinary: (data: ArrayBuffer) => void;
  /** Runs before the next attempt starts, so state can be brought up to date first. */
  onClose: () => void;
  onFailed?: () => void;
  /** Without it, the server can let this app in again, so the attempts go on. */
  onSignedOut?: () => void;
  /** The longest wait between two attempts. */
  maxDelay?: number;
  createSocket?: (url: string) => SocketLike;
  random?: () => number;
};

const READY_TIMEOUT = 5_000;
const PING_EVERY = 10_000;
const PONG_TIMEOUT = 5_000;
const FIRST_DELAY = 100;
const MAX_DELAY = 5_000;
/** A connection that lived this long was healthy, so the next wait starts small again. */
const HEALTHY_AFTER = 250;
/** The server signed us in and then cut us off early. Slow down, but not as if it were gone. */
const MAX_ATTEMPT_AFTER_READY = 2;

/** Wait before attempt `n` (from 0): doubles up to a limit, and half of it is random. */
export function backoff(n: number, random: () => number, most = MAX_DELAY): number {
  const full = Math.min(most, FIRST_DELAY * 2 ** n);
  return full / 2 + (full / 2) * random();
}

/** One WebSocket that signs in, notices when it is dead, and comes back. It knows nothing about sessions. */
export class Connection {
  connected = false;
  reconnects = 0;
  /** Attempts that failed since the last time it was connected. */
  failed = 0;
  /** The last answer was that this app may not come in. */
  refused = false;

  #options: ConnectionOptions;
  #socket: SocketLike | undefined;
  #attempt = 0;
  /** A newer turn makes an older attempt stop. */
  #turn = 0;
  #everReady = false;
  #readyAt = 0;
  /** Something came that could not be read. */
  #broken = false;
  #lastMessage = 0;
  #pingId = 0;
  #retry: ReturnType<typeof setTimeout> | undefined;
  #deadline: ReturnType<typeof setTimeout> | undefined;
  #pinger: ReturnType<typeof setInterval> | undefined;
  #opening = false;
  #stopped = true;

  constructor(options: ConnectionOptions) {
    this.#options = options;
  }

  start(): void {
    if (!this.#stopped) return;
    this.#stopped = false;
    void this.#open();
  }

  stop(): void {
    this.#stopped = true;
    this.#turn++;
    this.#opening = false;
    clearTimeout(this.#retry);
    this.#lost(this.#socket);
  }

  /** For a page that slept: what was open may be dead without a sign of it. */
  restart(): void {
    this.stop();
    this.#attempt = this.failed = 0;
    this.start();
  }

  /** Try now instead of waiting, for example when the window comes back. */
  kick(): void {
    if (this.#stopped || this.#socket || this.#opening) return;
    clearTimeout(this.#retry);
    void this.#open();
  }

  send(message: ClientMessage): boolean {
    if (!this.connected || !this.#socket) return false;
    this.#socket.send(JSON.stringify(message));
    return true;
  }

  /** Finds out soon whether the other side is still there, instead of with the next ping. */
  check(): void {
    if (this.connected) this.#ping(this.#socket!);
  }

  async #open(): Promise<void> {
    const turn = ++this.#turn;
    this.#opening = true;
    let socket: SocketLike;
    try {
      const { url, token } = await this.#options.endpoint(this.failed > 0);
      if (turn !== this.#turn) return;
      const create = this.#options.createSocket ?? ((u: string) => new WebSocket(u) as SocketLike);
      socket = create(`${url.replace(/^http/, "ws")}/ws`);
      socket.binaryType = "arraybuffer";
      this.#socket = socket;
      this.#deadline = setTimeout(() => this.#lost(socket), READY_TIMEOUT);
      socket.onopen = () => socket.send(JSON.stringify({ type: "hello", token } satisfies ClientMessage));
      socket.onmessage = (e) => this.#received(socket, e.data);
      socket.onclose = (e) => (e?.code === REMOVED ? this.#signedOut(socket) : this.#lost(socket));
      socket.onerror = () => {};
    } catch (error) {
      if (turn !== this.#turn) return;
      if (error instanceof SignedOut && this.#options.onSignedOut) return this.#signedOut(undefined);
      this.refused = error instanceof NotLetIn;
      this.#failedOnce();
      this.#scheduleRetry();
    } finally {
      if (turn === this.#turn) this.#opening = false;
    }
  }

  #signedOut(socket: SocketLike | undefined): void {
    if (this.#options.onSignedOut) {
      this.stop();
      this.#options.onSignedOut();
      return;
    }
    // The next attempt asks for another pass, and then it is clear whether this app may still come in.
    this.#lost(socket);
  }

  #failedOnce(): void {
    this.failed++;
    this.#options.onFailed?.();
  }

  #received(socket: SocketLike, data: string | ArrayBuffer): void {
    if (socket !== this.#socket) return;
    this.#lastMessage = Date.now();
    try {
      if (typeof data === "string") this.#read(socket, readMessage(JSON.parse(data)));
      else this.#options.onBinary(data);
    } catch (error) {
      console.error("connection", error);
      if (socket !== this.#socket) return;
      this.#broken = true;
      this.#lost(socket);
    }
  }

  #read(socket: SocketLike, message: ServerMessage): void {
    if (message.type === "pong") return;
    if (message.type === "ready") {
      clearTimeout(this.#deadline);
      this.connected = true;
      this.failed = 0;
      this.refused = false;
      this.#readyAt = Date.now();
      if (this.#everReady) this.reconnects++;
      this.#everReady = true;
      clearInterval(this.#pinger);
      this.#pinger = setInterval(() => this.#ping(socket), PING_EVERY);
    }
    this.#options.onMessage(message);
  }

  #ping(socket: SocketLike): void {
    const sentAt = Date.now();
    this.send({ type: "ping", id: ++this.#pingId });
    clearTimeout(this.#deadline);
    this.#deadline = setTimeout(() => {
      if (this.#lastMessage < sentAt) this.#lost(socket);
    }, PONG_TIMEOUT);
  }

  #lost(socket: SocketLike | undefined): void {
    if (!socket || socket !== this.#socket) return;
    clearTimeout(this.#deadline);
    clearInterval(this.#pinger);
    this.#socket = undefined;
    // Do not wait for a closing handshake: the other side may be gone.
    socket.onmessage = socket.onclose = socket.onopen = null;
    socket.close();
    if (this.connected) {
      const healthy = Date.now() - this.#readyAt >= HEALTHY_AFTER;
      // Otherwise a server that sends nonsense would be asked again and again.
      if (!this.#broken) this.#attempt = healthy ? 0 : Math.min(this.#attempt, MAX_ATTEMPT_AFTER_READY);
    } else this.#failedOnce();
    this.#broken = false;
    this.connected = false;
    try {
      this.#options.onClose();
    } catch (error) {
      // Whatever it was, the next attempt comes, and the one who stops this goes on.
      console.error("connection", error);
    }
    this.#scheduleRetry();
  }

  #scheduleRetry(): void {
    if (this.#stopped) return;
    clearTimeout(this.#retry);
    this.#retry = setTimeout(() => void this.#open(), backoff(this.#attempt++, this.#options.random ?? Math.random, this.#options.maxDelay));
  }
}
