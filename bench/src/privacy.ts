// The repository is public, so nothing that is saved may identify the user or the computer.
// Results are built without such data. This is the second barrier, mainly for error messages.
import { homedir, hostname, tmpdir, userInfo } from "node:os"
import { resolve } from "node:path"

export type Private = { home: string; user: string; host: string; temp: string; repo: string }
export const thisMac = (): Private => ({
  home: homedir(), user: userInfo().username, host: hostname(), temp: tmpdir(), repo: resolve(import.meta.dirname, "../.."),
})

const literal = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")

export function cleanText(text: string, p: Private): string {
  let out = text
  // Longest first, because the repository is inside the home folder.
  for (const [path, name] of [[p.repo, "<repo>"], [p.temp, "<temp>"], [p.home, "~"]] as const) {
    if (path.length > 1) out = out.replaceAll(path, name)
  }
  out = out
    .replace(/\/(Users|home)\/[^/\s"')]+/g, "~")
    .replace(/(\/private)?\/var\/folders\/[^\s"')]+/g, "<temp>")
    .replace(/\b\d{1,3}(\.\d{1,3}){3}\b/g, "<address>")
    .replace(/(?<![\w:])(?:[0-9a-f]{1,4}(?::[0-9a-f]{1,4}){7}|(?:[0-9a-f]{1,4}(?::[0-9a-f]{1,4})*)?::(?:[0-9a-f]{1,4}(?::[0-9a-f]{1,4})*)?)(?![\w:])/gi, "<address>")
  for (const name of new Set([p.host, p.host.split(".")[0]!, p.user])) {
    if (name.length > 1) out = out.replace(new RegExp(`(?<![\\p{L}\\p{N}])${literal(name)}(?![\\p{L}\\p{N}])`, "giu"), "<private>")
  }
  return out
}

/** Cleans every string in a value, names of fields included. */
export function clean<T>(value: T, p: Private): T {
  if (typeof value === "string") return cleanText(value, p) as T
  if (Array.isArray(value)) return value.map((v) => clean(v, p)) as T
  if (value && typeof value === "object") {
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [cleanText(k, p), clean(v, p)])) as T
  }
  return value
}
