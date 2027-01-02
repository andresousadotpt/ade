import { mentionOf, mentionsIn, type Mention, type Named } from "@ade/client";
import { splitPath } from "./file-tree.ts";
import { sameChosen, type Chosen } from "./names.ts";

// The field shows the short name of a file, and the message has its whole path. Models, agents and servers have the
// same name in both.

/**
 * Stands behind each `@` of a chip, and is never sent. It gives the icon some room, doesn't break a line, and nobody types
 * it. So `@orders.ts` by hand is no chip.
 */
export const GAP = "\u00a0";
/** What was chosen in a field, by what stands after its `@`: the gap and a name. */
export type AllChosen = ReadonlyMap<string, Chosen>;
export const NOTHING: AllChosen = new Map();

export const chipsIn = (text: string, chosen: AllChosen): Mention[] => (chosen.size === 0 ? [] : mentionsIn(text, [], chosen.keys()));

/** The server takes no longer names. */
const LONGEST = 200;
/** What stands in the field for it, after the `@`. The longer words are for a second one with the same name. */
export function wordsFor(one: Chosen, short: string, long: string, chosen: AllChosen): string {
  const isFree = (words: string) => !chosen.has(GAP + words) || sameChosen(chosen.get(GAP + words)!, one);
  const all = [short, long].filter((words) => "path" in one || words.length <= LONGEST);
  let found = all.find(isFree);
  for (let count = 2; found === undefined; count++) found = [`${short.slice(0, LONGEST - 10)} (${count})`].find(isFree);
  return GAP + found;
}
export const wordsForFile = (path: string, chosen: AllChosen): string => wordsFor({ path }, splitPath(path).name, path, chosen);

/** What stands for a chip after something was typed right behind it: the whole path all the same, and never the gap. */
function withoutGaps(text: string, chosen: AllChosen): string {
  const all = [...chosen].sort(([a], [b]) => b.length - a.length);
  return text.split(`@${GAP}`).map((part, i) => {
    if (i === 0) return part;
    const found = all.find(([words]) => part.startsWith(words.slice(GAP.length)));
    return found && "path" in found[1] ? mentionOf(found[1].path) + part.slice(found[0].length - GAP.length) : `@${part}`;
  }).join("");
}

/** The message for the text of a field. */
export function toSend(text: string, chosen: AllChosen): { text: string; files: string[]; named: Named[] } {
  const mentions = chipsIn(text, chosen);
  const names = mentions.flatMap(({ path: words }) => ("target" in chosen.get(words)! ? [words.slice(GAP.length)] : []));
  const files = new Set<string>();
  const named = new Map<string, Named>();
  let all = "";
  let at = 0;
  for (const { start, end, path: words } of mentions) {
    const one = chosen.get(words)!;
    const name = words.slice(GAP.length);
    all += withoutGaps(text.slice(at, start), chosen) + ("path" in one ? mentionOf(one.path, names) : `@${name}`);
    if ("path" in one) files.add(one.path);
    else named.set(name, { text: name, ...one.target });
    at = end;
  }
  return { text: all + withoutGaps(text.slice(at), chosen), files: [...files], named: [...named.values()] };
}

/** The other way: the field for a message that comes back. */
export function toField({ text, files = [], named = [] }: { text: string; files?: readonly string[]; named?: readonly Named[] }, before: AllChosen): { text: string; chosen: AllChosen } {
  const chosen = new Map(before);
  // The chat shows the first one of the same words.
  const names = new Map([...named].reverse().map(({ text, ...target }) => [text, target]));
  let all = "";
  let at = 0;
  for (const { start, end, path, isName } of mentionsIn(text, files, names.keys())) {
    const target = isName ? names.get(path) : undefined;
    const one: Chosen = target ? { target } : { path };
    const words = target ? wordsFor(one, path, path, chosen) : wordsForFile(path, chosen);
    chosen.set(words, one);
    all += `${text.slice(at, start)}@${words}`;
    at = end;
  }
  return { text: all + text.slice(at), chosen };
}
