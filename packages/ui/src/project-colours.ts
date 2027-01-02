// A colour for each project. Chosen once and kept, so that it stays the same on this device.

export const COLOURS = 10;
const KEY = "ade.project-colours";
/** Names that are remembered. */
const MOST = 300;

/** The one that its name asks for, or else the next one that the fewest others have. */
export function pickColour(project: string, known: ReadonlyMap<string, number>): number {
  let sum = 0;
  for (const letter of project) sum = (sum * 31 + letter.codePointAt(0)!) % 65_521;
  const uses = new Array<number>(COLOURS).fill(0);
  for (const colour of known.values()) uses[colour]!++;
  const least = Math.min(...uses);
  for (let step = 0; ; step++) {
    const colour = (sum + step) % COLOURS;
    if (uses[colour] === least) return colour;
  }
}

/** What was saved, without what it can't be. */
export function readColours(saved: string | null | undefined): Map<string, number> {
  try {
    const all: unknown = JSON.parse(saved ?? "[]");
    if (Array.isArray(all)) return new Map(all.filter((one): one is [string, number] => Array.isArray(one) && typeof one[0] === "string" && Number.isInteger(one[1]) && one[1] >= 0 && one[1] < COLOURS).slice(-MOST));
  } catch {
    // Chosen again.
  }
  return new Map();
}

const storage = typeof window === "undefined" ? undefined : window.localStorage;
let known: Map<string, number> | undefined;

let shared: ReadonlyMap<string, number> = new Map();
const listeners = new Set<() => void>();
/** Those that the user chose for all computers. */
export function shareColours(next: ReadonlyMap<string, number>): void {
  if (JSON.stringify([...shared]) === JSON.stringify([...next])) return;
  shared = next;
  for (const listener of listeners) listener();
}
export const subscribeColours = (listener: () => void): (() => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};

export const colourOf = (project: string): number => shared.get(project) ?? ownColour(project);
/** The one that this device gave it. */
export function ownColour(project: string): number {
  known ??= readColours(storage?.getItem(KEY));
  const had = known.get(project);
  if (had !== undefined) return had;
  const colour = pickColour(project, known);
  known.set(project, colour);
  if (known.size > MOST) known.delete(known.keys().next().value!);
  storage?.setItem(KEY, JSON.stringify([...known]));
  return colour;
}

/** The names of the projects go with the phone that was removed. */
export function forgetColours(): void {
  known = undefined;
  storage?.removeItem(KEY);
}
