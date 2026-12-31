// Reads Chrome traces. The field names come from Chromium's chrome_track_event.proto and
// cc/metrics/compositor_frame_reporter.cc. Trace times are microseconds; everything returned is milliseconds.
import type { TraceEvent } from "./cdp.ts"

/** The three smallest category sets that hold frames, input delay, and our clock mark. */
export const CATEGORIES = ["disabled-by-default-devtools.timeline.frame", "input.scrolling", "blink.user_timing"]
export const CLOCK_MARK = "bench:clock"

export type Frame = {
  /** Start of the frame, the same time that the page gets in requestAnimationFrame. */
  begin: number
  /** When the frame reached the screen, as far as Chromium knows. */
  end: number
  sequence: number
  tree: string
  state: "NO_UPDATE_DESIRED" | "PRESENTED_ALL" | "PRESENTED_PARTIAL" | "DROPPED"
  /** The compositor's own half of a frame whose page half came later. */
  forked: boolean
  affectsSmoothness: boolean
  missingContent: boolean
}
export type InputDelay = { type: string; begin: number; end: number; shown: boolean }
export type Trace = { frames: Frame[]; inputs: InputDelay[]; toPageTime: ((traceMs: number) => number) | null }

export function readTrace(events: TraceEvent[], clockMarkAt?: number): Trace {
  const open = new Map<string, TraceEvent>()
  const frames: Frame[] = []
  const inputs: InputDelay[] = []
  let clock: number | null = null
  for (const e of [...events].sort((a, b) => a.ts - b.ts)) {
    if (e.name === CLOCK_MARK) clock = e.ts / 1000
    if (e.name !== "PipelineReporter" && e.name !== "EventLatency") continue
    const key = `${e.name} ${e.pid} ${e.id ?? e.id2?.local ?? e.id2?.global}`
    if (e.ph === "b") open.set(key, e)
    const b = e.ph === "e" ? open.get(key) : undefined
    if (!b) continue
    open.delete(key)
    const begin = b.ts / 1000, end = e.ts / 1000
    const f = b.args.frame_reporter, l = b.args.event_latency
    if (f) {
      frames.push({
        begin, end, sequence: f.frame_sequence, tree: `${b.pid}/${f.layer_tree_host_id}`,
        state: f.state.replace("STATE_", ""), forked: f.frame_type === "FORKED",
        affectsSmoothness: f.affects_smoothness === true, missingContent: f.has_missing_content === true,
      })
    } else if (l) inputs.push({ type: l.event_type, begin, end, shown: l.display_trace_id !== undefined })
  }
  const offset = clock !== null && clockMarkAt !== undefined ? clock - clockMarkAt : null
  return { frames, inputs, toPageTime: offset === null ? null : (t) => t - offset }
}

const presented = (f: Frame) => f.state === "PRESENTED_ALL" || f.state === "PRESENTED_PARTIAL"

/**
 * Frames that the screen should have got and did not, between two trace times.
 * Uses the times at which frames were really shown. A display slot is not a miss when Chromium had
 * nothing to draw for it, for example because no wheel event came in that slot.
 */
export function shownFrames(all: Frame[], from: number, to: number, intervalMs: number) {
  const inside = all.filter((f) => f.begin >= from && f.begin <= to)
  // Other pages, such as DevTools, have their own tree. Ours draws the most.
  const counts = new Map<string, number>()
  for (const f of inside) if (presented(f)) counts.set(f.tree, (counts.get(f.tree) ?? 0) + 1)
  const tree = [...counts].sort((a, b) => b[1] - a[1])[0]?.[0]
  const frames = inside.filter((f) => f.tree === tree)
  const shown = frames.filter(presented)

  const bySequence = new Map<number, Frame[]>()
  for (const f of frames) bySequence.set(f.sequence, [...bySequence.get(f.sequence) ?? [], f])
  const idle = [...bySequence.values()].filter((fs) => fs.every((f) => f.state === "NO_UPDATE_DESIRED")).length

  // Two halves of one frame, or two frames shown together, have the same time.
  const times: number[] = []
  for (const t of shown.map((f) => f.end).sort((a, b) => a - b)) {
    if (!times.length || t - times.at(-1)! > intervalMs / 2) times.push(t)
  }
  // Slot by slot, so that a tiny error in the interval cannot add up to a miss.
  const slots = times.slice(1).reduce((n, t, i) => n + Math.max(1, Math.round((t - times[i]!) / intervalMs)), 0)
  const missed = Math.max(0, slots - (times.length - 1) - idle)
  return {
    expected: Math.max(0, slots - idle),
    missed,
    idle,
    shown: times.length,
    chromiumDropped: frames.filter((f) => f.affectsSmoothness).length,
    missingContent: shown.filter((f) => f.missingContent).length,
    longestMs: times.slice(1).reduce((m, t, i) => Math.max(m, t - times[i]!), 0),
  }
}

/** A frame as the page saw it: its time, when its callbacks began, and when its drawing work was done. */
export type PageFrame = { time: number; began: number; finished: number }

/** When a change made at `changedAt` (page time) reached the screen, or null when the trace does not show it. */
export function shownAt(changedAt: number, pageFrames: PageFrame[], trace: Trace): number | null {
  if (!trace.toPageTime) return null
  // A change made inside a frame's callbacks is drawn by that frame, any other by the next one.
  const frame = pageFrames.find((f) => f.finished >= changedAt)
  if (!frame) return null
  let best: number | null = null
  for (const f of trace.frames) {
    // The compositor's half can be shown before the page's change is in it.
    if (f.forked || !presented(f) || trace.toPageTime(f.begin) < frame.time - 0.5) continue
    const end = trace.toPageTime(f.end)
    if (end >= changedAt && (best === null || end < best)) best = end
  }
  return best
}
