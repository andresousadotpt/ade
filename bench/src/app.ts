// Starts the Electron app and drives it like a user, through the test ids in docs/speed-test.md.
import { Cdp } from "./cdp.ts"
import { hasEnded, sleep, start, stop, until, type Started } from "./system.ts"

export type AppProgram = { electron: string; dir: string; env?: Record<string, string> }
export type Stats = {
  rowsInDom: number; maxRowsInDom: number; gaps: number; duplicates: number; lastSeq: Record<string, number>
  maxCommitsPerFrame: number; otherRowRenders: number; connected: boolean; reconnects: number
}
export type Mark = { name: string; at: number; startTime: number; sessionId?: string; source?: "cache" | "server" }

// Typed text for functions that run in the page.
type Bench = { stats(): Stats; resetStats(): void; scrollToIndex(i: number): void }
declare global { interface Window { __adeBench?: Bench; __measure?: any; __eventTimings?: number[] } }

export class App {
  readonly process: Started
  /** Milliseconds since 1970, read just before the process was created. */
  readonly startedAt: number
  private connection: Cdp | undefined
  private constructor(process: Started, startedAt: number) { this.process = process; this.startedAt = startedAt }
  get pid(): number { return this.process.child.pid! }
  get cdp(): Cdp {
    if (!this.connection) throw new Error("not connected to the app")
    return this.connection
  }

  static launch(program: AppProgram, userData: string, env: Record<string, string>): App {
    const args = [
      // Port 0 lets Chromium pick a free one. It listens on 127.0.0.1 only.
      "--remote-debugging-port=0", program.dir,
    ]
    // Settings of this shell must not change what the app does.
    const { ADE_URL, ADE_TOKEN, ADE_DATA, ADE_DAEMON, ELECTRON_RUN_AS_NODE, NODE_OPTIONS, ...clean } = process.env
    const startedAt = performance.timeOrigin + performance.now()
    const child = start(program.electron, args,
      { ...clean, ADE_BENCH: "1", ADE_WINDOW: "second", ADE_USER_DATA: userData, ...program.env, ...env }, userData)
    child.child.stdout!.resume()
    return new App(child, startedAt)
  }

  async connect(): Promise<this> {
    const url = await until("the app to open its DevTools port", 20_000, () => {
      if (hasEnded(this.process)) throw new Error(`the app stopped: ${this.process.stderr().slice(-800)}`)
      return /DevTools listening on (ws:\/\/\S+)/.exec(this.process.stderr())?.[1]
    })
    this.connection = await Cdp.connect(url)
    await until("window.__adeBench", 20_000, () => this.cdp.call(() => !!window.__adeBench).catch(() => false))
    return this
  }
  async stop(): Promise<void> { this.connection?.close(); await stop(this.process) }

  /** Lets the app save its cache, as when a user quits. */
  async quit(): Promise<void> {
    await this.cdp.send("Browser.close", {}, false).catch(() => {})
    await until("the app to quit", 5000, () => hasEnded(this.process)).catch(() => {})
    await this.stop()
  }

  stats(): Promise<Stats> { return this.cdp.call(() => window.__adeBench!.stats()) }
  resetStats(): Promise<void> { return this.cdp.call(() => window.__adeBench!.resetStats()) }
  isHidden(): Promise<boolean> { return this.cdp.call(() => document.visibilityState !== "visible") }

  marks(): Promise<Mark[]> {
    return this.cdp.call(() => performance.getEntriesByType("mark").filter((m) => m.name.startsWith("ade:")).map((m) => ({
      name: m.name, at: performance.timeOrigin + m.startTime, startTime: m.startTime, ...((m as PerformanceMark).detail ?? {}),
    })))
  }

  async centre(testId: string): Promise<{ x: number; y: number; width: number; height: number }> {
    const box = await this.cdp.call((id) => {
      const el = document.querySelector(`[data-testid="${id}"]`)
      if (!el) return null
      el.scrollIntoView({ block: "nearest" })
      const r = el.getBoundingClientRect()
      const x = r.x + r.width / 2, y = r.y + r.height / 2
      const hit = document.elementFromPoint(x, y)
      return { x, y, width: r.width, height: r.height, reachable: !!hit && (el.contains(hit) || hit.contains(el)) }
    }, testId)
    if (!box) throw new Error(`the page has no ${testId}`)
    if (!box.reachable) throw new Error(`${testId} is covered by something else in the page`)
    return box
  }
  async clickAt(x: number, y: number): Promise<void> {
    const event = { x, y, button: "left", clickCount: 1 }
    await this.cdp.send("Input.dispatchMouseEvent", { ...event, type: "mousePressed", buttons: 1 })
    await this.cdp.send("Input.dispatchMouseEvent", { ...event, type: "mouseReleased", buttons: 0 })
  }
  async click(testId: string): Promise<void> {
    const { x, y } = await this.centre(testId)
    await this.clickAt(x, y)
  }

  /**
   * Clicks, and returns the time from the mouse press to a performance mark. Both times come from
   * the page's own clock, so the delay of our connection is not in the number.
   */
  async clickToMark(testId: string, mark: string, sessionId?: string, timeoutMs = 10_000) {
    const { x, y } = await this.centre(testId)
    await this.cdp.call((name, session, timeout) => {
      window.__measure = new Promise((done) => {
        let pressed = 0
        const press = (e: Event) => { pressed ||= e.timeStamp }
        addEventListener("pointerdown", press, { capture: true, once: true })
        const observer = new PerformanceObserver((list) => {
          for (const m of list.getEntries() as PerformanceMark[]) {
            if (m.name !== name || !pressed || m.startTime < pressed) continue
            if (session && m.detail?.sessionId !== session) continue
            observer.disconnect(); clearTimeout(timer)
            done({ ms: m.startTime - pressed, source: m.detail?.source })
          }
        })
        observer.observe({ type: "mark" })
        const timer = setTimeout(() => { observer.disconnect(); done(null) }, timeout)
      })
    }, mark, sessionId ?? null, timeoutMs)
    await this.clickAt(x, y)
    return await this.cdp.call(() => window.__measure) as { ms: number; source?: "cache" | "server" } | null
  }

  async openSession(id: string): Promise<void> {
    if (!await this.clickToMark(`session-${id}`, "ade:rows-painted", id)) throw new Error(`session ${id} never appeared`)
    await until(`rows of ${id}`, 5000, () => this.cdp.call(() => !!document.querySelector('[data-testid="row"]')))
  }

  /** Terminal bytes that the page reads from its WebSocket in a moment. */
  private terminalBytes(ms: number): Promise<number> {
    return this.cdp.call((time) => new Promise<number>((done) => {
      // The app reads `data` of each message, so watching that needs no reload and no change to the app.
      const own = Object.getOwnPropertyDescriptor(MessageEvent.prototype, "data")!
      const seen = new WeakSet<Event>()
      let bytes = 0
      Object.defineProperty(MessageEvent.prototype, "data", {
        ...own,
        get(this: MessageEvent) {
          const value = own.get!.call(this)
          if (this.target instanceof WebSocket && !seen.has(this) && typeof value !== "string") {
            seen.add(this)
            bytes += value.byteLength ?? value.size ?? 0
          }
          return value
        },
      })
      setTimeout(() => { Object.defineProperty(MessageEvent.prototype, "data", own); done(bytes) }, time)
    }), ms)
  }

  /** Opens a terminal in the app that prints all the time, and checks that it really does. */
  async floodTerminal(): Promise<void> {
    // The app shows this second button only in bench mode. It is not in the contract yet.
    const flood = await this.cdp.call(() => !!document.querySelector('[data-testid="open-flood"]'))
    await this.click(flood ? "open-flood" : "open-terminal")
    const id = await until("a terminal", 10_000, () => this.cdp.call(() =>
      document.querySelector('[data-testid^="terminal-"]')?.getAttribute("data-testid")))
    await sleep(500)
    if (await this.terminalBytes(500) > 10_000) return
    // Without a flooding terminal, make a normal shell print.
    await this.click(id)
    await this.type(`yes '${"flood 0123456789 ".repeat(6)}'`)
    await this.key("Enter", 13, "\r")
    await sleep(500)
    if (await this.terminalBytes(500) < 10_000) throw new Error("the terminal does not print, so the load would be too light")
  }

  async key(key: string, code: number, text?: string, extra: object = {}): Promise<void> {
    const event = { key, code: /^[a-z]$/.test(key) ? `Key${key.toUpperCase()}` : key === " " ? "Space" : key, windowsVirtualKeyCode: code, ...extra }
    // Sent together, so that a slow page does not hold back the key release.
    await Promise.all([
      this.cdp.send("Input.dispatchKeyEvent", { ...event, type: text ? "keyDown" : "rawKeyDown", ...(text ? { text, unmodifiedText: text } : {}) }),
      this.cdp.send("Input.dispatchKeyEvent", { ...event, type: "keyUp" }),
    ])
  }
  async type(text: string): Promise<void> {
    for (const c of text) await this.key(c, c.toUpperCase().charCodeAt(0), c)
  }
  composerText(): Promise<string> {
    return this.cdp.call(() => {
      const el = document.querySelector('[data-testid="composer"]')!
      const field = el.matches("textarea, input") ? el : el.querySelector("textarea, input") ?? el
      return "value" in field ? String(field.value) : (field as HTMLElement).innerText
    })
  }
  async clearComposer(): Promise<void> {
    await this.key("a", 65, undefined, { modifiers: 4, commands: ["selectAll"] })
    await this.key("Backspace", 8, undefined, { commands: ["deleteBackward"] })
  }

  /** Text of every row that is in the page now, by index. Rows that still wait for their content are left out. */
  visibleRows(): Promise<Record<number, string>> {
    return this.cdp.call(() => Object.fromEntries([...document.querySelectorAll<HTMLElement>('[data-testid="row"]:not([aria-busy="true"])')]
      .map((el) => [Number(el.dataset.index), el.textContent ?? ""])))
  }
  scrollToIndex(index: number): Promise<void> { return this.cdp.call((i) => window.__adeBench!.scrollToIndex(i), index) }
  /** Text of the rows from `first` to `last`, read by scrolling through them. */
  async readRows(first: number, last: number): Promise<Record<number, string>> {
    const found: Record<number, string> = {}
    for (let i = first; i <= last; i++) {
      if (i in found) continue
      await this.scrollToIndex(i)
      const rows = await until(`row ${i} in the page`, 5000, async () => {
        const now = await this.visibleRows()
        return i in now ? now : null
      }).catch(() => ({} as Record<number, string>))
      for (const [index, text] of Object.entries(rows)) if (Number(index) >= first && Number(index) <= last) found[Number(index)] = text
    }
    return found
  }

  async toBottom(): Promise<void> {
    await this.cdp.call(() => { const t = document.querySelector('[data-testid="transcript"]')!; t.scrollTop = t.scrollHeight })
    await sleep(100)
  }
}
