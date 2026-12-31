#!/usr/bin/env node
// A small stand-in for ade-daemon. It follows docs/speed-test.md just far enough to check the measuring tools.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs"
import { createServer } from "node:http"
import { join } from "node:path"
import { randomBytes } from "node:crypto"
import { WebSocketServer, type WebSocket } from "ws"

const args = process.argv.slice(2)
const option = (name: string, or: string) => { const i = args.indexOf(`--${name}`); return i < 0 ? or : args[i + 1]! }
const data = option("data", ".")
const seedFile = join(data, "fake-seed.json")

if (args[0] === "seed") {
  mkdirSync(data, { recursive: true })
  writeFileSync(seedFile, JSON.stringify({ sessions: Number(option("sessions", "20")), events: Number(option("events", "50000")) }))
  process.exit(0)
}

type Any = Record<string, any>
type Session = { info: Any; rows: Any[]; events: Any[]; textRow: Any | null; updates: number }
const sessions = new Map<string, Session>()
const words = "ação naïve 日本語 fast **bold** `code` list window 🚀 event server é row".split(" ")
const phrase = (seed: number, n: number) => Array.from({ length: n }, (_, i) => words[(seed * 7 + i * 3) % words.length]).join(" ")

function add(s: Session, kind: string, fields: Any = {}): Any {
  const event = { seq: ++s.info.lastSeq, ts: Date.now(), kind, ...fields }
  s.events.push(event)
  const touch = (row: Any) => { row.lastSeq = event.seq }
  if (kind === "user" || kind === "text_start" || kind === "tool_start") {
    const row: Any = { id: fields.rowId, index: s.rows.length, firstSeq: event.seq, lastSeq: event.seq, ts: event.ts }
    if (kind === "user") Object.assign(row, { type: "user", text: fields.text })
    if (kind === "text_start") Object.assign(row, { type: "text", text: "", done: false })
    if (kind === "tool_start") Object.assign(row, { type: "tool", verb: fields.verb, target: fields.target, state: "running", result: "", preview: "", outputBytes: 0 })
    s.rows.push(row)
    s.info.rowCount = s.rows.length
    if (kind === "text_start") s.textRow = row
  } else if (kind === "text_delta" && s.textRow) { s.textRow.text += fields.text; touch(s.textRow) }
  else if (kind === "text_end" && s.textRow) { s.textRow.done = true; touch(s.textRow); s.textRow = null }
  return event
}

const seed = JSON.parse(readFileSync(seedFile, "utf8")) as { sessions: number; events: number }
for (let n = 1; n <= seed.sessions; n++) {
  const s: Session = { info: { id: `s${n}`, title: `Session ${n}`, project: "fake", agent: "claude", status: "running", lastSeq: 0, rowCount: 0, updatedAt: Date.now() - n * 1000 }, rows: [], events: [], textRow: null, updates: 0 }
  sessions.set(s.info.id, s)
  const total = n === 1 ? seed.events : Math.min(seed.events, 500 + n * 50)
  for (let r = 0; s.info.lastSeq + 4 < total; r++) {
    if (r % 5 === 0) add(s, "user", { rowId: `r${r}`, text: phrase(r + n, 6) })
    else { add(s, "text_start", { rowId: `r${r}` }); add(s, "text_delta", { rowId: `r${r}`, text: phrase(r + n, 12) }); add(s, "text_end", { rowId: `r${r}` }) }
  }
}

const token = process.env.ADE_TOKEN ?? randomBytes(16).toString("hex")
type Client = { socket: WebSocket; subs: Set<string>; terms: Map<number, NodeJS.Timeout> }
const clients = new Set<Client>()
const waiting = new Map<string, Any[]>()
function publish(id: string, event: Any) {
  if (!waiting.size) setTimeout(() => {
    for (const [sessionId, events] of waiting) for (const c of clients) if (c.subs.has(sessionId)) c.socket.send(JSON.stringify({ type: "events", sessionId, events }))
    waiting.clear()
  }, 8)
  waiting.set(id, [...waiting.get(id) ?? [], event])
}

let load: NodeJS.Timeout | undefined
function startLoad(ids: string[], perSecond: number) {
  clearInterval(load)
  const began = performance.now()
  let sent = 0
  load = setInterval(() => {
    for (const due = (performance.now() - began) / 1000 * perSecond; sent < due; sent++) {
      const id = ids[sent % ids.length]!, s = sessions.get(id)!
      if (!s.textRow || s.updates++ % 200 === 199) {
        if (s.textRow) publish(id, add(s, "text_end", { rowId: s.textRow.id }))
        publish(id, add(s, "text_start", { rowId: `r${s.rows.length}` }))
      }
      publish(id, add(s, "text_delta", { rowId: s.textRow!.id, text: `${phrase(sent, 2)} ` }))
    }
  }, 4)
}

const ballast = Buffer.alloc(Number(process.env.FAKE_SERVER_EXTRA_MB ?? 0) * 1e6, 1)
const http = createServer((req, res) => {
  const url = new URL(req.url!, "http://127.0.0.1")
  const json = (body: Any, status = 200) => res.writeHead(status, { "content-type": "application/json", "access-control-allow-origin": "app://ade", "access-control-allow-headers": "authorization" }).end(JSON.stringify(body))
  if (req.method === "OPTIONS") return json({})
  if (url.pathname === "/health") return json({ ok: true })
  if (req.headers.authorization !== `Bearer ${token}`) return json({ error: "no" }, 401)
  let body = ""
  req.on("data", (d) => { body += d }).on("end", () => {
    const rows = /^\/sessions\/(\w+)\/rows$/.exec(url.pathname)
    if (url.pathname === "/sessions") return json({ sessions: [...sessions.values()].map((s) => s.info) })
    if (rows) {
      const s = sessions.get(rows[1]!)!
      const limit = Math.min(200, Number(url.searchParams.get("limit") ?? 100))
      const from = Number(url.searchParams.get("start") ?? Math.max(0, s.rows.length - limit))
      return json({ session: s.info, rows: s.rows.slice(from, from + limit), seq: s.info.lastSeq })
    }
    if (url.pathname === "/diff/bench") return json({ files: Array.from({ length: 10 }, (_, f) => ({ path: `src/file${f}.ts`, patch: `@@ -1,1000 +1,1000 @@\n${Array.from({ length: 1000 }, (_, i) => `${"+- "[i % 3]}line ${f}-${i} ${phrase(i, 5)}`).join("\n")}` })) })
    if (url.pathname === "/bench/load") { const b = JSON.parse(body); startLoad(b.sessions, b.updatesPerSecond); return json({ ok: true }) }
    if (url.pathname === "/bench/stop") { clearInterval(load); return json({ lastSeq: Object.fromEntries([...sessions].map(([id, s]) => [id, s.info.lastSeq])) }) }
    if (url.pathname === "/bench/drop") { for (const c of clients) c.socket.terminate(); return json({ ok: true }) }
    if (url.pathname === "/bench/memory") return json({ footprintBytes: process.memoryUsage().rss, ballast: ballast.length })
    json({ error: "not found" }, 404)
  })
})

new WebSocketServer({ server: http, path: "/ws" }).on("connection", (socket) => {
  const c: Client = { socket, subs: new Set(), terms: new Map() }
  let greeted = false
  socket.on("error", () => {})
  socket.on("close", () => { clients.delete(c); for (const t of c.terms.values()) clearInterval(t) })
  socket.on("message", (raw) => {
    const m = JSON.parse(raw.toString()) as Any
    if (!greeted) {
      if (m.type !== "hello" || m.token !== token) return socket.close()
      greeted = true; clients.add(c)
      return socket.send(JSON.stringify({ type: "ready", sessions: [...sessions.values()].map((s) => s.info) }))
    }
    if (m.type === "subscribe") {
      const s = sessions.get(m.sessionId)!
      const missed = s.events.slice(m.afterSeq).filter((e) => !(waiting.get(m.sessionId) ?? []).includes(e))
      if (missed.length > 2000) return socket.send(JSON.stringify({ type: "reset", sessionId: m.sessionId, seq: s.info.lastSeq }))
      if (missed.length) socket.send(JSON.stringify({ type: "events", sessionId: m.sessionId, events: missed }))
      c.subs.add(m.sessionId)
    }
    if (m.type === "unsubscribe") c.subs.delete(m.sessionId)
    if (m.type === "prompt") publish(m.sessionId, add(sessions.get(m.sessionId)!, "user", { rowId: `r${sessions.get(m.sessionId)!.rows.length}`, text: m.text }))
    if (m.type === "term_open") {
      let n = 0
      c.terms.set(m.termId, setInterval(() => {
        const head = Buffer.alloc(4); head.writeUInt32LE(m.termId)
        if (socket.bufferedAmount < 1 << 20) socket.send(Buffer.concat([head, Buffer.from(`flood ${n++} ${"x".repeat(2000)}\r\n`)]))
      }, 5))
    }
  })
})
http.listen(Number(option("port", "0")), "127.0.0.1", () => {
  const { port } = http.address() as { port: number }
  console.log(JSON.stringify({ ready: true, port, ...(process.env.ADE_TOKEN ? {} : { token }) }))
})
process.on("SIGTERM", () => process.exit(0))
