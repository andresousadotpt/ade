import assert from "node:assert/strict"
import { test } from "node:test"
import { countFrames, frameInterval, p95Strength, percentile, quantileInterval, summarise } from "../../src/stats.ts"

const upTo = (n: number) => Array.from({ length: n }, (_, i) => i + 1)

test("percentiles are real values, by nearest rank", () => {
  assert.equal(percentile(upTo(20), 0.95), 19) // 0.95 * 20 is slightly over 19 in floating point
  assert.equal(percentile(upTo(100), 0.95), 95)
  assert.equal(percentile([7], 0.95), 7)
  assert.equal(percentile([1, 2], 0.95), 2)
  assert.throws(() => percentile([], 0.95))
})

test("summary does not depend on order, and knows which end is worst", () => {
  const s = summarise([5, 1, 4, 2, 3])
  assert.deepEqual([s.n, s.min, s.median, s.p95, s.worst, s.iqr], [5, 1, 3, 5, 5, 2])
  assert.equal(summarise([1, 2, 3, 4]).median, 2.5)
  assert.equal(summarise([99, 97, 98], "higher").worst, 97)
  assert.throws(() => summarise([]))
  assert.throws(() => summarise([1, NaN]))
})

test("confidence intervals match known order statistics", () => {
  // For 20 values, the 95% interval of the median runs from the 6th to the 15th value.
  assert.deepEqual(quantileInterval(upTo(20), 0.5), [6, 15])
  // With 20 values nothing bounds the 95th percentile from above. 0.95^72 is the first below 0.025.
  assert.equal(quantileInterval(upTo(20), 0.95)[1], null)
  assert.equal(quantileInterval(upTo(71), 0.95)[1], null)
  assert.equal(quantileInterval(upTo(72), 0.95)[1], 72)
})

test("says how weak a 95th percentile is", () => {
  assert.match(p95Strength(summarise(upTo(20))), /Weak.*20 runs.*36%/)
  assert.match(p95Strength(summarise(upTo(200))), /between 18\d\.0 and 19\d\.0/)
})

test("counts missed frames at any display rate", () => {
  const at = (hz: number, skip: number[]) => upTo(121).filter((i) => !skip.includes(i)).map((i) => i * 1000 / hz)
  for (const hz of [60, 100, 120, 144]) {
    assert.deepEqual({ ...countFrames(at(hz, []), 1000 / hz), longestMs: 0 }, { expected: 120, missed: 0, longestMs: 0 })
    const three = countFrames(at(hz, [10, 50, 51]), 1000 / hz)
    assert.deepEqual([three.expected, three.missed], [120, 3])
    assert.ok(Math.abs(three.longestMs - 3000 / hz) < 1e-6)
  }
})

test("a steady 60 frames a second on a 120 Hz display is half missed, not perfect", () => {
  const { expected, missed } = countFrames(upTo(61).map((i) => i * 1000 / 60), 1000 / 120)
  assert.deepEqual([expected, missed], [120, 60])
})

test("finds the display interval in spite of missed frames and small errors", () => {
  let t = 0
  const times = upTo(200).map((i) => (t += (i % 10 === 0 ? 2 : 1) * 1000 / 120 + (i % 2 ? 0.05 : -0.05)))
  assert.ok(Math.abs(frameInterval(times) - 1000 / 120) < 0.005)
  assert.throws(() => frameInterval([1, 2, 3]), /too few/)
})
