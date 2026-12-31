// Proves that each measurement notices the problem it exists for. Adds one known problem at a time to the fake app.
import assert from "node:assert/strict"
import { mkdirSync, mkdtempSync, rmSync } from "node:fs"
import { createRequire } from "node:module"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import { after, before, test } from "node:test"
import { runBench } from "../../src/bench.ts"
import { seedData } from "../../src/daemon.ts"
import type { Config } from "../../src/measure.ts"
import { killGroupsNow, processes, stopAll } from "../../src/system.ts"
import { readBudgets, type Result } from "../../src/verdict.ts"

const root = join(import.meta.dirname, "../..")
const marks = readBudgets(join(root, "budgets.json"))
const work = mkdtempSync(join(tmpdir(), "ade-bench-test-"))
const server = join(import.meta.dirname, "server.ts")
const electron = join(dirname(createRequire(import.meta.url).resolve("electron/package.json")), "dist/Electron.app/Contents/MacOS/Electron")

before(async () => {
  mkdirSync(join(work, "seeded"))
  await seedData(server, join(work, "seeded"), 20, 5000)
})
process.on("exit", killGroupsNow)
after(async () => {
  await stopAll()
  const left = (await processes(true)).filter((p) => p.command.includes(work))
  rmSync(work, { recursive: true, force: true })
  assert.deepEqual(left.map((p) => p.pid), [], "processes were left running")
})

async function bench(name: string, faults: object = {}, settings: Partial<Config> = {}): Promise<Record<string, Result>> {
  const config: Config = {
    server, seeded: join(work, "seeded"), work, runs: 4, keys: 30, drops: 6, memoryMinutes: 0.05, sessions: 20, updatesPerSecond: 200,
    app: { electron, dir: join(import.meta.dirname, "app"), env: { FAKE_FAULTS: JSON.stringify(faults) } }, log: () => {}, ...settings,
  }
  const outcomes = await runBench(config, [name], marks)
  return Object.fromEntries(outcomes.map((o) => [o.result.id, o.result]))
}
// The tests look at `numberSays`, because the machine may be locked or busy while they run, which makes the verdict "not valid".
const show = (r: Result | undefined) => JSON.stringify({ ...r, samples: undefined })

test("key to screen: a 60 ms delay is seen as about 60 ms", async (t) => {
  const { keyToScreen: clean } = await bench("key")
  const { keyToScreen: slow } = await bench("key", { keyDelayMs: 60 })
  const added = slow!.summary!.median - clean!.summary!.median
  t.diagnostic(`median ${clean!.summary!.median.toFixed(1)} ms, with fault ${slow!.summary!.median.toFixed(1)} ms, difference ${added.toFixed(1)} ms`)
  assert.equal(clean!.numberSays, "pass", show(clean))
  assert.equal(slow!.numberSays, "fail", show(slow))
  assert.ok(added > 50 && added < 75, `${added}`)
})

test("new text to screen: an 80 ms delay is seen as about 80 ms", async (t) => {
  const { textToScreen: clean } = await bench("text")
  const { textToScreen: slow } = await bench("text", { textDelayMs: 80 })
  const added = slow!.summary!.median - clean!.summary!.median
  t.diagnostic(`median ${clean!.summary!.median.toFixed(1)} ms, with fault ${slow!.summary!.median.toFixed(1)} ms, difference ${added.toFixed(1)} ms`)
  assert.deepEqual(clean!.failedRuns, [])
  assert.ok(added > 70 && added < 95, `${added}`)
})

test("frames: slow page work fails even though the screen itself keeps scrolling", async (t) => {
  const { framesOnTime: clean } = await bench("frames")
  const { framesOnTime: slow } = await bench("frames", { scrollBusyMs: 40 })
  t.diagnostic(`clean ${JSON.stringify(clean!.details)}`)
  t.diagnostic(`slow ${JSON.stringify(slow!.details)}`)
  assert.ok(clean!.value! > 97, show(clean))
  assert.equal(slow!.numberSays, "fail", show(slow))
  assert.ok((slow!.details as any).screenOnTime > (slow!.details as any).pageOnTime + 20, "the trace should show smoother scrolling than the page")
})

test("blank areas and rows in the page", async (t) => {
  const clean = await bench("blank")
  const late = await bench("blank", { blankMs: 400 })
  const many = await bench("blank", { extraRows: 100 })
  t.diagnostic(`clean ${show(clean.blankWhileScrolling)}`)
  t.diagnostic(`late ${show(late.blankWhileScrolling)}`)
  assert.equal(clean.blankWhileScrolling!.summary!.worst, 0)
  assert.ok(late.blankWhileScrolling!.summary!.worst > 100)
  assert.ok((late.blankWhileScrolling!.details as any).blankPictures > 0, "the pictures should show it too")
  assert.equal(clean.rowsInPage!.numberSays, "pass", show(clean.rowsInPage))
  assert.equal(many.rowsInPage!.numberSays, "fail", show(many.rowsInPage))
})

test("switching and diff: added delays are seen", async (t) => {
  const { switchSession: a } = await bench("switch")
  const { switchSession: b } = await bench("switch", { switchDelayMs: 250 })
  const { diff: c } = await bench("diff")
  const { diff: d } = await bench("diff", { diffDelayMs: 600 })
  t.diagnostic(`switch ${a!.summary!.median.toFixed(1)} and ${b!.summary!.median.toFixed(1)} ms, diff ${c!.summary!.median.toFixed(1)} and ${d!.summary!.median.toFixed(1)} ms`)
  assert.deepEqual([a, b, c, d].map((r) => r!.numberSays), ["pass", "fail", "pass", "fail"], [a, b, c, d].map(show).join("\n"))
  assert.ok(Math.abs(b!.summary!.median - a!.summary!.median - 250) < 20)
  assert.ok(Math.abs(d!.summary!.median - c!.summary!.median - 600) < 30)
})

test("cold start: an added 2 s is seen", async (t) => {
  const { coldStart: clean } = await bench("cold", {}, { runs: 3 })
  const { coldStart: slow } = await bench("cold", { startDelayMs: 2000 }, { runs: 3 })
  t.diagnostic(`median ${clean!.summary!.median.toFixed(0)} and ${slow!.summary!.median.toFixed(0)} ms`)
  assert.equal(clean!.numberSays, "pass", show(clean))
  assert.equal(slow!.numberSays, "fail", show(slow))
  assert.ok(Math.abs(slow!.summary!.median - clean!.summary!.median - 2000) < 200)
})

test("memory: 700 MB more in the page is seen", async (t) => {
  const clean = await bench("memory")
  const heavy = await bench("memory", { memoryMB: 700 })
  const added = heavy.desktopMemory!.value! - clean.desktopMemory!.value!
  t.diagnostic(`desktop ${clean.desktopMemory!.value!.toFixed(0)} and ${heavy.desktopMemory!.value!.toFixed(0)} MB, server ${clean.serverMemory!.value!.toFixed(0)} MB`)
  assert.equal(clean.desktopMemory!.numberSays, "pass", show(clean.desktopMemory))
  assert.equal(heavy.desktopMemory!.numberSays, "fail", show(heavy.desktopMemory))
  assert.ok(added > 600 && added < 800, `${added}`)
})
test("memory: 400 MB more in the server is seen", async () => {
  process.env.FAKE_SERVER_EXTRA_MB = "400"
  try {
    const { serverMemory } = await bench("memory")
    assert.equal(serverMemory!.numberSays, "fail", show(serverMemory))
  } finally { delete process.env.FAKE_SERVER_EXTRA_MB }
})

test("drops: nothing lost gives 0", async (t) => {
  const { forcedDrops: r } = await bench("drops")
  t.diagnostic(show(r))
  assert.equal(r!.numberSays, "pass", show(r))
  assert.ok((r!.details as any).rowsChecked >= 4)
})
for (const [fault, honest] of [["loseEvent", "gaps"], ["repeatEvent", "duplicates"]] as const) {
  test(`drops: ${fault} is found by the app's counter`, async () => {
    const { forcedDrops: r } = await bench("drops", { [fault]: "counted" })
    assert.equal(r!.numberSays, "fail", show(r))
    assert.equal((r!.details as any)[honest], 1)
  })
  test(`drops: ${fault} is found from the row text when the counters say 0`, async (t) => {
    const { forcedDrops: r } = await bench("drops", { [fault]: "hidden" })
    t.diagnostic(r!.notes!.join(" / "))
    assert.equal(r!.numberSays, "fail", show(r))
    assert.deepEqual([(r!.details as any).gaps, (r!.details as any).duplicates, (r!.details as any).wrongRows], [0, 0, 1])
  })
}
