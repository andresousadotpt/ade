// Finds blank areas in screenshots. Reads the 8-bit PNG files that Chromium makes, without a dependency.
import { inflateSync } from "node:zlib"

export type Image = { width: number; height: number; channels: number; data: Buffer }

export function readPng(file: Buffer): Image {
  let width = 0, height = 0, channels = 0
  const parts: Buffer[] = []
  for (let at = 8; at < file.length;) {
    const length = file.readUInt32BE(at)
    const type = file.toString("latin1", at + 4, at + 8)
    const body = file.subarray(at + 8, at + 8 + length)
    if (type === "IHDR") {
      width = body.readUInt32BE(0); height = body.readUInt32BE(4)
      channels = body[9] === 2 ? 3 : body[9] === 6 ? 4 : 0
      if (body[8] !== 8 || !channels || body[12] !== 0) throw new Error("unexpected kind of PNG")
    }
    if (type === "IDAT") parts.push(body)
    at += 12 + length
  }
  const raw = inflateSync(Buffer.concat(parts))
  const stride = width * channels
  const data = Buffer.alloc(stride * height)
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)]!
    for (let x = 0; x < stride; x++) {
      const at = y * stride + x
      const left = x >= channels ? data[at - channels]! : 0
      const up = y ? data[at - stride]! : 0
      const corner = y && x >= channels ? data[at - stride - channels]! : 0
      let add = 0
      if (filter === 1) add = left
      else if (filter === 2) add = up
      else if (filter === 3) add = (left + up) >> 1
      else if (filter === 4) {
        const p = left + up - corner
        const [a, b, c] = [Math.abs(p - left), Math.abs(p - up), Math.abs(p - corner)]
        add = a <= b && a <= c ? left : b <= c ? up : corner
      }
      data[at] = raw[y * (stride + 1) + 1 + x]! + add
    }
  }
  return { width, height, channels, data }
}

/** Height of the tallest band without any detail inside a box, in image pixels. */
export function tallestBlank(img: Image, box: { x: number; y: number; width: number; height: number }): number {
  const x0 = Math.max(0, Math.ceil(box.x)), x1 = Math.min(img.width, Math.floor(box.x + box.width))
  const y0 = Math.max(0, Math.ceil(box.y)), y1 = Math.min(img.height, Math.floor(box.y + box.height))
  let run = 0, tallest = 0
  for (let y = y0; y < y1; y++) {
    const first = (y * img.width + x0) * img.channels
    let plain = true
    for (let x = x0; plain && x < x1; x++) for (let c = 0; c < 3; c++) {
      if (Math.abs(img.data[(y * img.width + x) * img.channels + c]! - img.data[first + c]!) > 6) { plain = false; break }
    }
    run = plain ? run + 1 : 0
    tallest = Math.max(tallest, run)
  }
  return tallest
}
