// Starts and talks to the server, only through docs/speed-test.md.
import WebSocket from "ws"
import { execFile } from "node:child_process"
import { promisify } from "node:util"
import { randomBytes } from "node:crypto"
import { start, stop, until, type Started } from "./system.ts"

export type Row = { id: string; index: number; type: "user" | "text" | "tool"; text?: string; verb?: string; target?: string }
export type Session = { id: string; title: string; lastSeq: number; rowCount: number }

export async function seedData(program: string, data: string, sessions: number, events: number): Promise<void> {
  await promisify(execFile)(program,
    ["seed", "--data", data, "--sessions", String(sessions), "--events", String(events)],
    { maxBuffer: 1 << 26, timeout: 300_000 })
}

export class Daemon {
  readonly token: string
  readonly url: string
  readonly process: Started
  private constructor(process: Started, port: number, token: string) {
    this.process = process
    this.url = `http://127.0.0.1:${port}`
    this.token = token
  }

  static async start(program: string, data: string): Promise<Daemon> {
    const token = randomBytes(32).toString("hex")
    const child = start(program, ["--port", "0", "--data", data, "--bench"],
      { ...process.env, ADE_TOKEN: token }, data)
    let out = ""
    child.child.stdout!.on("data", (d: Buffer) => { if (out.length < 1e5) out += d.toString() })
    const ready = await until("the server to be ready", 30_000, () => {
      if (child.child.exitCode !== null) throw new Error(`the server stopped: ${child.stderr().slice(-500)}`)
      const line = out.split("\n").slice(0, -1).find((l) => l.startsWith("{"))
      return line ? JSON.parse(line) as { ready: boolean; port: number } : undefined
    })
    return new Daemon(child, ready.port, token)
  }
  stop(): Promise<void> { return stop(this.process) }

  private async request(path: string, body?: object): Promise<any> {
    const res = await fetch(this.url + path, {
      method: body ? "POST" : "GET",
      headers: { authorization: `Bearer ${this.token}`, ...(body ? { "content-type": "application/json" } : {}) },
      ...(body ? { body: JSON.stringify(body) } : {}),
      signal: AbortSignal.timeout(20_000),
    })
    const text = await res.text()
    if (!res.ok) throw new Error(`${path.split("?")[0]} answered ${res.status}`)
    // The contract does not say what load and drop answer, so an empty or plain answer is fine.
    try { return JSON.parse(text) } catch { return null }
  }
  async sessions(): Promise<Session[]> { return (await this.request("/sessions")).sessions }
  load(sessions: string[], updatesPerSecond: number) { return this.request("/bench/load", { sessions, updatesPerSecond }) }
  async stopLoad(): Promise<Record<string, number>> { return (await this.request("/bench/stop", {})).lastSeq }
  drop() { return this.request("/bench/drop", {}) }
  async memory(): Promise<number> { return (await this.request("/bench/memory")).footprintBytes }

  /** Rows from `start` to the end, or to `end` when given. */
  async rows(id: string, start: number, end = Infinity): Promise<Row[]> {
    const rows: Row[] = []
    for (;;) {
      const page = await this.request(`/sessions/${id}/rows?start=${start + rows.length}&limit=200`)
      rows.push(...page.rows)
      if (page.rows.length === 0 || start + rows.length >= Math.min(end, page.session.rowCount)) return rows
    }
  }

  /** Our own connection, used only to send prompts. */
  async prompter(): Promise<{ prompt(sessionId: string, text: string): void; close(): void }> {
    const socket = new WebSocket(`${this.url.replace("http", "ws")}/ws`)
    await new Promise<void>((done, fail) => { socket.once("open", () => done()); socket.once("error", fail) })
    socket.on("error", () => {})
    const ready = new Promise<void>((done, fail) => {
      socket.once("message", () => done())
      socket.once("close", () => fail(new Error("the server closed our connection")))
    })
    socket.send(JSON.stringify({ type: "hello", token: this.token }))
    await ready
    return {
      prompt: (sessionId, text) => socket.send(JSON.stringify({ type: "prompt", sessionId, text })),
      close: () => socket.close(),
    }
  }
}
