import { connect, createServer, type Server, type Socket } from "node:net";
import type { Endpoint } from "./daemon.ts";

// How the page gets to the user's other servers. Its own rules let it connect to this computer only.

export type Way = Endpoint & { /** When the pass ends. */ until: number; /** Where it leads. */ address: string };
type Given = { pass: string; expiresAt: number; address: string };

const CONNECT_TIMEOUT = 10_000;
const HOME_TIMEOUT = 40_000;

/** The address comes from another computer, and home has looked at it. Only plain http with a port is one. */
function readAddress(address: unknown): { host: string; port: number } | undefined {
  const [, host, port] = (typeof address === "string" && /^http:\/\/([A-Za-z0-9.-]{1,253}):([1-9]\d{0,4})$/.exec(address)) || [];
  return host && Number(port) <= 65_535 ? { host, port: Number(port) } : undefined;
}

/** A port on this computer that passes every byte to one other server, and reads none of them. */
class Relay {
  target: { host: string; port: number };
  #server: Server;
  #sockets = new Set<Socket>();
  readonly url: Promise<string>;

  constructor(target: { host: string; port: number }) {
    this.target = target;
    this.#server = createServer((near) => this.#pass(near));
    this.url = new Promise((resolve, reject) => {
      this.#server.once("error", reject);
      this.#server.listen(0, "127.0.0.1", () => resolve(`http://127.0.0.1:${(this.#server.address() as { port: number }).port}`));
    });
  }

  #pass(near: Socket): void {
    const far = connect({ ...this.target, noDelay: true });
    near.setNoDelay(true);
    far.setTimeout(CONNECT_TIMEOUT, () => far.destroy());
    far.once("connect", () => far.setTimeout(0));
    for (const [one, other] of [[near, far], [far, near]] as const) {
      this.#sockets.add(one);
      one.pipe(other);
      // One side that is gone takes the other one with it, so the page sees at once that the server is away.
      one.on("error", () => other.destroy());
      one.on("close", () => {
        this.#sockets.delete(one);
        other.destroy();
      });
    }
  }

  close(): void {
    this.#server.close();
    for (const socket of this.#sockets) socket.destroy();
  }
}

export class Ways {
  #home: () => Promise<Endpoint>;
  #relays = new Map<string, Relay>();
  /** Goes up with each one that closes, so that an answer that comes later opens nothing again. */
  #closed = 0;

  constructor(home: () => Promise<Endpoint>) {
    this.#home = home;
  }

  /** Asks the server of this computer for a pass, and opens a way to where that came from. */
  async to(machine: unknown): Promise<Way | { refused: true }> {
    if (typeof machine !== "string" || !/^[0-9a-f]{64}$/.test(machine)) throw new Error("not a server");
    const before = this.#closed;
    const { url, token } = await this.#home();
    const answer = await fetch(`${url}/servers/${machine}/pass`, { method: "POST", headers: { Authorization: `Bearer ${token}` }, signal: AbortSignal.timeout(HOME_TIMEOUT) });
    if (answer.status === 404) this.close(machine);
    if (answer.status === 403) return { refused: true };
    if (!answer.ok) throw new Error(`no way to this server (${answer.status})`);
    const { pass, expiresAt, address } = (await answer.json()) as Given;
    const target = readAddress(address);
    if (!target || typeof pass !== "string") throw new Error("home gave no address");
    // The next attempt is soon, and for one that is gone there is none.
    if (before !== this.#closed) throw new Error("the servers changed");
    let relay = this.#relays.get(machine);
    if (relay) relay.target = target;
    else this.#relays.set(machine, (relay = new Relay(target)));
    return { url: await relay.url, token: pass, until: expiresAt, address };
  }

  close(machine: string): void {
    this.#closed++;
    this.#relays.get(machine)?.close();
    this.#relays.delete(machine);
  }
}
