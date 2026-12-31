// Functions that run inside the page. Each must be complete in itself, because only its text is sent.
import type { PageFrame } from "./trace.ts"

/** Frame times while the page does nothing else for us. */
export const idleFrames = (ms: number) => new Promise<number[]>((done) => {
  const times: number[] = []
  const end = performance.now() + ms
  const frame = (t: number) => {
    times.push(t)
    if (performance.now() < end) requestAnimationFrame(frame)
    else done(times)
  }
  requestAnimationFrame(frame)
  // Without frames, as in a hidden window, this must still end.
  setTimeout(() => done(times), ms + 2000)
})

/**
 * Records every frame. With `probe`, also looks at the page right after each drawing, when its
 * layout is finished and reading it is cheap: how much of the transcript no row covers, and the row count.
 */
export const startFrames = (probe: boolean) => {
  const transcript = document.querySelector('[data-testid="transcript"]')!
  const m = window.__measure = {
    on: true, frames: [] as PageFrame[], blank: [] as { at: number; px: number }[], maxRows: 0,
    changes: {} as Record<string, { created?: number; read?: number; changed?: number }>, inputs: [] as { key: number; at: number }[],
    longTasks: [] as number[], cleanup: [] as (() => void)[], clock: 0,
  }
  const tasks = new PerformanceObserver((l) => { for (const e of l.getEntries()) m.longTasks.push(e.duration) })
  tasks.observe({ type: "longtask" })
  m.cleanup.push(() => tasks.disconnect())
  const channel = new MessageChannel()
  channel.port1.onmessage = () => {
    // Message tasks run after the frame's style, layout and paint.
    m.frames.at(-1)!.finished = performance.now()
    if (!probe) return
    const view = transcript.getBoundingClientRect()
    // An empty place for a row that is still loading is blank to the user.
    const rows = [...transcript.querySelectorAll('[data-testid="row"]:not([aria-busy="true"])')]
    m.maxRows = Math.max(m.maxRows, document.querySelectorAll('[data-testid="row"]').length)
    const boxes = rows.map((r) => r.getBoundingClientRect()).sort((a, b) => a.top - b.top)
    let at = view.top, tallest = 0
    for (const b of boxes) {
      if (b.bottom <= view.top || b.top >= view.bottom) continue
      tallest = Math.max(tallest, b.top - at)
      at = Math.max(at, b.bottom)
    }
    m.blank.push({ at: performance.now(), px: Math.max(tallest, view.bottom - at) })
  }
  const frame = (time: number) => {
    if (!m.on) return
    m.frames.push({ time, began: performance.now(), finished: Infinity })
    channel.port2.postMessage(0)
    requestAnimationFrame(frame)
  }
  requestAnimationFrame(frame)
  m.clock = performance.mark("bench:clock").startTime
}

export const stopFrames = () => {
  const m = window.__measure
  m.on = false
  for (const f of m.cleanup) f()
  // Infinity does not survive JSON.
  const frames = m.frames.filter((f: PageFrame) => Number.isFinite(f.finished))
  return { frames, blank: m.blank, maxRows: m.maxRows, changes: m.changes, inputs: m.inputs, longTasks: m.longTasks, clock: m.clock } as {
    frames: PageFrame[]; blank: { at: number; px: number }[]; maxRows: number
    changes: Record<string, { created?: number; read?: number; changed?: number }>
    inputs: { key: number; at: number }[]; longTasks: number[]; clock: number
  }
}

/** Notes when each key was pressed and when the text field changed because of it. */
export const watchTyping = () => {
  const m = window.__measure
  let key = 0
  const down = (e: Event) => { key = e.timeStamp }
  const input = () => { m.inputs.push({ key, at: performance.now() }) }
  addEventListener("keydown", down, true)
  // Bubbling on the window, so this runs after the app's own handlers on the field.
  addEventListener("input", input)
  m.cleanup.push(() => { removeEventListener("keydown", down, true); removeEventListener("input", input) })
}

/** Notes when a message with one of our texts arrives, and when a row with that text is in the page. */
export const watchText = (prefix: string) => {
  const m = window.__measure
  const pattern = new RegExp(`${prefix}\\d+x`, "g")
  const own = Object.getOwnPropertyDescriptor(MessageEvent.prototype, "data")!
  const seen = new WeakSet<Event>()
  Object.defineProperty(MessageEvent.prototype, "data", {
    ...own,
    get(this: MessageEvent) {
      const value = own.get!.call(this)
      if (!seen.has(this) && typeof value === "string") {
        seen.add(this)
        for (const [id] of value.matchAll(pattern)) m.changes[id] ??= { created: this.timeStamp, read: performance.now() }
      }
      return value
    },
  })
  const observer = new MutationObserver((list) => {
    for (const { target, addedNodes } of list) for (const node of addedNodes.length ? addedNodes : [target]) {
      for (const [id] of (node.textContent ?? "").matchAll(pattern)) {
        const row = (node instanceof Element ? node : node.parentElement)?.closest('[data-testid="row"]')
          ?? (node as Element).querySelector?.('[data-testid="row"]')
        if (row) (m.changes[id] ??= {}).changed ??= performance.now()
      }
    }
  })
  observer.observe(document.querySelector('[data-testid="transcript"]')!, { subtree: true, childList: true, characterData: true })
  m.cleanup.push(() => { observer.disconnect(); Object.defineProperty(MessageEvent.prototype, "data", own) })
}

export const transcriptBox = () => {
  const t = document.querySelector('[data-testid="transcript"]')!
  const r = t.getBoundingClientRect()
  return {
    x: r.x, y: r.y, width: t.clientWidth, height: t.clientHeight,
    top: t.scrollTop, room: t.scrollHeight - t.clientHeight, pageWidth: innerWidth, pageHeight: innerHeight,
  }
}
