// A QR code for a short text: bytes, versions 1 to 10, error correction M (15% may be unreadable).
// Follows ISO/IEC 18004. Small enough to keep here, so that the app needs no package for one picture.

/** For versions 1 to 10: check bytes in each block, and the number of blocks. */
const CHECK = [10, 16, 26, 18, 24, 16, 18, 22, 22, 26];
const BLOCKS = [1, 1, 1, 2, 2, 4, 4, 4, 5, 5];
/** Modules for data and check bytes. */
const ROOM = [208, 359, 567, 807, 1079, 1383, 1568, 1936, 2336, 2768];
/** Where the small squares are. Version 1 has none. */
const SQUARES = [[], [6, 18], [6, 22], [6, 26], [6, 30], [6, 34], [6, 22, 38], [6, 24, 42], [6, 26, 46], [6, 28, 50]];

const MASKS: ((x: number, y: number) => boolean)[] = [
  (x, y) => (x + y) % 2 === 0,
  (_, y) => y % 2 === 0,
  (x) => x % 3 === 0,
  (x, y) => (x + y) % 3 === 0,
  (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0,
  (x, y) => ((x * y) % 2) + ((x * y) % 3) === 0,
  (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2 === 0,
  (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2 === 0,
];

/** Multiplies in the field that the check bytes use. */
function multiply(a: number, b: number): number {
  let result = 0;
  for (let i = 7; i >= 0; i--) result = (result << 1) ^ ((result >>> 7) * 0x11d) ^ (((b >>> i) & 1) * a);
  return result;
}

function checkBytes(data: number[], count: number): number[] {
  const divisor = new Array<number>(count - 1).fill(0).concat(1);
  for (let i = 0, root = 1; i < count; i++, root = multiply(root, 2)) {
    for (let j = 0; j < count; j++) divisor[j] = multiply(divisor[j]!, root) ^ (divisor[j + 1] ?? 0);
  }
  const rest = new Array<number>(count).fill(0);
  for (const byte of data) {
    const factor = byte ^ rest.shift()!;
    rest.push(0);
    divisor.forEach((d, i) => (rest[i]! ^= multiply(d, factor)));
  }
  return rest;
}

/** The remainder that protects the format and the version number. */
function protect(value: number, length: number, divisor: number): number {
  let rest = value << length;
  for (let i = 31 - Math.clz32(rest); i >= length; i--) if ((rest >>> i) & 1) rest ^= divisor << (i - length);
  return (value << length) | rest;
}

const dataBytes = (version: number) => Math.floor(ROOM[version - 1]! / 8) - CHECK[version - 1]! * BLOCKS[version - 1]!;

/** Text as bytes, in the order in which they are drawn. */
function codewords(text: Uint8Array, version: number): number[] {
  const size = dataBytes(version);
  const bits: number[] = [];
  const add = (value: number, length: number) => { for (let i = length - 1; i >= 0; i--) bits.push((value >>> i) & 1); };
  add(4, 4);
  add(text.length, version < 10 ? 8 : 16);
  for (const byte of text) add(byte, 8);
  add(0, Math.min(4, size * 8 - bits.length));
  while (bits.length % 8) bits.push(0);
  const data: number[] = [];
  for (let i = 0; i < bits.length; i += 8) data.push(Number.parseInt(bits.slice(i, i + 8).join(""), 2));
  for (let pad = 0xec; data.length < size; pad ^= 0xec ^ 0x11) data.push(pad);

  const count = BLOCKS[version - 1]!;
  const short = Math.floor(size / count);
  const longer = size % count;
  const blocks = Array.from({ length: count }, (_, i) => {
    const start = i * short + Math.max(0, i - (count - longer));
    return data.slice(start, start + short + (i >= count - longer ? 1 : 0));
  });
  const checks = blocks.map((block) => checkBytes(block, CHECK[version - 1]!));
  const mixed: number[] = [];
  for (const list of [blocks, checks]) {
    for (let i = 0; i < Math.max(...list.map((b) => b.length)); i++) for (const block of list) if (i < block.length) mixed.push(block[i]!);
  }
  return mixed;
}

/** How hard a pattern is to read. Scanners get confused by runs, squares, and copies of the corners. */
function penalty(dark: boolean[][]): number {
  const size = dark.length;
  let total = 0;
  let count = 0;
  const columns = dark.map((_, x) => dark.map((row) => row[x]!));
  for (const line of [...dark, ...columns]) {
    const text = line.map(Number).join("");
    for (const run of text.match(/0{5,}|1{5,}/g) ?? []) total += run.length - 2;
    total += 40 * [...text.matchAll(/(?=00001011101|10111010000)/g)].length;
  }
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      if (dark[y]![x]) count++;
      if (x && y && dark[y]![x] === dark[y - 1]![x] && dark[y]![x] === dark[y]![x - 1] && dark[y]![x] === dark[y - 1]![x - 1]) total += 3;
    }
  }
  return total + 10 * Math.floor(Math.abs((count * 20) / (size * size) - 10));
}

/** The rows of the code, true for dark. Undefined when the text is too long. */
export function qrCode(text: string): boolean[][] | undefined {
  const bytes = new TextEncoder().encode(text);
  const version = ROOM.findIndex((_, i) => bytes.length + (i < 9 ? 2 : 3) <= dataBytes(i + 1)) + 1;
  if (version === 0) return undefined;
  const size = version * 4 + 17;
  const dark = Array.from({ length: size }, () => new Array<boolean>(size).fill(false));
  const fixed = Array.from({ length: size }, () => new Array<boolean>(size).fill(false));
  const set = (x: number, y: number, on: boolean) => {
    if (x < 0 || y < 0 || x >= size || y >= size) return;
    dark[y]![x] = on;
    fixed[y]![x] = true;
  };
  const square = (cx: number, cy: number, radius: number, light: number[]) => {
    for (let y = -radius; y <= radius; y++) for (let x = -radius; x <= radius; x++) set(cx + x, cy + y, !light.includes(Math.max(Math.abs(x), Math.abs(y))));
  };
  const format = (mask: number) => {
    // Error correction M is 0 in the format.
    const bits = protect(mask, 10, 0x537) ^ 0x5412;
    const bit = (i: number) => ((bits >>> i) & 1) === 1;
    for (let i = 0; i < 15; i++) {
      if (i < 8) set(size - 1 - i, 8, bit(i));
      else set(8, size - 15 + i, bit(i));
      const at = i < 6 ? i : i < 8 ? i + 1 : 14 - i;
      if (i < 8) set(8, at, bit(i));
      else set(i === 8 ? 7 : at, 8, bit(i));
    }
    set(8, size - 8, true);
  };

  for (let i = 0; i < size; i++) {
    set(6, i, i % 2 === 0);
    set(i, 6, i % 2 === 0);
  }
  for (const [x, y] of [[3, 3], [size - 4, 3], [3, size - 4]] as const) square(x, y, 4, [2, 4]);
  const places = SQUARES[version - 1]!;
  const last = places.at(-1);
  for (const x of places) for (const y of places) if (!((x === 6 && (y === 6 || y === last)) || (x === last && y === 6))) square(x, y, 2, [1]);
  if (version >= 7) {
    const bits = protect(version, 12, 0x1f25);
    for (let i = 0; i < 18; i++) {
      const [a, b] = [size - 11 + (i % 3), Math.floor(i / 3)];
      set(a, b, ((bits >>> i) & 1) === 1);
      set(b, a, ((bits >>> i) & 1) === 1);
    }
  }
  format(0);

  // The bytes go up and down in pairs of columns, from the right.
  const words = codewords(bytes, version);
  let at = 0;
  for (let right = size - 1; right > 0; right -= 2) {
    if (right === 6) right = 5;
    const up = ((right + 1) & 2) === 0;
    for (let i = 0; i < size; i++) {
      const y = up ? size - 1 - i : i;
      for (const x of [right, right - 1]) {
        if (fixed[y]![x]) continue;
        dark[y]![x] = (((words[at >>> 3] ?? 0) >>> (7 - (at & 7))) & 1) === 1;
        at++;
      }
    }
  }

  const flip = (mask: number) => {
    for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) if (!fixed[y]![x] && MASKS[mask]!(x, y)) dark[y]![x] = !dark[y]![x];
  };
  let best = 0;
  let lowest = Number.POSITIVE_INFINITY;
  for (let mask = 0; mask < MASKS.length; mask++) {
    flip(mask);
    format(mask);
    const value = penalty(dark);
    if (value < lowest) [best, lowest] = [mask, value];
    flip(mask);
  }
  flip(best);
  format(best);
  return dark;
}
