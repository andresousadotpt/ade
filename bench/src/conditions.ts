// Detects what the machine was doing, and decides which measurements it spoils.
import { cores, cpuUse, ourPids, processes, run, type Proc } from "./system.ts"

export type Box = { x: number; y: number; width: number; height: number }
export type Snapshot = {
  displays: { id: number; main: boolean; hz: number; asleep: boolean; box: Box }[]
  screenLocked: boolean
  windows: { pid: number; layer: number; box: Box }[] // front to back
  onBattery: boolean
  lowPowerMode: boolean
  cpuSpeedLimit: number | null
}

// JavaScript for Automation can call CoreGraphics directly. It reads no window titles or contents,
// so macOS does not ask for screen recording permission.
const PROBE = `
ObjC.import('CoreGraphics'); ObjC.import('Foundation');
ObjC.bindFunction('CGGetOnlineDisplayList', ['int', ['uint32', 'void *', 'uint32 *']]);
ObjC.bindFunction('CGSessionCopyCurrentDictionary', ['id', []]);
ObjC.bindFunction('CGWindowListCopyWindowInfo', ['id', ['uint32', 'uint32']]);
function run() {
  const buf = $.NSMutableData.dataWithLength(64), n = Ref();
  $.CGGetOnlineDisplayList(16, buf.mutableBytes, n);
  const displays = [];
  const b64 = buf.base64EncodedStringWithOptions(0).js;
  const abc = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  const bytes = []; let bits = 0, have = 0;
  for (const c of b64) { const v = abc.indexOf(c); if (v < 0) break; bits = (bits << 6 | v) & 0xffffff; have += 6;
    if (have >= 8) { have -= 8; bytes.push(bits >> have & 255); } }
  for (let i = 0; i < n[0]; i++) {
    const id = bytes[i*4] + bytes[i*4+1]*256 + bytes[i*4+2]*65536 + bytes[i*4+3]*16777216;
    const b = $.CGDisplayBounds(id);
    displays.push({ id, main: !!$.CGDisplayIsMain(id), asleep: !!$.CGDisplayIsAsleep(id),
      hz: $.CGDisplayModeGetRefreshRate($.CGDisplayCopyDisplayMode(id)),
      box: { x: b.origin.x, y: b.origin.y, width: b.size.width, height: b.size.height } });
  }
  const session = ObjC.deepUnwrap($.CGSessionCopyCurrentDictionary()) || {};
  const windows = (ObjC.deepUnwrap($.CGWindowListCopyWindowInfo(1 | 16, 0)) || [])
    .filter(w => w.kCGWindowAlpha > 0)
    .map(w => ({ pid: w.kCGWindowOwnerPID, layer: w.kCGWindowLayer, box: { x: w.kCGWindowBounds.X,
      y: w.kCGWindowBounds.Y, width: w.kCGWindowBounds.Width, height: w.kCGWindowBounds.Height } }));
  return JSON.stringify({ displays, windows, screenLocked: !!session.CGSSessionScreenIsLocked });
}`

export async function snapshot(): Promise<Snapshot> {
  const [probe, battery, settings, thermal] = await Promise.all([
    run("/usr/bin/osascript", ["-l", "JavaScript", "-e", PROBE], { maxBuffer: 1 << 24 }),
    run("/usr/bin/pmset", ["-g", "batt"]),
    run("/usr/bin/pmset", ["-g"]),
    run("/usr/bin/pmset", ["-g", "therm"]),
  ])
  const limit = /CPU_Speed_Limit\s*=\s*(\d+)/.exec(thermal.stdout)
  return {
    ...JSON.parse(probe.stdout) as Pick<Snapshot, "displays" | "windows" | "screenLocked">,
    onBattery: battery.stdout.includes("'Battery Power'"),
    lowPowerMode: /\b(lowpowermode|powermode)\s+1\b/.test(settings.stdout),
    cpuSpeedLimit: limit ? Number(limit[1]) : null,
  }
}

const overlap = (a: Box, b: Box) =>
  Math.max(0, Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x)) *
  Math.max(0, Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y))

/** The app's window, the display that shows most of it, and how much other windows cover it. */
export function windowPlace(s: Snapshot, appPid: number) {
  const at = s.windows.findIndex((w) => w.pid === appPid && w.box.width > 200 && w.box.height > 200)
  if (at < 0) return null
  const { box } = s.windows[at]!
  const display = [...s.displays].sort((a, b) => overlap(b.box, box) - overlap(a.box, box))[0]
  const over = s.windows.slice(0, at).filter((w) => w.pid !== appPid)
  // Points on a grid, so that windows that overlap each other are not counted twice.
  let covered = 0
  const steps = 40
  for (let i = 0; i < steps; i++) for (let j = 0; j < steps; j++) {
    const x = box.x + (i + 0.5) * box.width / steps, y = box.y + (j + 0.5) * box.height / steps
    if (over.some(({ box: o }) => x >= o.x && x < o.x + o.width && y >= o.y && y < o.y + o.height)) covered++
  }
  return { box, display, coveredShare: covered / steps ** 2 }
}

/** `timing` depends on speed and drawing. `visible` needs drawing only. `none` is right or wrong at any speed. */
export type Needs = "timing" | "visible" | "none"

export type Conditions = {
  onBattery: boolean
  lowPowerMode: boolean
  cpuSpeedLimit: number | null
  screenAsleep: boolean
  screenLocked: boolean
  windowFound: boolean
  windowCoveredShare: number | null
  pageHidden: boolean
  displayHz: number | null
  /** Share of all processor time that other programs used while measuring. */
  otherLoadShare: number
}

export const LIMITS = { otherLoadInvalid: 0.25, otherLoadNote: 0.1, coveredInvalid: 0.5 }

export function problems(c: Conditions, needs: Needs): { invalid: string[]; notes: string[] } {
  const invalid: string[] = []
  const notes: string[] = []
  const drawing = needs === "none" ? notes : invalid
  const speed = needs === "timing" ? invalid : notes
  if (c.screenAsleep) drawing.push("the screen was asleep")
  if (c.screenLocked) drawing.push("the screen was locked")
  if (c.pageHidden) drawing.push("the page was hidden or fully covered")
  if (!c.windowFound) drawing.push("the app had no window on the screen")
  if (c.windowCoveredShare !== null && c.windowCoveredShare > 0) {
    (c.windowCoveredShare > LIMITS.coveredInvalid ? drawing : notes)
      .push(`other windows covered ${Math.round(c.windowCoveredShare * 100)}% of the app`)
  }
  if (c.onBattery) speed.push("the Mac was on battery power")
  if (c.lowPowerMode) speed.push("Low Power Mode was on")
  if (c.cpuSpeedLimit !== null && c.cpuSpeedLimit < 100) speed.push(`heat limited the processor to ${c.cpuSpeedLimit}%`)
  const load = `other programs used ${Math.round(c.otherLoadShare * 100)}% of the processor`
  if (c.otherLoadShare > LIMITS.otherLoadInvalid) speed.push(load)
  else if (c.otherLoadShare > LIMITS.otherLoadNote) notes.push(load)
  return { invalid, notes }
}

/** Looks at the machine during a measurement and keeps the worst of each condition. */
export class Watch {
  private snapshots: { state: Snapshot; place: ReturnType<typeof windowPlace> }[] = []
  private hidden = false
  private timer: ReturnType<typeof setInterval> | undefined
  private pending: Promise<unknown> = Promise.resolve()
  private before: Proc[] = []
  private startedAt = 0
  /** Names of other programs. Only for the terminal: they must not be saved. */
  busiest: string[] = []
  private app: () => { pid: number; isHidden(): Promise<boolean> } | null

  constructor(app: Watch["app"]) { this.app = app }

  look(): Promise<unknown> {
    return this.pending = this.pending.then(async () => {
      const app = this.app()
      if (!app) return
      const state = await snapshot()
      const hidden = await app.isHidden().catch(() => null)
      // The app was replaced while we looked, so this says nothing.
      if (hidden === null || this.app() !== app) return
      this.hidden ||= hidden
      this.snapshots.push({ state, place: windowPlace(state, app.pid) })
    })
  }
  async begin(): Promise<void> {
    this.before = await processes()
    this.startedAt = performance.now()
  }
  /** Looks now and then every 10 seconds. Rare on purpose: each look starts five short programs, which is load too. */
  async repeat(): Promise<void> {
    await this.look()
    this.timer ??= setInterval(() => { this.look().catch(() => {}) }, 10_000)
  }
  cancel(): void { clearInterval(this.timer) }
  async end(): Promise<Conditions> {
    clearInterval(this.timer)
    await this.pending.catch(() => {})
    const use = cpuUse(this.before, await processes(), await ourPids())
    this.busiest = use.top.map((t) => t.command)
    const seconds = (performance.now() - this.startedAt) / 1000
    // Without a single look, for example after an early error, only the machine itself is known.
    const looks = this.snapshots.length ? this.snapshots : [{ state: await snapshot(), place: null }]
    const some = (test: (s: Snapshot) => boolean) => looks.some((l) => test(l.state))
    const display = looks.findLast((l) => l.place)?.place?.display
    const limits = looks.flatMap((l) => l.state.cpuSpeedLimit ?? [])
    return {
      onBattery: some((s) => s.onBattery),
      lowPowerMode: some((s) => s.lowPowerMode),
      cpuSpeedLimit: limits.length ? Math.min(...limits) : null,
      screenLocked: some((s) => s.screenLocked),
      screenAsleep: looks.some((l) => (l.place?.display ?? l.state.displays.find((d) => d.main))?.asleep ?? true),
      windowFound: looks.every((l) => l.place !== null),
      windowCoveredShare: looks.some((l) => l.place) ? Math.max(...looks.map((l) => l.place?.coveredShare ?? 0)) : null,
      pageHidden: this.hidden,
      // Some displays with a variable rate report 0, which means "unknown".
      displayHz: display?.hz || null,
      otherLoadShare: use.others / (seconds * cores),
    }
  }
}
