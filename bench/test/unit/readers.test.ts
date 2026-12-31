import assert from "node:assert/strict"
import { deflateSync } from "node:zlib"
import { test } from "node:test"
import type { TraceEvent } from "../../src/cdp.ts"
import { readPng, tallestBlank } from "../../src/image.ts"
import { longestRun } from "../../src/measure.ts"
import { cpuUse, family, readFootprint, type Proc } from "../../src/system.ts"
import { learnLabels, rowProblem } from "../../src/text.ts"
import { readTrace, shownAt, shownFrames } from "../../src/trace.ts"

const MS = 10 // one display slot
type Kind = "PRESENTED_ALL" | "PRESENTED_PARTIAL" | "DROPPED" | "NO_UPDATE_DESIRED"
let id = 0
const frame = (slot: number, state: Kind, extra: object = {}, late = 2): TraceEvent[] => {
  const base = { name: "PipelineReporter", cat: "", pid: 1, tid: 1, id2: { local: `0x${id++}` } }
  return [
    { ...base, ph: "b", ts: slot * MS * 1000, args: { frame_reporter: { state: `STATE_${state}`, frame_sequence: slot, layer_tree_host_id: 1, affects_smoothness: false, has_missing_content: false, ...extra } } },
    { ...base, ph: "e", ts: (slot + late) * MS * 1000, args: {} },
  ]
}
const clock: TraceEvent = { name: "bench:clock", cat: "", ph: "I", ts: 5000, pid: 1, tid: 1, args: {} }
const slots = (n: number, of: (i: number) => TraceEvent[]) => Array.from({ length: n }, (_, i) => of(i + 1)).flat()

test("all frames shown means none missed", () => {
  const t = readTrace(slots(50, (i) => frame(i, "PRESENTED_ALL")))
  const r = shownFrames(t.frames, 0, 1000, MS)
  assert.deepEqual([r.expected, r.missed, r.shown], [49, 0, 50])
})
test("dropped and absent frames are missed, idle ones are not", () => {
  const t = readTrace(slots(50, (i) => i === 10 ? frame(i, "DROPPED", { affects_smoothness: true }) : i === 20 ? [] : i === 30 ? frame(i, "NO_UPDATE_DESIRED") : frame(i, "PRESENTED_ALL")))
  const r = shownFrames(t.frames, 0, 1000, MS)
  assert.deepEqual([r.expected, r.missed, r.idle, r.chromiumDropped], [48, 2, 1, 1])
})
test("a frame in two halves counts once, and other pages do not count", () => {
  const t = readTrace([
    ...slots(20, (i) => [...frame(i, "PRESENTED_PARTIAL", { frame_type: "FORKED" }), ...frame(i, "PRESENTED_ALL", {}, 3)]),
    ...slots(10, (i) => frame(i, "DROPPED", { layer_tree_host_id: 2 })),
  ])
  assert.equal(shownFrames(t.frames, 0, 1000, MS).missed, 0)
})
test("finds when a change was shown", () => {
  const t = readTrace([clock, ...slots(10, (i) => [...frame(i, "PRESENTED_PARTIAL", { frame_type: "FORKED" }, 1), ...(i === 4 ? frame(i, "DROPPED") : frame(i, "PRESENTED_ALL"))])], 5)
  const frames = Array.from({ length: 10 }, (_, i) => ({ time: (i + 1) * MS, began: (i + 1) * MS + 1, finished: (i + 1) * MS + 4 }))
  assert.equal(shownAt(32, frames, t), 50) // changed inside frame 3, which is shown 2 slots later
  assert.equal(shownAt(36, frames, t), 70) // changed after frame 3; frame 4 was dropped, so frame 5 shows it
  assert.equal(shownAt(500, frames, t), null)
  assert.equal(shownAt(32, frames, { ...t, toPageTime: null }), null)
})

test("text: Markdown and labels are fine, lost and repeated pieces are not", () => {
  const server = "Hello **world**, ação 日本語 🚀\n```ts\nlet a = 1\n```\n1. one\n2. [two](https://x.y/z)"
  const page = "Claude 12:04Hello world, ação 日本語 🚀let a = 1onetwo"
  const labels = learnLabels([{ server: "Old text here", page: "Claude 09:59Old text here" }])
  assert.equal(rowProblem(server, page, labels), null)
  assert.equal(rowProblem(server, server, new Set()), null)
  assert.match(rowProblem("one two three four", "Claude 1:23one three four", labels)!, /differs/)
  assert.match(rowProblem("one two three four", "Claude 1:23one two two three four", labels)!, /differs/)
  assert.match(rowProblem("one two three four", "Claude 1:23one two three four four", labels)!, /4 characters more/)
  assert.match(rowProblem("one two three four", "Claude 1:23one two three", labels)!, /differs/)
  assert.equal(rowProblem("one two", "one twotyping…", new Set()), null)
})

test("longest bad time counts until the next good moment", () => {
  const list = [0, 1, 1, 0, 1, 1, 1].map((bad, i) => ({ at: i * 10, bad: !!bad }))
  assert.equal(longestRun(list), 20)
  assert.equal(longestRun(list.map((l) => ({ ...l, bad: false }))), 0)
})

function png(width: number, height: number, pixel: (x: number, y: number) => number, filter: number): Buffer {
  const chunk = (type: string, body: Buffer) => { const b = Buffer.alloc(12 + body.length); b.writeUInt32BE(body.length); b.write(type, 4, "latin1"); body.copy(b, 8); return b }
  const head = Buffer.from([0, 0, 0, width, 0, 0, 0, height, 8, 2, 0, 0, 0])
  const raw = Buffer.alloc(height * (1 + width * 3))
  const value = (x: number, y: number) => (x < 0 || y < 0 ? 0 : pixel(x, y))
  for (let y = 0; y < height; y++) {
    raw[y * (1 + width * 3)] = filter
    for (let x = 0; x < width; x++) for (let c = 0; c < 3; c++) {
      const [left, up, corner] = [value(x - 1, y), value(x, y - 1), value(x - 1, y - 1)]
      const p = left + up - corner, d = [left, up, corner].map((v) => Math.abs(p - v))
      const paeth = d[0]! <= d[1]! && d[0]! <= d[2]! ? left : d[1]! <= d[2]! ? up : corner
      raw[y * (1 + width * 3) + 1 + x * 3 + c] = pixel(x, y) - [0, left, up, (left + up) >> 1, paeth][filter]!
    }
  }
  return Buffer.concat([Buffer.alloc(8), chunk("IHDR", head), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))])
}
test("reads every PNG filter and finds the blank band", () => {
  const pixel = (x: number, y: number) => (y >= 20 && y < 50 ? 200 : (x * 37 + y * 11) % 256)
  for (const filter of [0, 1, 2, 3, 4]) {
    const image = readPng(png(40, 80, pixel, filter))
    assert.equal(image.data[(5 * 40 + 7) * 3], pixel(7, 5))
    assert.equal(tallestBlank(image, { x: 0, y: 0, width: 40, height: 80 }), 30, `filter ${filter}`)
    assert.equal(tallestBlank(image, { x: 0, y: 40, width: 40, height: 40 }), 10)
  }
})

test("memory uses the shared total, and fails when a process is missing", () => {
  const data = { "total footprint": 300, processes: [{ pid: 1, name: "a", footprint: 200 }, { pid: 2, name: "b", footprint: 200 }] }
  assert.equal(readFootprint(data, [1, 2]).totalBytes, 300)
  assert.throws(() => readFootprint(data, [1, 2, 3]), /1 of 3/)
})
test("finds child processes and splits processor time", () => {
  const p = (pid: number, ppid: number, cpuSeconds: number, command: string): Proc => ({ pid, ppid, cpuSeconds, command })
  const before = [p(1, 0, 5, "launchd"), p(10, 1, 1, "app"), p(11, 10, 1, "helper"), p(20, 1, 3, "/x/cargo"), p(30, 1, 9, "/y/WindowServer")]
  const after = [p(1, 0, 5, "launchd"), p(10, 1, 2, "app"), p(11, 10, 3, "helper"), p(12, 1, 1, "crash --dir=/tmp/mine"), p(20, 1, 7, "/x/cargo"), p(30, 1, 10, "/y/WindowServer")]
  assert.deepEqual(family(after, 10, "/tmp/mine").sort(), [10, 11, 12])
  const use = cpuUse(before, after, new Set([10, 11, 12]))
  assert.deepEqual([use.own, use.windowServer, use.others, use.top[0]!.command], [4, 1, 4, "cargo"])
})
