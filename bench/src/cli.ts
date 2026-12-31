import { accessSync, constants, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { createRequire } from "node:module"
import { tmpdir } from "node:os"
import { dirname, join, resolve } from "node:path"
import { parseArgs } from "node:util"
import { runBench, snapshot } from "./bench.ts"
import { seedData } from "./daemon.ts"
import { machine, MEASUREMENTS, type Config } from "./measure.ts"
import { clean, cleanText, thisMac } from "./privacy.ts"
import { markdown, type Head } from "./report.ts"
import { killGroupsNow, stopAll } from "./system.ts"
import { exitCode, readBudgets } from "./verdict.ts"

const here = resolve(import.meta.dirname, "..")
const root = resolve(here, "..")
const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    server: { type: "string", default: join(root, "target/release/ade-daemon") },
    app: { type: "string", default: join(root, "apps/desktop") },
    electron: { type: "string" },
    fake: { type: "boolean", default: false },
    faults: { type: "string" },
    runs: { type: "string", default: "20" },
    keys: { type: "string", default: "200" },
    drops: { type: "string", default: "100" },
    "memory-minutes": { type: "string", default: "10" },
    events: { type: "string", default: "50000" },
    out: { type: "string", default: join(here, "results") },
    help: { type: "boolean", short: "h", default: false },
  },
})

const names = Object.keys(MEASUREMENTS)
if (values.help) {
  console.log(`Usage: pnpm bench [${names.join("|")} ...] [options]

Without names, runs every measurement.

  --server <file>         ade-daemon program (default: target/release/ade-daemon)
  --app <folder>          Electron app (default: apps/desktop)
  --electron <file>       Electron program (default: the one the app has installed)
  --runs <n>              runs for each timed measurement (default 20)
  --keys <n>              keys to type (default 200)
  --drops <n>             forced drops (default 100)
  --memory-minutes <n>    minutes of load before memory is read (default 10)
  --events <n>            events in the large session (default 50000)
  --out <folder>          where results go (default: bench/results)
  --fake                  use the small fake app and server in test/fake
  --faults <json>         problems to add to the fake app

Exit code: 0 all pass, 1 any fail or error, 2 any in between, 3 any not valid.`)
  process.exit(0)
}
const stopWith = (message: string): never => { console.error(message); process.exit(1) }
const amount = (name: "runs" | "keys" | "drops" | "events" | "memory-minutes", least: number) => {
  const n = Number(values[name])
  return Number.isFinite(n) && n >= least ? n : stopWith(`--${name} must be a number of at least ${least}`)
}

const chosen = positionals.length ? positionals : names
for (const n of chosen) if (!names.includes(n)) stopWith(`There is no measurement "${n}". Choose from: ${names.join(", ")}`)

const server = values.fake ? join(here, "test/fake/server.ts") : resolve(values.server)
const appDir = values.fake ? join(here, "test/fake/app") : resolve(values.app)
try { accessSync(server, constants.X_OK) } catch { stopWith(`No server program at ${server}. Build it: cargo build --release`) }
if (!existsSync(join(appDir, "package.json"))) stopWith(`No app at ${appDir}.`)
const main = JSON.parse(readFileSync(join(appDir, "package.json"), "utf8")).main ?? "index.js"
if (!existsSync(join(appDir, main))) stopWith(`The app is not built: ${join(appDir, main)} does not exist.`)

function findElectron(): string {
  if (values.electron) return resolve(values.electron)
  const from = createRequire(join(values.fake ? here : appDir, "package.json"))
  try {
    const file = join(dirname(from.resolve("electron/package.json")), "dist/Electron.app/Contents/MacOS/Electron")
    accessSync(file, constants.X_OK)
    return file
  } catch { return stopWith("Electron is not installed. Run: pnpm exec install-electron, in the app's folder or, with --fake, in bench.") }
}

const work = mkdtempSync(join(tmpdir(), "ade-bench-"))
const config: Config = {
  server, seeded: join(work, "seeded"), work,
  app: { electron: findElectron(), dir: appDir, ...(values.faults ? { env: { FAKE_FAULTS: values.faults } } : {}) },
  runs: amount("runs", 1), keys: amount("keys", 1), drops: amount("drops", 1), memoryMinutes: amount("memory-minutes", 0.05),
  sessions: 20, updatesPerSecond: 200,
  log: (line) => console.error(line),
}

// Whatever happens, leave nothing running and no temporary data.
let leaving = false
async function leave(code: number): Promise<never> {
  if (!leaving) {
    leaving = true
    await stopAll().catch(() => {})
    rmSync(work, { recursive: true, force: true })
    process.exit(code)
  }
  return new Promise(() => {})
}
for (const s of ["SIGINT", "SIGTERM", "SIGHUP"] as const) process.on(s, () => { void leave(130) })
process.on("exit", killGroupsNow)
process.on("uncaughtException", (e) => { console.error(e); void leave(1) })
process.on("unhandledRejection", (e) => { console.error(e); void leave(1) })

const marks = readBudgets(join(here, "budgets.json"))
const events = amount("events", 1000)
const extraInvalid = [
  ...(appDir === join(here, "test/fake/app") ? ["this is the fake app"] : []),
  ...(server === join(here, "test/fake/server.ts") ? ["this is the fake server"] : []),
  ...(/\/debug\//.test(server) ? ["the server is a debug build"] : []),
  ...(events < 50_000 ? [`the large session has only ${events} events`] : []),
]
config.log(`Making data: ${config.sessions} sessions, ${events} events in the largest`)
mkdirSync(config.seeded, { recursive: true })
await seedData(server, config.seeded, config.sessions, events)

const { displays } = await snapshot()
const head: Head = { date: new Date().toISOString().slice(0, 16).replace("T", " "), machine: await machine(), displays: displays.map(({ hz, main: isMain }) => ({ hz, main: isMain })) }
// Chosen one by one, so that a new setting with a path in it is not saved by accident.
const settings = {
  fake: values.fake, events, runs: config.runs, keys: config.keys, drops: config.drops,
  memoryMinutes: config.memoryMinutes, sessions: config.sessions, updatesPerSecond: config.updatesPerSecond,
}
const outcomes = await runBench(config, chosen, marks, extraInvalid)

const mac = thisMac()
const table = cleanText(markdown(head, outcomes, marks), mac)
const base = join(resolve(values.out), head.date.replace(/[ :]/g, "-"))
mkdirSync(resolve(values.out), { recursive: true })
let file = base
for (let i = 2; existsSync(`${file}.json`); i++) file = `${base}-${i}`
writeFileSync(`${file}.json`, `${JSON.stringify(clean({ ...head, settings, marks, outcomes }, mac), null, 2)}\n`)
writeFileSync(`${file}.md`, table)
console.log(table)
console.log(`Saved ${file}.json and .md`)
await leave(exitCode(outcomes.map((o) => o.result)))
