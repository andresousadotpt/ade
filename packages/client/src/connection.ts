import type { ClientMessage, Endpoint, ServerMessage } from "./protocol.ts";

export type SocketLike = Pick<WebSocket, "send" | "close" | "readyState" | "binaryType"> & {
  onopen: ((e: any) => any) | null;
  onmessage: ((e: any) => any) | null;
  onclose: ((e: any) => any) | null;
  onerror: ((e: any) => any) | null;
};

export type ConnectionOptions = {
  endpoint: () => Promise<Endpoint>;
  onMessage: (message: ServerMessage) => void;
  onBinary: (data: ArrayBuffer) => void;
  /** Runs before the next attempt starts, so state can be brought up to date first. */
  onClose: () => void;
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
export function backoff(n: number, random: () => number): number {
  const full = Math.min(MAX_DELAY, FIRST_DELAY * 2 ** n);
  return full / 2 + (full / 2) * random();
}

/** One WebSocket that signs in, notices when it is dead, and comes back. It knows nothing about sessions. */
export class Connection {
  connected = false;
  reconnects = 0;

  #options: ConnectionOptions;
  #socket: SocketLike | undefined;
  #attempt = 0;
  #everReady = false;
  #readyAt = 0;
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
    clearTimeout(this.#retry);
    this.#lost(this.#socket);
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

  async #open(): Promise<void> {
    this.#opening = true;
    let socket: SocketLike;
    try {
      const { url, token } = await this.#options.endpoint();
      if (this.#stopped) return;
      const create = this.#options.createSocket ?? ((u: string) => new WebSocket(u) as SocketLike);
      socket = create(`${url.replace(/^http/, "ws")}/ws`);
      socket.binaryType = "arraybuffer";
      this.#socket = socket;
      this.#deadline = setTimeout(() => this.#lost(socket), READY_TIMEOUT);
      socket.onopen = () => socket.send(JSON.stringify({ type: "hello", token } satisfies ClientMessage));
      socket.onmessage = (e) => this.#received(socket, e.data);
      socket.onclose = () => this.#lost(socket);
      socket.onerror = () => {};
    } catch {
      this.#scheduleRetry();
    } finally {
      this.#opening = false;
    }
  }

  #received(socket: SocketLike, data: string | ArrayBuffer): void {
    if (socket !== this.#socket) return;
    this.#lastMessage = Date.now();
    if (typeof data !== "string") {
      this.#options.onBinary(data);
      return;
    }
    const message = JSON.parse(data) as ServerMessage;
    if (message.type === "pong") return;
    if (message.type === "ready") {
      clearTimeout(this.#deadline);
      this.connected = true;
      this.#readyAt = Date.now();
      if (this.#everReady) this.reconnects++;
      this.#everReady = true;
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
      this.#attempt = healthy ? 0 : Math.min(this.#attempt, MAX_ATTEMPT_AFTER_READY);
    }
    this.connected = false;
    this.#options.onClose();
    this.#scheduleRetry();
  }

  #scheduleRetry(): void {
    if (this.#stopped) return;
    clearTimeout(this.#retry);
    this.#retry = setTimeout(() => void this.#open(), backoff(this.#attempt++, this.#options.random ?? Math.random));
  }
}
