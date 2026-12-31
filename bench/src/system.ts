// Processes and macOS state. Uses only programs that come with macOS.
import { execFile, spawn, type ChildProcess } from "node:child_process"
import { mkdtempSync, readFileSync, rmSync } from "node:fs"
import { cpus, tmpdir } from "node:os"
import { join } from "node:path"
import { promisify } from "node:util"

const run = promisify(execFile)
export const sleep = (ms: number) => new Promise<void>((done) => setTimeout(done, ms))

export async function until<T>(
  what: string, timeoutMs: number, check: () => T | undefined | false | null | Promise<T | undefined | false | null>,
  everyMs = 20,
): Promise<T> {
  const end = performance.now() + timeoutMs
  for (;;) {
    const value = await check()
    if (value) return value
    if (performance.now() > end) throw new Error(`timed out after ${timeoutMs} ms: ${what}`)
    await sleep(everyMs)
  }
}

export type Proc = { pid: number; ppid: number; cpuSeconds: number; command: string }

function cpuTime(text: string): number {
  // [days-][hours:]minutes:seconds.hundredths
  const [days, clock] = text.includes("-") ? text.split("-") as [string, string] : ["0", text]
  return clock.split(":").reduce((sum, part) => sum * 60 + Number(part), 0) + Number(days) * 86400
}

/** `args` is read only to find processes by our own temporary folder. It is never saved. */
export async function processes(withArgs = false): Promise<Proc[]> {
  const { stdout } = await run("/bin/ps", ["-Axo", `pid=,ppid=,time=,${withArgs ? "args" : "comm"}=`],
    { maxBuffer: 1 << 26 })
  return stdout.split("\n").flatMap((line) => {
    const m = /^\s*(\d+)\s+(\d+)\s+(\S+)\s+(.*)$/.exec(line)
    return m ? [{ pid: Number(m[1]), ppid: Number(m[2]), cpuSeconds: cpuTime(m[3]!), command: m[4]! }] : []
  })
}

/** The process, everything below it, and helpers that were handed to launchd but use our data folder. */
export function family(all: Proc[], root: number, ownFolder?: string): number[] {
  const found = new Set([root])
  if (ownFolder) for (const p of all) if (p.command.includes(ownFolder)) found.add(p.pid)
  for (let grew = true; grew;) {
    grew = false
    for (const p of all) if (found.has(p.ppid) && !found.has(p.pid)) { found.add(p.pid); grew = true }
  }
  return [...found]
}

export type Started = { child: ChildProcess; ownFolder?: string; stderr: () => string }
/** Everything that must not outlive us. */
const running = new Set<Started>()

export function start(cmd: string, args: string[], env: Record<string, string | undefined>, ownFolder?: string): Started {
  const child = spawn(cmd, args, { detached: true, stdio: ["ignore", "pipe", "pipe"], env })
  let stderr = ""
  child.stderr!.on("data", (d: Buffer) => { stderr = (stderr + d.toString()).slice(-8000) })
  child.on("error", (e) => { stderr += `\n${e.message}` })
  const started = { child, ownFolder, stderr: () => stderr }
  running.add(started)
  return started
}

const alive = (pid: number) => { try { process.kill(pid, 0); return true } catch { return false } }
const signal = (pid: number, s: NodeJS.Signals) => { try { process.kill(pid, s) } catch { /* already gone */ } }
export const hasEnded = (s: Started) => s.child.pid === undefined || s.child.exitCode !== null || s.child.signalCode !== null

export async function familyOf(s: Started): Promise<number[]> {
  // A pid that has ended may already belong to somebody else's program.
  return family(await processes(true), hasEnded(s) ? -1 : s.child.pid!, s.ownFolder)
    .filter((pid) => pid > 0 && pid !== process.pid)
}

/** Everything we started and that still runs, with ourselves. */
export async function ourPids(): Promise<Set<number>> {
  const all = await processes(true)
  const roots = [...running]
  return new Set([process.pid, ...family(all, process.pid),
    ...roots.flatMap((s) => family(all, hasEnded(s) ? -1 : s.child.pid!, s.ownFolder))])
}

/** Asks nicely, then kills. Covers children that left the process group, such as shells in terminals. */
export async function stop(s: Started, graceMs = 3000): Promise<void> {
  const pids = await familyOf(s)
  if (!hasEnded(s)) signal(s.child.pid!, "SIGTERM")
  const end = performance.now() + graceMs
  while (pids.some(alive) && performance.now() < end) await sleep(50)
  for (const pid of pids) if (alive(pid)) signal(pid, "SIGKILL")
  await until("processes to end", 5000, () => !pids.some(alive))
  running.delete(s)
}

export async function stopAll(): Promise<void> {
  await Promise.allSettled([...running].map((s) => stop(s, 1000)))
}

/** Last resort when Node itself is ending and cannot wait. */
export function killGroupsNow(): void {
  for (const { child } of running) if (child.pid) try { process.kill(-child.pid, "SIGKILL") } catch { /* gone */ }
}

/**
 * Bytes of macOS memory footprint for these processes together. `footprint` counts memory that
 * several of the given processes share once, which adding up per-process numbers does not.
 */
export async function footprint(pids: number[]): Promise<{ totalBytes: number; perProcess: Record<string, number> }> {
  const dir = mkdtempSync(join(tmpdir(), "ade-footprint-"))
  try {
    const file = join(dir, "out.json")
    await run("/usr/bin/footprint", ["-j", file, ...pids.flatMap((p) => ["-p", String(p)])], { maxBuffer: 1 << 26 })
    return readFootprint(JSON.parse(readFileSync(file, "utf8")), pids)
  } finally { rmSync(dir, { recursive: true, force: true }) }
}

type FootprintFile = { "total footprint": number; processes: { pid: number; name: string; footprint: number }[] }
export function readFootprint(data: FootprintFile, pids: number[]) {
  const seen = data.processes.map((p) => p.pid)
  const missing = pids.filter((p) => !seen.includes(p))
  if (missing.length) throw new Error(`footprint did not report ${missing.length} of ${pids.length} processes`)
  if (!(data["total footprint"] > 0)) throw new Error("footprint gave no total")
  return {
    totalBytes: data["total footprint"],
    perProcess: Object.fromEntries(data.processes.map((p) => [`${p.name} (${p.pid})`, p.footprint])),
  }
}

/** CPU seconds used between two process lists, split into ours, the system's drawing, and all others. */
export function cpuUse(before: Proc[], after: Proc[], ours: Set<number>) {
  const was = new Map(before.map((p) => [p.pid, p.cpuSeconds]))
  let own = 0, windowServer = 0, others = 0
  const top: { command: string; seconds: number }[] = []
  for (const p of after) {
    // A process that started in between counts from zero.
    const used = Math.max(0, p.cpuSeconds - (was.get(p.pid) ?? 0))
    if (ours.has(p.pid)) own += used
    else if (p.command.endsWith("/WindowServer")) windowServer += used
    else {
      others += used
      if (used > 0) top.push({ command: p.command.split("/").at(-1)!, seconds: used })
    }
  }
  top.sort((a, b) => b.seconds - a.seconds)
  return { own, windowServer, others, top: top.slice(0, 5) }
}
export const cores = cpus().length
export { run }
