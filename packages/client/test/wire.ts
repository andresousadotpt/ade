import { createConnection, createServer, type AddressInfo, type Server, type Socket } from "node:net";

/** Passes everything on to a server, and can behave like a bad network. */
export class Wire {
  /** Packets are lost without a sign, as when Tailscale is turned off. */
  silent = false;
  #reachable = true;
  #server: Server;
  #ends = new Set<Socket>();

  /** `target` is the port of the server, asked for each connection. */
  constructor(target: () => number) {
    this.#server = createServer((outer) => {
      if (!this.#reachable) return void outer.destroy();
      const inner = createConnection(target(), "127.0.0.1");
      for (const [from, to] of [[outer, inner], [inner, outer]] as const) {
        this.#ends.add(from);
        from.on("data", (data) => { if (!this.silent) to.write(data); });
        from.on("end", () => { if (!this.silent) to.end(); });
        from.on("error", () => to.destroy());
        from.on("close", () => { this.#ends.delete(from); to.destroy(); });
      }
    });
  }

  /** Gives the port. */
  async listen(): Promise<number> {
    await new Promise<void>((resolve) => this.#server.listen(0, "localhost", resolve));
    return (this.#server.address() as AddressInfo).port;
  }

  /** Cuts every connection without a closing handshake. */
  cut(): void {
    for (const end of this.#ends) end.destroy();
  }

  set reachable(on: boolean) {
    this.#reachable = on;
    if (!on) this.cut();
  }

  close(): Promise<unknown> {
    this.cut();
    return new Promise((resolve) => this.#server.close(resolve));
  }
}
