// Reads the text of a .env file, in the page. Programs don't agree about all of this format. Where they differ,
// this keeps what is written, so that no part of a value is lost without a word. It never fills in $NAME.

export type EnvEntry = {
  name: string;
  value: string;
  /** The line that it starts on, from 1. */
  line: number;
  /** An earlier line has the same name. Only this one counts. */
  again: boolean;
  /** The value has $NAME in it, and another program would fill that in. */
  refers: boolean;
};
export type EnvFile = { entries: EnvEntry[]; /** Lines that were not understood. */ unread: number[] };

const START = /^[ \t]*(?:export[ \t]+)?([A-Za-z0-9_.-]+)[ \t]*=[ \t]*/;
const ESCAPES: Record<string, string> = { n: "\n", r: "\r", t: "\t", '"': '"', "\\": "\\", $: "$" };

export function readEnv(text: string): EnvFile {
  const source = text.replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n");
  const entries = new Map<string, EnvEntry>();
  const unread: number[] = [];
  let line = 1;
  for (let at = 0; at < source.length; ) {
    const end = lineEnd(source, at);
    const text = source.slice(at, end);
    const here = line;
    at = end + 1;
    line++;
    if (/^\s*(#|$)/.test(text)) continue;
    const start = START.exec(text);
    const found = start && valueAt(source, end - text.length + start[0].length, end);
    const ownLine = found?.end === end;
    if ((!found || ownLine) && /-----BEGIN/.test(text) && !/-----END/.test(text)) {
      // A key without quotes. Its lines can look like names with a value, and names are shown.
      for (let last = false; ; line++) {
        unread.push(line - 1);
        if (last || at >= source.length) break;
        const next = lineEnd(source, at);
        last = source.slice(at, next).includes("-----END");
        at = next + 1;
      }
      continue;
    }
    if (!found || (ownLine && (isRest(start[1]!, found.value) || (unread.at(-1) === here - 1 && /^[A-Za-z0-9]+={1,2}$/.test(text.trim()))))) {
      unread.push(here);
      continue;
    }
    const name = start[1]!;
    const again = entries.delete(name);
    entries.set(name, { name, value: found.value, line: here, again, refers: found.fills && /\$(\{|\(|[A-Za-z_])/.test(found.value) });
    // A value in quotes can go over several lines.
    line += source.slice(end, found.end).split("\n").length - 1;
    at = found.end + 1;
  }
  return { entries: [...entries.values()], unread };
}

/** The last line of something in Base64, which ends with one or two `=`. */
const isRest = (name: string, value: string): boolean =>
  value === "=" || (value === "" && /[a-z]/.test(name) && /[A-Z]/.test(name) && (/\d/.test(name) || name.length >= 20));

const lineEnd = (source: string, from: number): number => {
  const end = source.indexOf("\n", from);
  return end < 0 ? source.length : end;
};

type Found = { value: string; /** The end of its last line. */ end: number; fills: boolean };

function valueAt(source: string, from: number, end: number): Found | undefined {
  const quote = source[from];
  if (from >= end || (quote !== '"' && quote !== "'" && quote !== "`")) {
    // A # in the middle of a value belongs to it. A comment has a space before it.
    return { value: source.slice(from - 1, end).replace(/[ \t]#.*/, "").slice(1).trim(), end, fills: true };
  }
  let value = "";
  for (let i = from + 1; i < source.length; i++) {
    const character = source[i]!;
    if (character === quote) {
      const last = lineEnd(source, i);
      // Something else after the quote: nobody knows what the value is.
      return /^[ \t]*(#.*)?$/.test(source.slice(i + 1, last)) ? { value, end: last, fills: quote === '"' } : undefined;
    }
    const escaped = quote === '"' && character === "\\" ? ESCAPES[source[i + 1] ?? ""] : undefined;
    if (escaped !== undefined) i++;
    value += escaped ?? character;
  }
  return undefined;
}

/** Names that hold no secret in any project. Everything else starts as one. */
const HARMLESS = new Set(["PORT", "HOST", "LOG_LEVEL", "NODE_ENV", "APP_ENV", "TZ"]);
export const startsPlain = (name: string): boolean => HARMLESS.has(name.toUpperCase());
