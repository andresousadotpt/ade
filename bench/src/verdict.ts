import { readFileSync } from "node:fs"
import { summarise, type Summary } from "./stats.ts"

export type Mark = {
  title: string
  unit: string
  /** Which number is compared with the marks. `pooled` is worked out by the measurement itself. */
  judge: "p95" | "worst" | "pooled"
  better: "lower" | "higher"
  pass: number
  fail: number
}
export type Verdict = "pass" | "in between" | "fail" | "not valid" | "no mark" | "error"

export function readBudgets(path: string): Record<string, Mark> {
  const { marks } = JSON.parse(readFileSync(path, "utf8")) as { marks: Record<string, Mark> }
  for (const [id, m] of Object.entries(marks)) {
    const ordered = m.better === "lower" ? m.pass <= m.fail : m.better === "higher" && m.pass >= m.fail
    if (!Number.isFinite(m.pass) || !Number.isFinite(m.fail) || !ordered) {
      throw new Error(`budgets.json: the marks of ${id} make no sense`)
    }
  }
  return marks
}

/** Values are compared as measured, never after rounding for display. */
export function compare(value: number, mark: Mark): "pass" | "in between" | "fail" {
  if (!Number.isFinite(value)) return "fail"
  if (mark.better === "lower") return value <= mark.pass ? "pass" : value > mark.fail ? "fail" : "in between"
  return value >= mark.pass ? "pass" : value < mark.fail ? "fail" : "in between"
}

export type Measured = {
  /** Undefined only for measurements without a mark in the contract. */
  budget?: string
  title?: string
  unit?: string
  samples: number[]
  /** Needed when the mark is judged on `pooled`. */
  pooled?: number
  /** Runs that gave no number, for example because the result never appeared. Any one is a failure. */
  failedRuns?: string[]
  /** Problems that make the number itself wrong, whatever the machine was doing. */
  invalid?: string[]
  notes?: string[]
  details?: Record<string, unknown>
}

export type Result = Measured & {
  id: string
  title: string
  unit: string
  value: number | null
  judgedOn: string
  verdict: Verdict
  /** What the number alone says, kept even when the run is not valid. */
  numberSays: "pass" | "in between" | "fail" | "no mark" | "error"
  notValidBecause: string[]
  summary: Summary | null
}

export function judge(
  id: string, measured: Measured, marks: Record<string, Mark>, badConditions: string[] = [],
): Result {
  const mark = measured.budget ? marks[measured.budget] : undefined
  if (measured.budget && !mark) throw new Error(`budgets.json has no mark called ${measured.budget}`)
  const summary = measured.samples.length ? summarise(measured.samples, mark?.better) : null
  const failedRuns = measured.failedRuns ?? []
  const judgedOn = mark?.judge ?? "p95"
  const value = judgedOn === "pooled" ? measured.pooled ?? null
    : summary ? (judgedOn === "worst" ? summary.worst : summary.p95) : null

  let numberSays: Result["numberSays"]
  if (failedRuns.length) numberSays = "fail"
  else if (value === null) numberSays = "error"
  else numberSays = mark ? compare(value, mark) : "no mark"

  const notValidBecause = [...(measured.invalid ?? []), ...badConditions]
  return {
    ...measured, id, value, judgedOn, summary, numberSays, notValidBecause,
    title: measured.title ?? mark?.title ?? id,
    unit: measured.unit ?? mark?.unit ?? "",
    verdict: numberSays === "error" ? "error" : notValidBecause.length ? "not valid" : numberSays,
  }
}

/** 0 all pass, 1 any fail or error, 2 in between, 3 not valid. The most serious one wins. */
export function exitCode(results: Result[]): number {
  if (results.length === 0) return 1
  if (results.some((r) => r.verdict === "fail" || r.verdict === "error")) return 1
  if (results.some((r) => r.verdict === "not valid")) return 3
  if (results.some((r) => r.verdict === "in between")) return 2
  return 0
}
