import assert from "node:assert/strict"
import { join } from "node:path"
import { test } from "node:test"
import { rateProblem } from "../../src/bench.ts"
import { problems, windowPlace, type Conditions, type Snapshot } from "../../src/conditions.ts"
import { compare, exitCode, judge, readBudgets, type Result } from "../../src/verdict.ts"

const marks = readBudgets(join(import.meta.dirname, "../../budgets.json"))

test("the marks are those of the contract", () => {
  const pairs = Object.fromEntries(Object.entries(marks).map(([k, m]) => [k, [m.pass, m.fail]]))
  assert.deepEqual(pairs, {
    keyToScreen: [33, 50], framesOnTime: [99, 97], switchSession: [100, 200], diff: [200, 500], coldStart: [1000, 2000],
    desktopMemory: [600, 800], serverMemory: [150, 300], forcedDrops: [0, 0], rowsInPage: [150, 150],
    textToScreen: [33, 50], longestBlank: [100, 100],
  })
})

test("exactly on a mark is a pass or in between, never rounded", () => {
  const key = marks.keyToScreen!, frames = marks.framesOnTime!
  assert.deepEqual([33, 33.01, 50, 50.01].map((v) => compare(v, key)), ["pass", "in between", "in between", "fail"])
  assert.deepEqual([99, 98.99, 97, 96.99].map((v) => compare(v, frames)), ["pass", "in between", "in between", "fail"])
  assert.deepEqual([0, 1].map((v) => compare(v, marks.forcedDrops!)), ["pass", "fail"])
  assert.deepEqual([150, 151].map((v) => compare(v, marks.rowsInPage!)), ["pass", "fail"])
  assert.equal(compare(NaN, key), "fail")
})

test("judges the 95th percentile, not the median or the worst", () => {
  const samples = [...Array(18).fill(10), 40, 90]
  const r = judge("key", { budget: "keyToScreen", samples }, marks)
  assert.deepEqual([r.value, r.verdict], [40, "in between"])
})

test("a run without a number is a failure, and nothing measured is an error", () => {
  assert.equal(judge("x", { budget: "diff", samples: [10], failedRuns: ["never appeared"] }, marks).verdict, "fail")
  assert.equal(judge("x", { budget: "diff", samples: [] }, marks).verdict, "error")
  assert.equal(judge("x", { budget: "framesOnTime", samples: [100] }, marks).verdict, "error") // pooled value missing
  assert.throws(() => judge("x", { budget: "typo", samples: [1] }, marks))
})

test("bad conditions make a result not valid but keep what the number says", () => {
  const r = judge("x", { budget: "diff", samples: [900] }, marks, ["the screen was asleep"])
  assert.deepEqual([r.verdict, r.numberSays, r.value], ["not valid", "fail", 900])
})

test("exit codes: the most serious result wins", () => {
  const of = (...v: string[]) => exitCode(v.map((verdict) => ({ verdict }) as Result))
  assert.deepEqual([of("pass", "no mark"), of("pass", "in between"), of("in between", "not valid"), of("not valid", "fail"), of("error"), of()], [0, 2, 3, 1, 1, 1])
})

const good: Conditions = {
  onBattery: false, lowPowerMode: false, cpuSpeedLimit: null, screenAsleep: false, screenLocked: false,
  windowFound: true, windowCoveredShare: 0, pageHidden: false, displayHz: 120, otherLoadShare: 0.02,
}
test("each bad condition spoils timing", () => {
  assert.deepEqual(problems(good, "timing"), { invalid: [], notes: [] })
  for (const bad of [
    { onBattery: true }, { lowPowerMode: true }, { cpuSpeedLimit: 70 }, { screenAsleep: true }, { screenLocked: true },
    { windowFound: false }, { windowCoveredShare: 0.9 }, { pageHidden: true }, { otherLoadShare: 0.5 },
  ]) assert.equal(problems({ ...good, ...bad }, "timing").invalid.length, 1, JSON.stringify(bad))
})
test("conditions spoil only what they can change", () => {
  assert.equal(problems({ ...good, onBattery: true, otherLoadShare: 0.5 }, "visible").invalid.length, 0)
  assert.equal(problems({ ...good, pageHidden: true }, "visible").invalid.length, 1)
  const all = { ...good, onBattery: true, screenAsleep: true, pageHidden: true }
  assert.deepEqual([problems(all, "none").invalid.length, problems(all, "none").notes.length], [0, 3])
})

test("measures how much of the window is covered, without counting overlaps twice", () => {
  const box = (x: number, width: number) => ({ x, y: 0, width, height: 1000 })
  const s: Snapshot = {
    screenLocked: false, onBattery: false, lowPowerMode: false, cpuSpeedLimit: null,
    displays: [{ id: 1, main: true, hz: 60, asleep: false, box: box(-2000, 2000) }, { id: 2, main: false, hz: 120, asleep: false, box: box(0, 2000) }],
    windows: [{ pid: 5, layer: 0, box: box(0, 500) }, { pid: 6, layer: 0, box: box(0, 500) }, { pid: 9, layer: 0, box: box(0, 1000) }, { pid: 7, layer: 0, box: box(0, 1000) }],
  }
  const place = windowPlace(s, 9)!
  assert.deepEqual([place.coveredShare, place.display!.hz], [0.5, 120])
  assert.equal(windowPlace(s, 404), null)
})

test("a page rate that is not the display's rate is not valid", () => {
  assert.equal(rateProblem({ details: { displayIntervalMs: 1000 / 60 } }, good).length, 1)
  assert.equal(rateProblem({ details: { displayIntervalMs: 1000 / 119.9 } }, good).length, 0)
  assert.equal(rateProblem({ details: { displayIntervalMs: 1000 / 60 } }, { ...good, displayHz: null }).length, 0)
})
