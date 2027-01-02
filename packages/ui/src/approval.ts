import type { AskRow, FullText, Option, OptionKind } from "@ade/client";
import { metrics } from "./metrics.ts";

export type { AskRow };

/** A longer command or change is not drawn. It can then only be refused. */
export const LONGEST_DETAIL = 1_000_000;
/** Colouring makes an element for each change of sign, so very long changes stay plain. */
const LONGEST_COLOURED = 200_000;

const bytes = (text: string) => new TextEncoder().encode(text).length;

/** Is the text in the row itself everything? */
export const hasAll = (row: AskRow): boolean => bytes(row.detail) === row.detailBytes;

export type Loading = "no" | "busy" | "failed";
export type Shown = {
  text: string;
  /** Nobody may allow what is not shown completely. */
  complete: boolean;
  state: "complete" | "loading" | "missing" | "failed" | "wrong_size" | "too_long";
};

/** What to show for an approval, from the row and the full text if it was fetched. */
export function shownDetail(row: AskRow, full: FullText | undefined, loading: Loading): Shown {
  const text = full?.text ?? row.detail;
  const state = text.length > LONGEST_DETAIL ? "too_long"
    : full ? (full.bytes === row.detailBytes ? "complete" : "wrong_size")
    : hasAll(row) ? "complete"
    : loading === "failed" ? "failed" : loading === "busy" ? "loading" : "missing";
  return { text: state === "too_long" ? row.detail : text, complete: state === "complete", state };
}

export const isAllow = (kind: OptionKind): boolean => kind !== "reject_once" && kind !== "reject_always";

/** What an option does, in our own words. The agent's label could say something else. */
export function effect(kind: OptionKind): string {
  switch (kind) {
    case "allow_once": return "Allows once";
    case "allow_session": return "Allows in this session";
    case "allow_always": return "Allows from now on";
    case "reject_once": return "Refuses";
    case "reject_always": return "Refuses from now on";
    default: return "Unknown";
  }
}

/** Labels that say exactly what the option does. Every other label gets our own words next to it. */
const PLAIN: Record<OptionKind, string[]> = {
  allow_once: ["allow once"], allow_session: ["allow in this session"], allow_always: ["always allow", "allow always"], reject_once: ["reject", "refuse", "deny"], reject_always: ["always reject", "reject always"],
};
export const isPlain = ({ name, kind }: Option): boolean => PLAIN[kind]?.includes(name.trim().toLowerCase()) === true;

const OUTCOME: Record<OptionKind, string> = {
  allow_once: "Allowed once", allow_session: "Allowed in this session", allow_always: "Allowed from now on", reject_once: "Refused", reject_always: "Refused from now on",
};

/** How an approval ended, with the option that was picked. */
export function outcome(row: AskRow): { words: string; tone: "allowed" | "refused"; option: Option | undefined } {
  if (row.state === "cancelled") return { words: "Cancelled", tone: "refused", option: undefined };
  const option = row.options.find((o) => o.id === row.answer);
  if (!option) return { words: "Answered", tone: "refused", option };
  return { words: OUTCOME[option.kind] ?? "Answered", tone: isAllow(option.kind) ? "allowed" : "refused", option };
}

/**
 * "Run this command on hetzner-1?", or "On hetzner-1: change src/main.rs?" The server says what it is about, and this adds
 * where. It stands before the name of a file, because such a name could end like the name of a server.
 */
export function askTitle(title: string, server: string | undefined, open: boolean): string {
  const command = "Run a command";
  const where = server ? ` on ${server}` : "";
  const words = title.startsWith(command) ? `Run this command${where}${title.slice(command.length)}` : server ? `On ${server}: ${title.charAt(0).toLowerCase()}${title.slice(1)}` : title;
  return open && !words.endsWith("?") ? `${words}?` : words;
}

/** ACP has no field for it, so agents write it at the end of the answer. */
const RECOMMENDED = /\(recommended\)$/i;
/** An answer that is nothing else keeps it. */
export const withoutMark = (title: string): string => {
  const end = title.trimEnd();
  return RECOMMENDED.test(end) ? end.replace(RECOMMENDED, "").trimEnd() || title : title;
};

export type Part = { sign: "add" | "del" | "same"; text: string };

/** Splits a change into runs of added, removed and other lines. Together they are the whole text. */
export function changeParts(text: string): Part[] {
  if (text.length > LONGEST_COLOURED || !/^(--- |\+\+\+ |@@)/m.test(text)) return [{ sign: "same", text }];
  const parts: Part[] = [];
  for (const line of text.split(/(?<=\n)/)) {
    const sign = line.startsWith("+") ? "add" : line.startsWith("-") ? "del" : "same";
    const last = parts.at(-1);
    if (last?.sign === sign) last.text += line;
    else parts.push({ sign, text: line });
  }
  return parts;
}

export function size(count: number): string {
  if (count < 1_000) return `${count} bytes`;
  return count < 1_000_000 ? `${(count / 1_000).toFixed(1)} KB` : `${(count / 1_000_000).toFixed(1)} MB`;
}

/** Lines on screen, counted no further than `limit`. */
export function wrappedLines(text: string, perLine: number, limit = 2_000): number {
  let lines = 0;
  let start = 0;
  while (start <= text.length && lines < limit) {
    let end = text.indexOf("\n", start);
    if (end < 0) end = text.length;
    lines += Math.max(1, Math.ceil((end - start) / perLine));
    start = end + 1;
  }
  return lines;
}

// The same numbers as in the style sheets. On a phone, the answers have to fit below an open one.
const LINE = 18;
const BOX = { open: 320, apart: 200, closed: 140 };
const boxOf = (open: boolean) => (!open ? BOX.closed : metrics.apart ? BOX.apart : BOX.open);

/** Does the box have to scroll? */
export const isLong = (text: string, open: boolean): boolean =>
  wrappedLines(text, metrics.perLine, 40) * LINE * metrics.scale + 20 > boxOf(open);

/** A guess from the content, so that the chat hardly moves when the row is drawn. */
export function askHeight(row: AskRow, width: number): number {
  const open = row.state === "open";
  const { scale, apart } = metrics;
  // The card stands above the composer, and the chat only says that it is there.
  if (open && apart) return 32 * scale;
  const text = Math.max(20, (width - 58) / 7.3 / scale);
  // A newline at the very end draws nothing.
  const lines = wrappedLines(row.detail.replace(/\n$/, ""), text, 40);
  const box = Math.min(boxOf(open), lines * LINE * scale + 20);
  const note = isLong(row.detail, open) || !hasAll(row) ? 22 * scale + 4 : 0;
  let below = 0;
  if (open) below = 20 * scale + 12 + optionsHeight(row.options, width - 30);
  else if (row.state === "answered") below = 22 * scale + 4;
  return 16 + 28 + 22 * scale + 8 + box + note + below;
}

/** Buttons side by side, in as many lines as they need. */
function optionsHeight(options: Option[], width: number): number {
  const { scale, textWidth } = metrics;
  let height = 0;
  let left = 0;
  for (const item of options) {
    const wanted = (textWidth(item.name, 14) + (isPlain(item) ? 0 : textWidth(effect(item.kind), 12) + 10)) * scale + 24;
    if (wanted > left || height === 0) {
      height += 22 * Math.ceil(wanted / width) + 6 + 8;
      left = width;
    }
    left -= wanted + 8;
  }
  return height - 8;
}
