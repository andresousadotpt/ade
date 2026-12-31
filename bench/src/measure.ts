// The measurements. Each starts its own server and app on its own copy of the data, so the order does not matter.
import { cpSync, constants, mkdirSync } from "node:fs"
import { join } from "node:path"
import { App, type AppProgram } from "./app.ts"
import { Watch, type Needs } from "./conditions.ts"
import { Daemon, type Row } from "./daemon.ts"
import { readPng, tallestBlank } from "./image.ts"
import * as page from "./page.ts"
import { countFrames, frameInterval, percentile } from "./stats.ts"
import { familyOf, footprint, run, sleep, until } from "./system.ts"
import { learnLabels, rowProblem } from "./text.ts"
import { CATEGORIES, readTrace, shownAt, shownFrames } from "./trace.ts"
import type { Measured } from "./verdict.ts"

export type Config = {
  server: string
  app: AppProgram
  /** Folder with seeded data. Never changed: every measurement gets a copy. */
  seeded: string
  work: string
  runs: number
  keys: number
  drops: number
  memoryMinutes: number
  sessions: number
  updatesPerSecond: number
  log: (line: string) => void
}
export type Context = { config: Config; watch: Watch; setApp(app: App | null): void; folder: string }
export type Measurement = {
  title: string
  needs: Needs
  run(ctx: Context): Promise<Record<string, Measured>>
}

const [ON_SCREEN, ALSO_LOADED] = ["s1", "s2"]
const jitter = (from: number, to: number) => sleep(from + Math.random() * (to - from))
const round = (v: number, digits = 1) => Number(v.toFixed(digits))
const text = (r: Row) => r.text ?? ""

function copyData(ctx: Context): { data: string; user: string } {
  const data = join(ctx.folder, "data"), user = join(ctx.folder, "app")
  mkdirSync(user, { recursive: true })
  // On APFS this shares the blocks until something writes to them, so it is quick.
  cpSync(ctx.config.seeded, data, { recursive: true, mode: constants.COPYFILE_FICLONE })
  return { data, user }
}

type Rig = { daemon: Daemon; app: App; intervalMs: number; close(): Promise<void> }

/** Server and app with the chat open at its end. `load` adds the streaming sessions and the printing terminal. */
async function rig(ctx: Context, load: boolean): Promise<Rig> {
  const { config } = ctx
  const { data, user } = copyData(ctx)
  const daemon = await Daemon.start(config.server, data)
  const app = await App.launch(config.app, user, { ADE_URL: daemon.url, ADE_TOKEN: daemon.token }).connect()
  ctx.setApp(app)
  await app.cdp.send("Page.bringToFront")
  await until("the app to connect", 15_000, async () => (await app.stats()).connected)
  await sleep(1000)
  const times = await app.cdp.call(page.idleFrames, 1500)
  const intervalMs = frameInterval(times)
  await app.openSession(ALSO_LOADED!)
  await app.openSession(ON_SCREEN!)
  if (load) {
    await app.floodTerminal()
    await daemon.load([ON_SCREEN!, ALSO_LOADED!], config.updatesPerSecond)
    await sleep(2000)
  }
  await app.toBottom()
  await ctx.watch.repeat()
  return {
    daemon, app, intervalMs,
    async close() { ctx.watch.cancel(); ctx.setApp(null); await app.stop(); await daemon.stop() },
  }
}

/** Runs `work` with a trace and page recording on. */
async function record(app: App, watch: ((...a: any[]) => void) | null, args: unknown[], work: () => Promise<void>) {
  const { result: seen, events, lost } = await app.cdp.trace(CATEGORIES, async () => {
    await app.cdp.call(page.startFrames, false)
    if (watch) await app.cdp.call(watch, ...args)
    await sleep(200)
    try { await work() } finally { await sleep(300) }
    return app.cdp.call(page.stopFrames)
  })
  const trace = readTrace(events, seen.clock)
  if (!trace.toPageTime) throw new Error("the trace has no clock mark, so its times cannot be compared with the page")
  return { seen, trace, invalid: lost ? ["Chrome lost part of the trace"] : [] }
}

const keyToScreen: Measurement = {
  title: "Key to screen", needs: "timing",
  async run(ctx) {
    const r = await rig(ctx, true)
    try {
      await r.app.click("composer")
      const letters = "the quick brown fox jumps over a lazy dog "
      const { keys } = ctx.config
      let typed = ""
      await r.app.cdp.call(() => {
        const list: number[] = window.__eventTimings = []
        new PerformanceObserver((l) => { for (const e of l.getEntries()) if (e.name === "keydown") list.push(e.duration) })
          .observe({ type: "event", durationThreshold: 16 } as PerformanceObserverInit)
      })
      const { seen, trace, invalid } = await record(r.app, page.watchTyping, [], async () => {
        for (let i = 0; i < keys; i++) {
          const c = letters[i % letters.length]!
          typed += c
          await r.app.key(c, c.toUpperCase().charCodeAt(0), c)
          // Random, so that keys do not always fall at the same point of a frame.
          await jitter(60, 140)
        }
      })
      const eventTiming = await r.app.cdp.call(() => window.__eventTimings as number[])
      const field = await r.app.composerText()
      await r.app.clearComposer()

      const byChromium: number[] = [], byPage: number[] = [], samples: number[] = []
      const failedRuns: string[] = []
      const presses = trace.inputs.filter((i) => /KEY_PRESSED|KEY_DOWN/.test(i.type))
      for (const { key, at } of seen.inputs) {
        const input = presses.find((p) => p.shown && Math.abs(trace.toPageTime!(p.begin) - key) < 1)
        const shown = shownAt(at, seen.frames, trace)
        if (input) byChromium.push(input.end - input.begin)
        if (shown !== null) byPage.push(shown - key)
        const both = [...(input ? [input.end - input.begin] : []), ...(shown === null ? [] : [shown - key])]
        // Two ways to find the same moment. The later one counts, so a mistake cannot flatter the app.
        if (both.length) samples.push(Math.max(...both))
        else failedRuns.push("a key changed the text, but no frame with it was found")
      }
      if (seen.inputs.length < keys) failedRuns.push(`${keys - seen.inputs.length} of ${keys} keys did not change the text field`)
      if (field.replaceAll("\u00a0", " ").trimEnd() !== typed.trimEnd()) failedRuns.push("the composer does not contain what was typed")
      const p95 = (v: number[]) => v.length ? round(percentile([...v].sort((a, b) => a - b), 0.95)) : null
      return { keyToScreen: {
        budget: "keyToScreen", samples, failedRuns, invalid,
        details: {
          displayIntervalMs: round(r.intervalMs, 3),
          p95ByChromium: p95(byChromium), p95ByPage: p95(byPage),
          eventTiming: { reported: eventTiming.length, notReportedBecauseUnder16ms: keys - eventTiming.length, p95RoundedTo8ms: p95(eventTiming) },
          longestTaskMs: Math.max(0, ...seen.longTasks),
        },
      } }
    } finally { await r.close() }
  },
}

const textToScreen: Measurement = {
  title: "New text to screen", needs: "timing",
  async run(ctx) {
    const r = await rig(ctx, true)
    const sender = await r.daemon.prompter()
    try {
      const before = (await r.daemon.sessions()).find((s) => s.id === ON_SCREEN)!.rowCount
      const prefix = `probe${Math.random().toString(36).slice(2, 8).replace(/\d/g, "q")}`
      const count = Math.max(ctx.config.runs, 50)
      const { seen, trace, invalid } = await record(r.app, page.watchText, [prefix], async () => {
        for (let i = 0; i < count; i++) {
          sender.prompt(ON_SCREEN!, `${prefix}${i}x`)
          await jitter(120, 280)
        }
      })
      const created = new Map((await r.daemon.rows(ON_SCREEN!, before)).map((row) => [text(row), (row as any).ts as number]))
      const origin = await r.app.cdp.call(() => performance.timeOrigin)
      const samples: number[] = [], failedRuns: string[] = [], fromServer: number[] = [], waited: number[] = []
      for (let i = 0; i < count; i++) {
        const id = `${prefix}${i}x`
        const c = seen.changes[id]
        const shown = c?.changed === undefined ? null : shownAt(c.changed, seen.frames, trace)
        if (shown === null) { failedRuns.push(`text ${i} was never shown`); continue }
        // Without `created`, the app reads its socket outside the page, for example in a worker.
        if (c!.created !== undefined) { samples.push(shown - c!.created); waited.push(c!.read! - c!.created) }
        const ts = created.get(id)
        if (ts) fromServer.push(origin + shown - ts)
      }
      const notes = samples.length ? [] : ["The page never read the socket itself, so this counts from the server's own time instead."]
      const p95 = (v: number[]) => v.length ? round(percentile([...v].sort((a, b) => a - b), 0.95)) : null
      return { textToScreen: {
        budget: "textToScreen", samples: samples.length ? samples : fromServer, failedRuns, invalid, notes,
        details: { p95FromServerEvent: p95(fromServer), p95WaitForMainThread: p95(waited), displayIntervalMs: round(r.intervalMs, 3) },
      } }
    } finally { sender.close(); await r.close() }
  },
}

/** Scrolls with wheel events that the browser itself makes, at a steady speed. */
async function scroll(app: App, box: { x: number; y: number; width: number; height: number }, distance: number, speed: number) {
  await app.cdp.send("Input.synthesizeScrollGesture", {
    x: Math.round(box.x + box.width / 2), y: Math.round(box.y + box.height / 2),
    yDistance: distance, speed, gestureSourceType: "mouse",
  })
}

/** Where each scroll starts: first from the end, then from places spread over the whole session. */
async function placeFor(app: App, i: number, rowCount: number): Promise<1 | -1> {
  const up = i % 2 === 0
  if (i === 0) await app.toBottom()
  else await app.scrollToIndex(Math.floor(rowCount * (0.1 + 0.8 * ((i * 0.618) % 1))))
  await sleep(700)
  return up ? 1 : -1
}
const SPEED = 3000, SECONDS = 2

const framesOnTime: Measurement = {
  title: "Frames on time while scrolling", needs: "timing",
  async run(ctx) {
    const r = await rig(ctx, true)
    try {
      const { rowCount } = (await r.daemon.sessions()).find((s) => s.id === ON_SCREEN)!
      const box = await r.app.cdp.call(page.transcriptBox)
      const samples: number[] = [], invalid = new Set<string>(), failedRuns: string[] = []
      const total = { pageExpected: 0, pageMissed: 0, shownExpected: 0, shownMissed: 0, idle: 0, chromiumDropped: 0, missingContent: 0 }
      let longestMs = 0
      for (let i = 0; i < ctx.config.runs; i++) {
        const direction = await placeFor(r.app, i, rowCount)
        const from = (await r.app.cdp.call(page.transcriptBox)).top
        let window = [0, 0]
        const { seen, trace, invalid: bad } = await record(r.app, null, [], async () => {
          const now = () => r.app.cdp.call(() => performance.now())
          const start = await now()
          await scroll(r.app, box, direction * SPEED * SECONDS, SPEED)
          window = [start, await now()]
        })
        for (const b of bad) invalid.add(b)
        const moved = Math.abs((await r.app.cdp.call(page.transcriptBox)).top - from)
        if (moved < SPEED * SECONDS / 4) { failedRuns.push(`scroll ${i + 1} moved only ${Math.round(moved)} px`); continue }
        // The first and last moments hold the gesture's own start and end.
        const [start, end] = [window[0]! + 100, window[1]! - 50]
        const byPage = countFrames(seen.frames.map((f) => f.time).filter((t) => t >= start && t <= end), r.intervalMs)
        const offset = trace.toPageTime!(0)
        const shown = shownFrames(trace.frames, start - offset, end - offset, r.intervalMs)
        if (!byPage.expected || !shown.expected) { failedRuns.push(`scroll ${i + 1} produced no frames`); continue }
        total.pageExpected += byPage.expected; total.pageMissed += byPage.missed
        total.shownExpected += shown.expected; total.shownMissed += shown.missed
        total.idle += shown.idle; total.chromiumDropped += shown.chromiumDropped; total.missingContent += shown.missingContent
        longestMs = Math.max(longestMs, byPage.longestMs, shown.longestMs)
        samples.push(100 * Math.min(1 - byPage.missed / byPage.expected, 1 - shown.missed / shown.expected))
      }
      const pageShare = 100 * (1 - total.pageMissed / total.pageExpected)
      const shownShare = 100 * (1 - total.shownMissed / total.shownExpected)
      return { framesOnTime: {
        budget: "framesOnTime", samples, failedRuns, invalid: [...invalid],
        ...(samples.length ? { pooled: Math.min(pageShare, shownShare) } : {}),
        notes: [`Page ${round(pageShare, 2)}%, screen ${round(shownShare, 2)}%. The lower one counts.`],
        details: { ...total, pageOnTime: round(pageShare, 3), screenOnTime: round(shownShare, 3), longestGapMs: round(longestMs), displayIntervalMs: round(r.intervalMs, 3) },
      } }
    } finally { await r.close() }
  },
}

const scrollContent: Measurement = {
  title: "Blank areas and rows while scrolling", needs: "visible",
  async run(ctx) {
    const r = await rig(ctx, true)
    try {
      const { rowCount } = (await r.daemon.sessions()).find((s) => s.id === ON_SCREEN)!
      const box = await r.app.cdp.call(page.transcriptBox)
      const shots: { at: number; image: Buffer }[] = []
      const off = r.app.cdp.on("Page.screencastFrame", (f) => {
        shots.push({ at: f.metadata.timestamp * 1000, image: Buffer.from(f.data, "base64") })
        r.app.cdp.send("Page.screencastFrameAck", { sessionId: f.sessionId }).catch(() => {})
      })
      const capture = async (work: () => Promise<void>) => {
        shots.length = 0
        await r.app.cdp.send("Page.startScreencast", { format: "png", maxWidth: Math.round(box.pageWidth / 2), maxHeight: Math.round(box.pageHeight / 2) })
        await work()
        await r.app.cdp.send("Page.stopScreencast")
        return shots.map(({ at, image }) => {
          const png = readPng(image)
          const scale = png.width / box.pageWidth
          // Leave out the scroll bar on the right.
          const px = tallestBlank(png, { x: box.x * scale, y: box.y * scale, width: (box.width - 20) * scale, height: box.height * scale }) / scale
          return { at, px }
        })
      }
      const samples: number[] = [], rows: number[] = []
      let stillPx = 0, screenPx = 0, pictures = 0, blankPictures = 0
      await r.app.resetStats()
      for (let i = 0; i < ctx.config.runs; i++) {
        const direction = await placeFor(r.app, i, rowCount)
        // What the tallest plain band looks like when everything has been drawn.
        const still = await capture(() => sleep(250))
        const stillHere = Math.max(0, ...still.map((s) => s.px))
        await r.app.cdp.call(page.startFrames, true)
        const moving = await capture(() => scroll(r.app, box, direction * SPEED * SECONDS, SPEED))
        const seen = await r.app.cdp.call(page.stopFrames)
        stillPx = Math.max(stillPx, stillHere)
        const limit = stillPx + BLANK_PX
        pictures += moving.length
        blankPictures += moving.filter((s) => s.px > limit).length
        screenPx = Math.max(screenPx, ...moving.map((s) => s.px))
        samples.push(Math.max(
          longestRun(seen.blank.map((b) => ({ at: b.at, bad: b.px > BLANK_PX }))),
          longestRun(moving.map((s) => ({ at: s.at, bad: s.px > limit }))),
        ))
        rows.push(seen.maxRows)
      }
      off()
      const counted = (await r.app.stats()).maxRowsInDom
      return {
        blankWhileScrolling: {
          budget: "longestBlank", samples,
          notes: [`${blankPictures} of ${pictures} pictures had a blank band.`, ...(pictures < samples.length * 10 ? ["Few pictures, so short blank moments can be missed."] : [])],
          details: { pictures, blankPictures, tallestBandPx: round(screenPx), tallestBandStandingStillPx: round(stillPx), blankMeansPx: BLANK_PX },
        },
        rowsInPage: {
          budget: "rowsInPage", samples: [...rows, counted],
          details: { countedByUs: Math.max(...rows), countedByApp: counted },
        },
      }
    } finally { await r.close() }
  },
}
const BLANK_PX = 100
/** Longest time in a row that something was wrong. One bad picture counts until the next good one. */
export function longestRun(list: { at: number; bad: boolean }[]): number {
  let since: number | null = null, longest = 0
  for (const { at, bad } of list) {
    if (since !== null) longest = Math.max(longest, at - since)
    since = bad ? since ?? at : null
  }
  return longest
}

const switchSession: Measurement = {
  title: "Switch between cached sessions", needs: "timing",
  async run(ctx) {
    const r = await rig(ctx, true)
    try {
      await r.app.openSession("s3")
      await sleep(1000)
      const samples: number[] = [], failedRuns: string[] = []
      const order = [ON_SCREEN!, "s3", ALSO_LOADED!]
      for (let i = 0; i < ctx.config.runs; i++) {
        const id = order[i % order.length]!
        await jitter(300, 700)
        const hit = await r.app.clickToMark(`session-${id}`, "ade:rows-painted", id)
        if (!hit) { failedRuns.push(`${id} never appeared`); continue }
        if (hit.source !== "cache") failedRuns.push(`${id} came from the ${hit.source}, not the cache`)
        samples.push(hit.ms)
        // The mark is the app's own claim, so check that the page shows this session.
        const shown = await r.app.visibleRows()
        const at = Object.keys(shown).map(Number).sort((a, b) => a - b)[0]
        const [real] = at === undefined ? [] : await r.daemon.rows(id, at, at + 1)
        if (!real || (real.type !== "tool" && rowProblem(text(real), shown[at!]!, new Set())?.startsWith("text differs"))) {
          failedRuns.push(`the page did not show the text of ${id}`)
        }
      }
      return { switchSession: { budget: "switchSession", samples, failedRuns } }
    } finally { await r.close() }
  },
}

const diff: Measurement = {
  title: "10,000-line diff readable", needs: "timing",
  async run(ctx) {
    const r = await rig(ctx, true)
    try {
      const open = () => r.app.cdp.call(() => !!document.querySelector('[data-testid="diff"]'))
      const closed = () => until("the diff to close", 1000, async () => !await open()).then(() => true, () => false)
      const close = async () => {
        // The contract has no way to close the diff, so try what a user would.
        await r.app.click("open-diff").catch(() => {})
        if (await closed()) return
        await r.app.key("Escape", 27)
        if (await closed()) return
        await r.app.click(`session-${ON_SCREEN}`).catch(() => {})
        if (!await closed()) throw new Error("no way found to close the diff: its button, Escape and the session list all left it open")
      }
      const samples: number[] = [], failedRuns: string[] = []
      for (let i = 0; i < ctx.config.runs; i++) {
        await jitter(300, 700)
        const hit = await r.app.clickToMark("open-diff", "ade:diff-painted")
        if (!hit) failedRuns.push(`diff ${i + 1} never appeared`)
        else {
          samples.push(hit.ms)
          const lines = await r.app.cdp.call(() => (document.querySelector<HTMLElement>('[data-testid="diff"]')?.innerText ?? "").split("\n").filter((l) => l.trim().length > 3).length)
          if (lines < 10) failedRuns.push(`diff ${i + 1} showed only ${lines} lines of text`)
        }
        if (await open()) await close()
      }
      return { diff: { budget: "diff", samples, failedRuns, details: { first: samples[0] ?? null } } }
    } finally { await r.close() }
  },
}

const coldStart: Measurement = {
  title: "Cold start to cached session", needs: "timing",
  async run(ctx) {
    const { data, user } = copyData(ctx)
    const env = { ADE_DAEMON: ctx.config.server, ADE_DATA: data }
    const warm = await App.launch(ctx.config.app, user, env).connect()
    ctx.setApp(warm)
    await until("the app to connect", 15_000, async () => (await warm.stats()).connected)
    await warm.openSession(ON_SCREEN!)
    await sleep(2000) // time to save the cache
    ctx.setApp(null)
    await warm.quit()

    const samples: number[] = [], failedRuns: string[] = [], shell: number[] = []
    for (let i = 0; i < ctx.config.runs; i++) {
      await sleep(1000)
      const app = App.launch(ctx.config.app, user, env)
      try {
        // Connecting costs the app some work, so leave it alone until a passing start is long over.
        await sleep(3000)
        await app.connect()
        ctx.setApp(app)
        const cached = await until("cached rows", 10_000, async () =>
          (await app.marks()).find((m) => m.name === "ade:rows-painted" && m.source === "cache")).catch(() => null)
        if (cached) samples.push(cached.at - app.startedAt)
        else failedRuns.push("no cached rows appeared: the app must open the last session by itself")
        const first = (await app.marks()).find((m) => m.name === "ade:shell-painted")
        if (first) shell.push(first.at - app.startedAt)
        if (i % 5 === 0) await ctx.watch.look()
      } finally { ctx.setApp(null); await app.quit() }
    }
    return { coldStart: {
      budget: "coldStart", samples, failedRuns,
      notes: ["macOS keeps program files in memory between runs, so a start after a restart of the Mac is slower."],
      details: { medianToShell: shell.length ? round(percentile([...shell].sort((a, b) => a - b), 0.5)) : null },
    } }
  },
}

const memory: Measurement = {
  title: "Memory with 20 sessions", needs: "visible",
  async run(ctx) {
    const r = await rig(ctx, false)
    try {
      const sessions = await r.daemon.sessions()
      const notes = sessions.length === ctx.config.sessions ? [] : [`The server has ${sessions.length} sessions.`]
      for (const s of sessions) { await r.app.openSession(s.id); await sleep(200) }
      await r.app.openSession(ON_SCREEN!)
      await r.app.floodTerminal()
      await r.daemon.load([ON_SCREEN!, ALSO_LOADED!], ctx.config.updatesPerSecond)

      const desktop: number[] = [], server: number[] = [], claimed: number[] = []
      let parts: Record<string, number> = {}
      const look = async () => {
        const [a, s, c] = await Promise.all([
          familyOf(r.app.process).then(footprint), footprint([r.daemon.process.child.pid!]), r.daemon.memory(),
        ])
        parts = a.perProcess
        return [a.totalBytes / 1e6, s.totalBytes / 1e6, c / 1e6] as const
      }
      const growth: { minute: number; desktop: number; server: number }[] = []
      const sampling = Math.min(60_000, ctx.config.memoryMinutes * 30_000)
      const begun = performance.now()
      const settleUntil = begun + ctx.config.memoryMinutes * 60_000 - sampling
      while (performance.now() < settleUntil) {
        const [d, s] = await look()
        growth.push({ minute: round((performance.now() - begun) / 60_000), desktop: round(d), server: round(s) })
        await sleep(Math.min(30_000, Math.max(0, settleUntil - performance.now())))
      }
      for (let i = 0; i < ctx.config.runs; i++) {
        const [d, s, c] = await look()
        desktop.push(d); server.push(s); claimed.push(c)
        await sleep(sampling / ctx.config.runs)
      }
      const after = `Measured after ${ctx.config.memoryMinutes} minutes of load. The ${ctx.config.runs} values come from one start of the app, so they are not separate runs.`
      const ratio = Math.max(...claimed) / Math.max(...server)
      return {
        desktopMemory: {
          budget: "desktopMemory", samples: desktop, notes: [after, ...notes],
          details: { growth, perProcessMB: Object.values(parts).map((v) => round(v / 1e6)).sort((a, b) => b - a) },
        },
        serverMemory: {
          budget: "serverMemory", samples: server,
          notes: [after, ...(Math.abs(ratio - 1) > 0.1 ? [`The server itself reports ${round(Math.max(...claimed))} MB, which differs.`] : [])],
          details: { reportedByServerMB: round(Math.max(...claimed)) },
        },
      }
    } finally { await r.close() }
  },
}

const forcedDrops: Measurement = {
  title: "Forced drops", needs: "none",
  async run(ctx) {
    const { config } = ctx
    const r = await rig(ctx, false)
    try {
      const before = Object.fromEntries((await r.daemon.sessions()).map((s) => [s.id, s.rowCount]))
      const loaded = [ON_SCREEN!, ALSO_LOADED!]
      // Rows that the load will not touch show what the app puts around the text.
      const labels: Record<string, Set<string>> = {}
      for (const id of loaded) {
        if (id !== ON_SCREEN) await r.app.openSession(id)
        labels[id] = learnLabels(await compareRows(r, id, Math.max(0, before[id]! - 31), before[id]! - 2))
      }
      await r.app.openSession(ON_SCREEN!)
      await r.app.toBottom()
      await r.app.floodTerminal()
      await r.app.resetStats()
      await r.daemon.load(loaded, config.updatesPerSecond)
      await sleep(1000)

      const failedRuns: string[] = [], back: number[] = []
      for (let i = 0; i < config.drops; i++) {
        const { reconnects } = await r.app.stats()
        const start = performance.now()
        await r.daemon.drop()
        const ok = await until("the app to reconnect", 15_000, async () => {
          const s = await r.app.stats()
          return s.connected && s.reconnects > reconnects
        }, 10).catch(() => false)
        if (!ok) { failedRuns.push(`the app did not reconnect after drop ${i + 1}`); break }
        back.push(performance.now() - start)
        // Sometimes at once, while the app is still catching up, and sometimes in the middle of live text.
        await jitter(0, i % 3 === 0 ? 30 : 500)
      }
      await sleep(500)
      const last = await r.daemon.stopLoad()

      let wrongRows = 0, behind = 0, checked = 0
      const problems: string[] = []
      for (const id of loaded) {
        if (id !== ON_SCREEN) await r.app.openSession(id)
        const same = await until(`${id} to catch up`, 15_000, async () => (await r.app.stats()).lastSeq[id] === last[id]).catch(() => false)
        if (!same) {
          const has = (await r.app.stats()).lastSeq[id] ?? 0
          behind += Math.max(1, Math.abs(last[id]! - has))
          problems.push(`${id}: the server ended at event ${last[id]}, the app at ${has}`)
        }
        await sleep(300)
        const rows = await compareRows(r, id, Math.max(0, before[id]! - 1), Infinity)
        checked += rows.length
        for (const row of rows) {
          const wrong = row.page === "" && row.server !== "" ? "the row is missing or empty" : rowProblem(row.server, row.page, labels[id]!)
          if (wrong) { wrongRows++; if (problems.length < 20) problems.push(`${id} row ${row.index}: ${wrong}`) }
        }
        if (!rows.length) failedRuns.push(`${id} got no rows from the load`)
      }
      const stats = await r.app.stats()
      const count = stats.gaps + stats.duplicates + behind + wrongRows
      return { forcedDrops: {
        budget: "forcedDrops", title: `Lost or repeated events after ${back.length} forced drops`, samples: [count], failedRuns,
        notes: [...(config.drops < 100 ? [`Only ${config.drops} drops. The contract asks for 100.`] : []), ...problems],
        ...(config.drops < 100 ? { invalid: ["fewer drops than the contract asks for"] } : {}),
        details: {
          gaps: stats.gaps, duplicates: stats.duplicates, eventsBehind: behind, wrongRows, rowsChecked: checked,
          drops: back.length, reconnectsSeenByApp: stats.reconnects,
          medianBackMs: back.length ? round(percentile([...back].sort((a, b) => a - b), 0.5)) : null,
        },
      } }
    } finally { await r.close() }
  },
}

async function compareRows(r: Rig, id: string, first: number, last: number) {
  const server = (await r.daemon.rows(id, first, last + 1)).filter((row) => row.index <= last)
  if (!server.length) return []
  const shown = await r.app.readRows(server[0]!.index, server.at(-1)!.index)
  return server.filter((row) => row.type !== "tool").map((row) => ({ index: row.index, server: text(row), page: shown[row.index] ?? "" }))
}

export const MEASUREMENTS: Record<string, Measurement> = {
  key: keyToScreen, text: textToScreen, frames: framesOnTime, blank: scrollContent,
  switch: switchSession, diff, cold: coldStart, memory, drops: forcedDrops,
}

export async function machine() {
  const get = (cmd: string, ...args: string[]) => run(cmd, args).then((r) => r.stdout.trim(), () => "unknown")
  const [model, chip, memoryBytes, macOS] = await Promise.all([
    get("/usr/sbin/sysctl", "-n", "hw.model"), get("/usr/sbin/sysctl", "-n", "machdep.cpu.brand_string"),
    get("/usr/sbin/sysctl", "-n", "hw.memsize"), get("/usr/bin/sw_vers", "-productVersion"),
  ])
  return { model, chip, memoryGB: Math.round(Number(memoryBytes) / 2 ** 30), macOS }
}
