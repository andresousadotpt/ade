import type { ToolPlace } from "@ade/client";

// Reads what someone typed or pasted to connect an app: an address, a command, or the configuration of another
// program. Nothing here runs or asks anything. See docs/connected-apps.md.

/** Without a value, the user has to give it. What stands around it is kept, such as "Bearer ". */
export type EntryField = { name: string; value: string | undefined; before: string; after: string; /** What the registry says about it. */ about?: string; /** The app also works without it. */ optional?: boolean };
export type Entry = { name: string; place: ToolPlace; fields: EntryField[] };
/** `left`: why others in the same configuration can't be used. */
export type Read = { entries: Entry[]; left: string[] } | { problem: string };

/** What other programs call the list of them. */
const LISTS = ["mcpServers", "servers", "context_servers", "mcp"];
/** Other programs put a value there. ADE asks for it instead. */
const ASKED = /\$\{[^}]*\}/g;
const NOT_JSON = "This is no complete JSON. Copy all of it, with the brackets at its start and its end";

type Fields = Record<string, unknown>;
const isObject = (value: unknown): value is Fields => typeof value === "object" && value !== null && !Array.isArray(value);
const textIn = (value: Fields, names: string[]): string | undefined => names.map((name) => value[name]).find((found): found is string => typeof found === "string" && found.trim() !== "");

export function readEntry(typed: string): Read {
  const text = typed.trim();
  if (text === "") return { problem: "Type an address or a command, or paste a configuration" };
  if (/^[{["]/.test(text) && (text.startsWith("{") || text.startsWith("[") || /^"[^"]*"\s*:/.test(text))) return readJson(text.startsWith('"') ? `{${text.replace(/,\s*$/, "")}}` : text);
  const entry = /^https?:\/\//i.test(text) ? readAddress(text) : /^[a-z0-9-]+(?:\.[a-z0-9-]+)+(?::\d+)?\/\S*$/i.test(text) ? readAddress(`https://${text}`) : readCommand(text);
  return "problem" in entry ? entry : { entries: [entry], left: [] };
}

const readAddress = (text: string): Entry | { problem: string } => {
  const url = URL.parse(text);
  if (/\s/.test(text) || !url) return { problem: "This is no complete address" };
  return fits({ name: url.hostname, place: { url: text }, fields: [] });
};

/** ADE starts no shell, so what only a shell understands would reach the program as it is. */
function readCommand(text: string): Entry | { problem: string } {
  const words = splitWords(text);
  if (!Array.isArray(words)) return words;
  const fields: EntryField[] = [];
  while (words.length > 0) {
    const [, name, value] = /^([A-Za-z_][A-Za-z0-9_]*)=(.*)$/s.exec(words[0]!) ?? [];
    if (name === undefined) break;
    fields.push(readField(name, value!));
    words.shift();
  }
  const [command, ...args] = words;
  if (command === undefined) return { problem: "Type a command after the variables" };
  return fits({ name: command, place: { command, args }, fields });
}

function splitWords(text: string): string[] | { problem: string } {
  const words: string[] = [];
  let word: string | undefined;
  let quote = "";
  for (let i = 0; i < text.length; i++) {
    const letter = text[i]!;
    if (quote !== "") {
      if (letter === quote) quote = "";
      else if (quote === '"' && letter === "\\" && /["\\$`]/.test(text[i + 1] ?? "")) word += text[++i]!;
      else word += letter;
    } else if (letter === "'" || letter === '"') {
      quote = letter;
      word ??= "";
    } else if (/\s/.test(letter)) {
      if (word !== undefined) words.push(word);
      word = undefined;
    } else if (letter === "\\") {
      const next = text[++i];
      // A command over several lines.
      if (next !== undefined && next !== "\n") word = (word ?? "") + next;
    } else if (/[|&;<>`]/.test(letter) || (letter === "$" && text[i + 1] !== "{")) return { problem: `ADE runs one program and no shell, so ${letter} can't be used here. Put it in quotes if the program needs it` };
    else word = (word ?? "") + letter;
  }
  if (quote !== "") return { problem: "A quote is not closed" };
  return word === undefined ? words : [...words, word];
}

function readJson(text: string): Read {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return { problem: NOT_JSON };
  }
  const entries: Entry[] = [];
  const left: string[] = [];
  for (const [name, one] of listOf(value)) {
    const entry = readOne(name, one);
    if ("problem" in entry) left.push(name === "" ? entry.problem : `${name}: ${entry.problem}`);
    else {
      entries.push(entry);
      const lost = lostIn(one);
      if (lost.length > 0) left.push(`${entry.name}: ADE leaves out ${lost.join(", ")}, because ${lost.length === 1 ? "its value is no text" : "their values are no text"}`);
    }
  }
  return entries.length > 0 ? { entries, left } : { problem: left[0] ?? "ADE finds no app in this configuration" };
}

const isOne = (value: Fields): boolean => textIn(value, ["url", "serverUrl", "httpUrl"]) !== undefined || typeof value.command === "string" || Array.isArray(value.command);

function listOf(value: unknown, depth = 0): [string, Fields][] {
  if (!isObject(value) || depth > 3) return [];
  if (isOne(value)) return [[typeof value.name === "string" ? value.name : "", value]];
  const inner = LISTS.map((name) => value[name]).filter(isObject);
  if (inner.length > 0) return inner.flatMap((list) => listOf(list, depth + 1));
  return Object.entries(value).filter((pair): pair is [string, Fields] => isObject(pair[1]) && isOne(pair[1]));
}

/** Values of a header or a variable. */
const FIELDS = { url: ["headers", "http_headers"], command: ["env", "environment"] };
const fieldsIn = (value: Fields, names: string[]): [string, unknown][] => Object.entries(names.map((one) => value[one]).find(isObject) ?? {});
const isText = ([, value]: [string, unknown]): boolean => ["string", "number", "boolean"].includes(typeof value);
const lostIn = (value: Fields): string[] => fieldsIn(value, textIn(value, ["url", "serverUrl", "httpUrl"]) === undefined ? FIELDS.command : FIELDS.url).filter((one) => !isText(one)).map(([name]) => name);

function readOne(name: string, value: Fields): Entry | { problem: string } {
  if (value.type === "sse" || value.transport === "sse") return { problem: "It uses the older connection with two addresses (SSE), which ADE doesn't have. Look if the app has a newer address" };
  const fieldsOf = (names: string[]) => fieldsIn(value, names).filter(isText).map(([field, one]) => readField(field, String(one)));
  const url = textIn(value, ["url", "serverUrl", "httpUrl"]);
  if (url !== undefined) return URL.canParse(url) ? fits({ name: name || URL.parse(url)!.hostname, place: { url: url.trim() }, fields: fieldsOf(FIELDS.url) }) : { problem: "The address in this configuration is not complete" };
  const given = [...(Array.isArray(value.command) ? value.command : [value.command]), ...(Array.isArray(value.args) ? value.args : [])];
  if (!given.every((one): one is string => typeof one === "string") || !given[0]?.trim()) return { problem: "The command in this configuration is not complete" };
  const [command, ...args] = given;
  return fits({ name: name || command!, place: { command: command!, args }, fields: fieldsOf(FIELDS.command) });
}

/** What runs or is called must be complete, because the user sees and allows exactly that. */
function fits(entry: Entry): Entry | { problem: string } {
  const parts = "url" in entry.place ? [entry.place.url] : [entry.place.command, ...entry.place.args];
  const open = parts.flatMap((part) => part.match(ASKED) ?? [])[0];
  return open === undefined ? entry : { problem: `Write your own value in the place of ${open}, and then continue` };
}

export function readField(name: string, value: string): EntryField {
  const asked = value.match(ASKED) ?? [];
  if (asked.length === 0 && value !== "") return { name, value, before: "", after: "" };
  if (asked.length !== 1) return { name, value: undefined, before: "", after: "" };
  const at = value.indexOf(asked[0]!);
  return { name, value: undefined, before: value.slice(0, at), after: value.slice(at + asked[0]!.length) };
}

/** It says where something is, so it has to be seen before a program starts with it. One with a password in it stays hidden. */
export const showsPlace = (value: string): boolean => (/^[a-z][a-z0-9+.-]*:\/\//i.test(value) ? !/^[^/]*\/\/[^/]*@/.test(value) : /^(?:~|\.{1,2})?[/\\]|^[a-z]:\\/i.test(value.trim()));

/** What is sent for a field. A token alone gets the word that nearly all services want in front of it. */
export function wholeValue({ name, before, after }: Pick<EntryField, "name" | "before" | "after">, typed: string): string {
  const value = before + typed.trim() + after;
  return name.toLowerCase() === "authorization" && !value.includes(" ") ? `Bearer ${value}` : value;
}

/** The address in what somebody pasted, when nothing else is in it. ADE can ask this one before the user goes on. */
export function addressIn(text: string): { url: string } | undefined {
  const read = readEntry(text);
  const only = "problem" in read || read.left.length > 0 || read.entries.length !== 1 ? undefined : read.entries[0]!;
  return only && "url" in only.place && only.fields.length === 0 ? only.place : undefined;
}
