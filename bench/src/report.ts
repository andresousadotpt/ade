import { p95Strength } from "./stats.ts"
import type { Outcome } from "./bench.ts"
import type { Mark, Result } from "./verdict.ts"

const number = (v: number | null | undefined, unit = "") =>
  v === null || v === undefined ? "none" : `${Number.isInteger(v) ? v : v.toFixed(unit === "%" ? 2 : 1)}${unit ? (unit === "%" ? "%" : ` ${unit}`) : ""}`
const cell = (s: string) => s.replaceAll("|", "\\|").replaceAll("\n", " ")

function verdict(r: Result): string {
  return r.verdict === "not valid" ? `**not valid** (the number says ${r.numberSays})` : r.verdict === "fail" || r.verdict === "error" ? `**${r.verdict}**` : r.verdict
}

export type Head = {
  date: string; machine: { model: string; chip: string; memoryGB: number; macOS: string }
  displays: { hz: number; main: boolean }[]
}

export function markdown(head: Head, outcomes: Outcome[], marks: Record<string, Mark>): string {
  const lines = [
    `# Speed test, ${head.date}`, "",
    `${head.machine.chip} (${head.machine.model}), ${head.machine.memoryGB} GB, macOS ${head.machine.macOS}. ` +
    `Displays: ${head.displays.map((d) => `${d.hz ? `${Math.round(d.hz)} Hz` : "unknown rate"}${d.main ? " (main)" : ""}`).join(", ") || "none"}.`, "",
    "| Measure | Result | Judged value | Median | p95 | Worst | Middle half spread | Runs | Pass | Fail |",
    "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
  ]
  for (const { result: r } of outcomes) {
    const s = r.summary, m = r.budget ? marks[r.budget] : undefined
    const sign = m?.better === "higher" ? ["≥ ", "< "] : ["≤ ", "> "]
    const p95 = m?.better === "higher" ? "n/a" : number(s?.p95, r.unit)
    lines.push(`| ${[
      cell(r.title), verdict(r), `${number(r.value, r.unit)}${r.value === null ? "" : ` (${r.judgedOn})`}`,
      number(s?.median, r.unit), p95, number(s?.worst, r.unit), number(s?.iqr, r.unit), String(s?.n ?? 0),
      m ? sign[0] + number(m.pass, r.unit) : "no mark", m ? sign[1] + number(m.fail, r.unit) : "no mark",
    ].join(" | ")} |`)
  }
  // What spoils every result is said once.
  const lists = outcomes.map((o) => o.result.notValidBecause)
  const everywhere = lists.length > 1 ? (lists[0] ?? []).filter((n) => lists.every((l) => l.includes(n))) : []
  if (everywhere.length) lines.push("", `**No result is valid**, because ${everywhere.join(", and ")}.`)
  lines.push("", "## Notes")
  for (const { result: r } of outcomes) {
    const failed = r.failedRuns ?? []
    const notes = [
      ...r.notValidBecause.filter((n) => !everywhere.includes(n)).map((n) => `Not valid: ${n}.`),
      ...[...new Set(failed)].slice(0, 5).map((n) => `Failed: ${n}.`),
      ...(failed.length > 5 ? [`${failed.length} failures in total.`] : []),
      ...r.notes ?? [],
      ...(r.judgedOn === "p95" && r.summary ? [p95Strength(r.summary)] : []),
    ]
    if (notes.length) lines.push("", `**${r.title}**`, "", ...notes.map((n) => `- ${cell(n)}`))
  }
  return `${lines.join("\n")}\n`
}
