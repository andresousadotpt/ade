// A small Chrome DevTools Protocol client. See the README for why this is not Playwright.
import WebSocket from "ws"

type Reply = { id?: number; method?: string; params?: any; result?: any; error?: { message: string }; sessionId?: string }

export class Cdp {
  private nextId = 1
  private waiting = new Map<number, { done: (v: any) => void; fail: (e: Error) => void }>()
  private listeners = new Map<string, Set<(params: any) => void>>()
  private socket: WebSocket
  private sessionId = ""

  private constructor(socket: WebSocket) {
    this.socket = socket
    socket.on("message", (data) => {
      const m = JSON.parse(data.toString()) as Reply
      if (m.id !== undefined) {
        const w = this.waiting.get(m.id)
        this.waiting.delete(m.id)
        if (m.error) w?.fail(new Error(`DevTools: ${m.error.message}`))
        else w?.done(m.result)
      } else if (m.method) for (const l of this.listeners.get(m.method) ?? []) l(m.params)
    })
    const ended = () => {
      for (const w of this.waiting.values()) w.fail(new Error("the DevTools connection closed"))
      this.waiting.clear()
    }
    socket.on("close", ended)
    socket.on("error", ended)
  }

  /** Connects to the browser and attaches to the first page. */
  static async connect(url: string): Promise<Cdp> {
    const socket = new WebSocket(url, { perMessageDeflate: false, maxPayload: 1 << 30 })
    await new Promise<void>((done, fail) => { socket.once("open", () => done()); socket.once("error", fail) })
    const cdp = new Cdp(socket)
    const end = performance.now() + 15_000
    for (;;) {
      const { targetInfos } = await cdp.send("Target.getTargets", {}, false)
      const page = targetInfos.find((t: any) => t.type === "page" && !t.url.startsWith("devtools:"))
      if (page) {
        const { sessionId } = await cdp.send("Target.attachToTarget", { targetId: page.targetId, flatten: true }, false)
        cdp.sessionId = sessionId
        return cdp
      }
      if (performance.now() > end) { socket.close(); throw new Error("the app opened no page") }
      await new Promise((r) => setTimeout(r, 50))
    }
  }

  send(method: string, params: object = {}, toPage = true): Promise<any> {
    if (this.socket.readyState !== WebSocket.OPEN) return Promise.reject(new Error("the DevTools connection closed"))
    const id = this.nextId++
    return new Promise((done, fail) => {
      this.waiting.set(id, { done, fail })
      this.socket.send(JSON.stringify({ id, method, params, ...(toPage ? { sessionId: this.sessionId } : {}) }))
    })
  }
  on(method: string, listener: (params: any) => void): () => void {
    const set = this.listeners.get(method) ?? new Set()
    this.listeners.set(method, set.add(listener))
    return () => set.delete(listener)
  }
  close(): void { this.socket.close() }

  /** Runs a function in the page. It must not use anything from outside itself. */
  async call<A extends unknown[], R>(fn: (...args: A) => R, ...args: A): Promise<Awaited<R>> {
    const expression = `(${fn.toString()})(...${JSON.stringify(args)})`
    const r = await this.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })
    if (r.exceptionDetails) {
      throw new Error(`in the page: ${r.exceptionDetails.exception?.description ?? r.exceptionDetails.text}`)
    }
    return r.result.value
  }

  /** Records a Chrome trace while `work` runs. */
  async trace<T>(categories: string[], work: () => Promise<T>): Promise<{ result: T; events: TraceEvent[]; lost: boolean }> {
    const events: TraceEvent[] = []
    const off = this.on("Tracing.dataCollected", ({ value }) => { for (const e of value) events.push(e) })
    let finish = (_: { dataLossOccurred: boolean }) => {}
    const complete = new Promise<{ dataLossOccurred: boolean }>((done) => { finish = done })
    const offDone = this.on("Tracing.tracingComplete", finish)
    // recordUntilFull keeps the start, so a full buffer shows as lost data and never as a quiet gap.
    await this.send("Tracing.start", {
      transferMode: "ReportEvents",
      traceConfig: { recordMode: "recordUntilFull", traceBufferSizeInKb: 400_000, includedCategories: categories, excludedCategories: ["*"] },
    }, false)
    let result: T
    try { result = await work() } finally {
      await this.send("Tracing.end", {}, false)
      await complete
      off(); offDone()
    }
    return { result, events, lost: (await complete).dataLossOccurred }
  }
}

export type TraceEvent = {
  name: string; cat: string; ph: string; ts: number; dur?: number; pid: number; tid: number
  id?: string; id2?: { local?: string; global?: string }; args: any
}
