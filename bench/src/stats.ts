// Statistics for small samples. Percentiles are never interpolated: each is a value that was really measured.

export type Summary = {
  n: number
  min: number
  median: number
  p95: number
  worst: number
  /** Distance between the 25th and 75th percentile. */
  iqr: number
  /** 95% confidence interval of the median. Null when there are too few runs to give that end. */
  medianInterval: [number | null, number | null]
  /** 95% confidence interval of the 95th percentile. */
  p95Interval: [number | null, number | null]
}

/** Nearest-rank percentile: the smallest value with at least `q` of the values at or below it. */
export function percentile(sorted: number[], q: number): number {
  if (sorted.length === 0) throw new Error("percentile of nothing")
  // The small correction stops 0.95 * 20 = 19.000000000000004 from becoming rank 20.
  const rank = Math.ceil(q * sorted.length - 1e-9)
  return sorted[Math.min(sorted.length, Math.max(1, rank)) - 1]!
}

/** P(at most k of n values fall below the true quantile q). */
function binomialAtMost(n: number, k: number, q: number): number {
  if (k < 0) return 0
  if (k >= n) return 1
  let logTerm = n * Math.log1p(-q)
  let sum = Math.exp(logTerm)
  for (let i = 1; i <= k; i++) {
    logTerm += Math.log((n - i + 1) / i) + Math.log(q) - Math.log1p(-q)
    sum += Math.exp(logTerm)
  }
  return Math.min(1, sum)
}

/**
 * Confidence interval of a quantile from the order of the values only, so it needs no assumption
 * about their distribution. It does assume that runs do not influence each other.
 */
export function quantileInterval(
  sorted: number[], q: number, confidence = 0.95,
): [number | null, number | null] {
  const n = sorted.length
  const tail = (1 - confidence) / 2
  let low: number | null = null
  for (let i = 1; i <= n; i++) {
    if (binomialAtMost(n, i - 1, q) <= tail) low = sorted[i - 1]!
    else break
  }
  let high: number | null = null
  for (let i = 1; i <= n; i++) {
    if (1 - binomialAtMost(n, i - 1, q) <= tail) { high = sorted[i - 1]!; break }
  }
  return [low, high]
}

export function summarise(values: number[], better: "lower" | "higher" = "lower"): Summary {
  if (values.length === 0) throw new Error("no values to summarise")
  if (values.some((v) => !Number.isFinite(v))) throw new Error("a value is not a finite number")
  const sorted = [...values].sort((a, b) => a - b)
  return {
    n: sorted.length,
    min: sorted[0]!,
    median: sorted.length % 2 ? sorted[(sorted.length - 1) / 2]!
      : (sorted[sorted.length / 2 - 1]! + sorted[sorted.length / 2]!) / 2,
    p95: percentile(sorted, 0.95),
    worst: better === "lower" ? sorted.at(-1)! : sorted[0]!,
    iqr: percentile(sorted, 0.75) - percentile(sorted, 0.25),
    medianInterval: quantileInterval(sorted, 0.5),
    p95Interval: quantileInterval(sorted, 0.95),
  }
}

/** Plain words on how far to trust the 95th percentile. */
export function p95Strength(s: Summary): string {
  const above = Math.round(100 * 0.95 ** s.n)
  if (s.p95Interval[1] === null) {
    return `Weak 95th percentile: ${s.n} runs. The chance that even the worst run is below the true value is ${above}%.`
  }
  const f = (v: number | null) => (v === null ? "?" : v.toFixed(1))
  return `The true 95th percentile is between ${f(s.p95Interval[0])} and ${f(s.p95Interval[1])} with 95% confidence.`
}

/** Frames expected and missed, from frame times and the display's real interval. */
export function countFrames(times: number[], intervalMs: number) {
  let expected = 0
  let missed = 0
  let longestMs = 0
  for (let i = 1; i < times.length; i++) {
    const gap = times[i]! - times[i - 1]!
    const slots = Math.max(1, Math.round(gap / intervalMs))
    expected += slots
    missed += slots - 1
    longestMs = Math.max(longestMs, gap)
  }
  return { expected, missed, longestMs }
}

/** The display interval that the page really gets, from frame times while nothing else happens. */
export function frameInterval(times: number[]): number {
  const gaps = times.slice(1).map((t, i) => t - times[i]!).filter((g) => g > 1).sort((a, b) => a - b)
  if (gaps.length < 30) throw new Error(`too few frames to find the display rate: ${gaps.length}`)
  // A missed frame can only make a gap longer, so a busy page moves the median up but not the lower quarter.
  // Then use the whole time: page times are rounded to 0.1 ms, and over many frames that disappears.
  const near = percentile(gaps, 0.25)
  const slots = gaps.reduce((n, g) => n + Math.max(1, Math.round(g / near)), 0)
  return (times.at(-1)! - times[0]!) / slots
}
