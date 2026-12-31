import assert from "node:assert/strict"
import { test } from "node:test"
import { clean, cleanText, thisMac, type Private } from "../../src/privacy.ts"

const p: Private = { home: "/Users/maria", user: "maria", host: "Marias-Mac.local", temp: "/tmp/x9", repo: "/Users/maria/code/ade" }

test("removes names, paths and addresses", () => {
  const text = "spawn /Users/maria/code/ade/target/release/x failed, /Users/maria/.config, /Users/other/y, /tmp/x9/work, " +
    "/private/var/folders/kq/abc/T/z, maria on MARIAS-MAC at 192.168.0.12:80 or fe80::1 or 2001:db8:0:0:0:0:0:1, Marias-Mac.local"
  const out = cleanText(text, p)
  assert.doesNotMatch(out, /maria|other|192|fe80|2001|folders|x9/i)
  assert.match(out, /<repo>\/target\/release\/x/)
})
test("keeps what may be saved", () => {
  const text = "Apple M4 Pro (Mac16,11), 24 GB, macOS 26.5.1, 144 Hz, 2026-12-31 20:56:01, marianne, Rust std::io"
  assert.equal(cleanText(text, p), text)
})
test("cleans nested values and field names", () => {
  assert.deepEqual(clean({ a: [{ "maria's app": "/Users/maria/a" }], n: 1, z: null }, p), { a: [{ "<private>'s app": "~/a" }], n: 1, z: null })
})
test("works with the values of this computer", () => {
  const mac = thisMac()
  assert.doesNotMatch(cleanText(`${mac.home}/a ${mac.host} ${mac.user}`, mac), new RegExp(mac.user, "i"))
})
