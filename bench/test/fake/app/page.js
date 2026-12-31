/* Faults: keyDelayMs, scrollBusyMs, blankMs, switchDelayMs, diffDelayMs, startDelayMs, textDelayMs, extraRows,
   memoryMB, loseEvent, repeatEvent (each: "counted" or "hidden", hidden means that the counters lie). */
const f = window.fake.faults
const H = 60, $ = (s) => document.querySelector(s), transcript = $("#transcript"), space = $("#space")
const busy = (ms) => { const end = performance.now() + ms; while (performance.now() < end); }
const painted = (name, detail) => requestAnimationFrame(() => requestAnimationFrame(() => performance.mark(name, { detail })))
const stats = { gaps: 0, duplicates: 0, maxRowsInDom: 0, reconnects: 0, connected: false, maxCommitsPerFrame: 1, otherRowRenders: 0 }
const sessions = {} // id -> { rows: sparse array by index, count, seq }
let current = null, socket = null, server = null, queue = [], scheduled = false, eventsApplied = 0
const ballast = f.memoryMB ? new Uint8Array(f.memoryMB * 1e6).fill(1) : null

const api = (path) => server.then((c) => fetch(c.url + path, { headers: { authorization: `Bearer ${c.token}` } })).then((r) => r.json())
const label = (r) => r.type === "tool" ? `${r.verb} ${r.target}` : r.text

let missing = new Set(), drawing = false
function draw() {
  // Streaming text redraws too, so late rows must be held back here.
  if (f.blankMs && drawing) return
  const s = sessions[current]
  if (!s) return
  space.style.height = `${s.count * H}px`
  const extra = f.extraRows ?? 5
  const first = Math.max(0, Math.floor(transcript.scrollTop / H) - extra)
  const last = Math.min(s.count - 1, Math.ceil((transcript.scrollTop + transcript.clientHeight) / H) + extra)
  const have = new Map([...transcript.querySelectorAll(".row")].map((el) => [el.dataset.key, el]))
  for (let i = first; i <= last; i++) {
    const r = s.rows[i], key = `${current}/${i}`
    if (!r) { need(i); continue }
    let el = have.get(key)
    have.delete(key)
    if (!el) {
      el = document.createElement("div")
      el.className = "row"; el.dataset.testid = "row"; el.dataset.key = key; el.dataset.index = i
      el.style.top = `${i * H}px`
      transcript.append(el)
    }
    const text = label(r)
    if (el.textContent !== text) el.textContent = text
  }
  for (const el of have.values()) el.remove()
  stats.maxRowsInDom = Math.max(stats.maxRowsInDom, transcript.querySelectorAll(".row").length)
}
function need(i) {
  const page = Math.floor(i / 100), id = current, key = `${id}/${page}`
  if (missing.has(key)) return
  missing.add(key)
  api(`/sessions/${id}/rows?start=${page * 100}&limit=100`).then((a) => { put(id, a.rows, true); missing.delete(key); draw() })
}
function put(id, rows, keepNewer) {
  for (const r of rows) {
    const old = sessions[id].rows[r.index]
    if (!(keepNewer && old)) sessions[id].rows[r.index] = r
  }
}
const atBottom = () => transcript.scrollHeight - transcript.scrollTop - transcript.clientHeight < 5
const toBottom = () => { transcript.scrollTop = transcript.scrollHeight }

function show(id, source) { draw(); toBottom(); draw(); painted("ade:rows-painted", { sessionId: id, source }) }
async function open(id) {
  if (f.switchDelayMs) await new Promise((r) => setTimeout(r, f.switchDelayMs))
  $("#diff")?.remove()
  localStorage.last = id
  const before = current
  current = id
  if (before && before !== id) send({ type: "unsubscribe", sessionId: before })
  const saved = localStorage[`rows-${id}`]
  if (!sessions[id] && saved) sessions[id] = { rows: [], ...JSON.parse(saved), cached: true }
  if (sessions[id]) {
    const s = sessions[id]
    if (s.list) { put(id, s.list); delete s.list }
    show(id, "cache")
  }
  if (!sessions[id] || sessions[id].cached) await refresh(id)
  subscribe(id)
}
async function refresh(id) {
  const a = await api(`/sessions/${id}/rows?limit=100`)
  sessions[id] = { rows: [], count: a.session.rowCount, seq: a.seq }
  put(id, a.rows)
  localStorage[`rows-${id}`] = JSON.stringify({ list: a.rows, count: a.session.rowCount, seq: a.seq })
  if (current === id) show(id, "server")
}
const send = (m) => { if (stats.connected) socket.send(JSON.stringify(m)) }
const subscribe = (id) => send({ type: "subscribe", sessionId: id, afterSeq: sessions[id].seq })

function apply(id, e) {
  const s = sessions[id]
  if (!s || e.seq <= s.seq) return
  if (e.seq !== s.seq + 1) stats.gaps += e.seq - s.seq - 1
  s.seq = e.seq
  const change = () => {
    if (e.kind === "user") s.rows[s.count] = { index: s.count++, type: "user", text: e.text }
    if (e.kind === "text_start") s.rows[s.count] = { index: s.count++, type: "text", text: "" }
    // New text belongs to the last text row, which is always loaded because the app follows the end.
    if (e.kind === "text_delta") { const r = s.rows.findLast((x) => x?.type === "text"); s.rows[r.index] = { ...r, text: r.text + e.text } }
  }
  const spoil = e.kind === "text_delta" && ++eventsApplied === 300
  if (spoil && f.loseEvent) { if (f.loseEvent === "counted") stats.gaps++; return }
  change()
  if (spoil && f.repeatEvent) { if (f.repeatEvent === "counted") stats.duplicates++; change() }
}
function flush() {
  scheduled = false
  const follow = atBottom()
  for (const [id, events] of queue) for (const e of events) apply(id, e)
  queue = []
  draw()
  if (follow) { toBottom(); draw() }
}
async function connect() {
  const c = await server
  socket = new WebSocket(c.url.replace("http", "ws") + "/ws")
  socket.binaryType = "arraybuffer"
  socket.onopen = () => socket.send(JSON.stringify({ type: "hello", token: c.token }))
  socket.onclose = () => { stats.connected = false; stats.reconnects++; setTimeout(connect, 30) }
  socket.onmessage = async (event) => {
    if (typeof event.data !== "string") { send({ type: "term_ack", termId: 1, bytes: event.data.byteLength - 4 }); const t = $("#term").firstChild; if (t) t.textContent = new TextDecoder().decode(event.data.slice(4, 200)); return }
    const m = JSON.parse(event.data)
    if (m.type === "ready") {
      stats.connected = true
      if (!$("#list").children.length) list(m.sessions)
      if (current && sessions[current]) subscribe(current)
    }
    if (m.type === "reset") { await refresh(m.sessionId); subscribe(m.sessionId) }
    if (m.type === "events") {
      if (f.textDelayMs) await new Promise((r) => setTimeout(r, f.textDelayMs))
      queue.push([m.sessionId, m.events])
      if (!scheduled) { scheduled = true; requestAnimationFrame(flush) }
    }
  }
}
function list(items) {
  localStorage.list = JSON.stringify(items)
  $("#list").replaceChildren(...items.map((s) => {
    const b = document.createElement("button")
    b.dataset.testid = `session-${s.id}`; b.textContent = s.title; b.onclick = () => open(s.id)
    return b
  }))
}
transcript.addEventListener("scroll", () => {
  if (drawing) return
  drawing = true
  const go = () => { drawing = false; if (f.scrollBusyMs) busy(f.scrollBusyMs); draw() }
  f.blankMs ? setTimeout(go, f.blankMs) : requestAnimationFrame(go)
}, { passive: true })
$("textarea").addEventListener("keydown", () => { if (f.keyDelayMs) busy(f.keyDelayMs) })
$("[data-testid=open-diff]").onclick = async () => {
  const { files } = await api("/diff/bench")
  if (f.diffDelayMs) await new Promise((r) => setTimeout(r, f.diffDelayMs))
  const d = document.createElement("div")
  d.id = "diff"; d.dataset.testid = "diff"
  const lines = files.flatMap((x) => [x.path, ...x.patch.split("\n")])
  d.textContent = lines.slice(0, 200).join("\n")
  document.body.append(d)
  painted("ade:diff-painted")
}
$("[data-testid=open-terminal]").onclick = () => {
  const t = document.createElement("div"); t.dataset.testid = "terminal-1"; $("#term").replaceChildren(t)
  send({ type: "term_open", termId: 1, cols: 80, rows: 24, mode: "flood" })
}
window.__adeBench = {
  stats: () => ({ ...stats, rowsInDom: transcript.querySelectorAll(".row").length, lastSeq: Object.fromEntries(Object.entries(sessions).map(([id, s]) => [id, s.seq])) }),
  resetStats() { stats.gaps = 0; stats.duplicates = 0; stats.maxRowsInDom = 0; stats.reconnects = 0 },
  scrollToIndex(i) { transcript.scrollTop = i * H; draw() },
}
server = window.fake.connection()
if (localStorage.list) list(JSON.parse(localStorage.list))
painted("ade:shell-painted")
if (localStorage.last) open(localStorage.last)
connect()
