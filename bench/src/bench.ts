// Runs measurements one after another and turns them into results.
import { spawn } from "node:child_process"
import { mkdirSync, rmSync } from "node:fs"
import { join } from "node:path"
import type { App } from "./app.ts"
import { LIMITS, problems, snapshot, Watch, type Conditions } from "./conditions.ts"
import { MEASUREMENTS, type Config } from "./measure.ts"
import { stopAll } from "./system.ts"
import { judge, type Mark, type Result } from "./verdict.ts"

export type Outcome = { result: Result; conditions: Conditions | null; measurement: string }

export async function runBench(
  config: Config, names: string[], marks: Record<string, Mark>, extraInvalid: string[] = [],
): Promise<Outcome[]> {
  // Stops the display from going to sleep during the run, and ends with this process.
  const awake = spawn("/usr/bin/caffeinate", ["-d", "-i", "-w", String(process.pid)], { stdio: "ignore" })
  awake.on("error", () => {})
  const outcomes: Outcome[] = []
  try {
    for (const name of names) {
      const m = MEASUREMENTS[name]!
      config.log(`${m.title} ...`)
      let app: App | null = null
      let seenOrigin: string | null = null
      const watch = new Watch(() => app)
      const folder = join(config.work, name)
      mkdirSync(folder, { recursive: true })
      let conditions: Conditions | null = null
      const showBusy = () => {
        if (conditions && conditions.otherLoadShare > LIMITS.otherLoadNote) config.log(`  Busiest other programs (not saved): ${watch.busiest.join(", ")}`)
      }
      const finish = (id: string, measured: Parameters<typeof judge>[1]) => {
        const found = conditions ? problems(conditions, m.needs) : { invalid: ["the state of the machine is unknown"], notes: [] }
        const wrongPage = seenOrigin && !seenOrigin.startsWith("app:") ? [`the page came from ${seenOrigin}, not from a build`] : []
        // Memory and drops are one long run each, whatever this setting is.
        const few = config.runs < 20 && m.needs !== "none" && name !== "memory" ? [`only ${config.runs} runs, and at least 20 are needed`] : []
        const result = judge(id, { ...measured, notes: [...measured.notes ?? [], ...found.notes.map((n) => `Does not spoil this result: ${n}.`)] }, marks,
          [...found.invalid, ...wrongPage, ...extraInvalid, ...few, ...rateProblem(measured, conditions)])
        outcomes.push({ result, conditions, measurement: name })
        config.log(`  ${result.title}: ${result.verdict}${result.value === null ? "" : ` (${result.value.toFixed(1)} ${result.unit})`}`)
      }
      try {
        await watch.begin()
        const measured = await m.run({
          config, watch, folder,
          setApp: (next) => {
            app = next
            next?.cdp.call(() => location.protocol).then((o) => { seenOrigin = o }, () => {})
          },
        })
        conditions = await watch.end()
        showBusy()
        for (const [id, one] of Object.entries(measured)) finish(id, one)
      } catch (error) {
        watch.cancel()
        conditions ??= await watch.end().catch(() => null)
        finish(name, { title: m.title, unit: "", samples: [], notes: [error instanceof Error ? error.message : String(error)] })
      } finally {
        watch.cancel()
        await stopAll()
        rmSync(folder, { recursive: true, force: true })
      }
    }
  } finally { awake.kill() }
  return outcomes
}

/** Frames are counted against the rate that the page gets, so that rate must be the display's. */
export function rateProblem(measured: { details?: Record<string, unknown> }, c: Conditions | null): string[] {
  const interval = measured.details?.displayIntervalMs
  if (typeof interval !== "number" || !c?.displayHz) return []
  const hz = 1000 / interval
  return Math.abs(hz / c.displayHz - 1) > 0.05
    ? [`the page got ${hz.toFixed(0)} frames a second on a display set to ${c.displayHz.toFixed(0)} Hz`] : []
}
export { snapshot }
