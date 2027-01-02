import type { CodeCheck, CodeComment, CodeDetail, CodePerson, CodeRef, Outside } from "@ade/client";
import { withoutHidden } from "./hidden-characters.ts";
import { itemName, lastPart, requestName } from "./issue-lists.ts";

// Makes the text of other people ready for an agent. What is taken out is counted, and the user sees the rest before it goes.

/** The limits of the server. */
const MOST = { parts: 50, bytes: 64 * 1_024, title: 500 };
/** Room for what the server counts and this doesn't. */
const SPARE = 1_024;
const CUT = "\n[ADE left out the rest]";

const bytes = (text: string): number => new TextEncoder().encode(text).length;

/** Without the comments of HTML, which no page shows, and without characters that nobody sees. */
export function cleanText(text: string): { text: string; comments: number; characters: number } {
  // First these, because one of them can stand in the middle of a comment's start.
  const { text: seen, count } = withoutHidden(text);
  let comments = 0;
  // One without an end hides everything after it.
  let clean = seen.replace(/<!--(?:[\s\S]*?-->|[\s\S]*$)/g, () => (comments++, ""));
  // What was left on both sides of one made another. Nobody writes that by accident.
  const again = clean.indexOf("<!--");
  if (again >= 0) {
    clean = clean.slice(0, again);
    comments++;
  }
  return { text: clean.replace(/\n{3,}/g, "\n\n").trim(), comments, characters: count };
}

/** The start of a text that has at most this many bytes, without half a letter at its end. */
function cutTo(text: string, most: number): string {
  let end = Math.min(text.length, most);
  while (end > 0 && bytes(text.slice(0, end)) > most) end -= Math.ceil((bytes(text.slice(0, end)) - most) / 4);
  return text.slice(0, end).replace(/[\uD800-\uDBFF]$/, "");
}

export const trustWords = ({ trust }: CodePerson): string => (trust === "inside" ? "member of the project" : trust === "outside" ? "not a member of the project" : "ADE can't tell whether this is a member");
const oneLine = (text: string): string => text.replace(/\s+/g, " ").trim();
const who = (person: CodePerson): string => `by ${person.login} (${trustWords(person)})`;

export type Ready = { outside: Outside; /** What was taken out. */ comments: number; characters: number; /** Not all of it had room. */ cut: boolean };

/** `checks`: those that failed. The comments are in their order. */
export function makeOutside(ref: CodeRef, detail: CodeDetail, comments: readonly CodeComment[], checks: readonly CodeCheck[]): Ready {
  const ready: Ready = { outside: { item: ref, parts: [] }, comments: 0, characters: 0, cut: false };
  let room = MOST.bytes - SPARE;
  const add = (title: string, text: string, id?: string) => {
    if (ready.outside.parts.length >= MOST.parts) return void (ready.cut = true);
    const head = cleanText(oneLine(title)).text;
    const short = [...head].slice(0, MOST.title - 1).join("");
    const clean = cleanText(text);
    const left = room - bytes(short);
    if (left < bytes(CUT) + 100) return void (ready.cut = true);
    const whole = bytes(clean.text) <= left;
    const said = whole ? clean.text : `${cutTo(clean.text, left - bytes(CUT))}${CUT}`;
    ready.comments += clean.comments;
    ready.characters += clean.characters;
    ready.cut ||= !whole;
    room -= bytes(short) + bytes(said);
    ready.outside.parts.push({ ...(id === undefined ? {} : { id }), title: short, text: said });
  };
  const { change } = detail;
  const name = ref.kind === "issue" ? "Issue" : `${requestName(ref.app)[0]!.toUpperCase()}${requestName(ref.app).slice(1)}`;
  add(
    `${name} ${lastPart(ref.project)} ${ref.kind === "change" && ref.app === "gitlab" ? "!" : "#"}${ref.number}, ${who(detail.author)}`,
    [`Title: ${detail.title}`, change && `Branch: ${change.from}${change.fork ? " in another project" : ""}, into ${change.to}`, "", detail.text].filter((line) => line !== null).join("\n"),
  );
  // Whoever wrote that code chooses what they say.
  if (checks.length > 0) add(change?.fork ? "Checks that failed, of code from another project" : "Checks that failed", checks.map(({ name, group, url, says, file }) => `- ${[group, name, [says, file].filter(Boolean).join(", ")].filter(Boolean).map((part) => oneLine(part!)).join(": ")}${url ? ` (${url})` : ""}`).join("\n"));
  // What it is about stands in the text, because others choose the names of files. ADE alone says what is in a title.
  for (const { id, author, text, path, line } of comments) add(who(author), path === null ? text : `About ${oneLine(path)}${line === null ? "" : `, line ${line}`}:\n\n${text}`, id);
  return ready;
}

/** What ADE took out, for the user. Nothing when that was nothing. */
export function takenWords({ comments, characters, cut }: Omit<Ready, "outside">): string[] {
  const words: string[] = [];
  if (comments > 0) words.push(comments === 1 ? "1 comment that the page doesn't show was taken out." : `${comments} comments that the page doesn't show were taken out.`);
  if (characters > 0) words.push(characters === 1 ? "1 invisible character was taken out." : `${characters} invisible characters were taken out.`);
  if (cut) words.push("It is too long. The end was left out.");
  return words;
}

/** For the chat: "storefront #94 and 2 comments". Without an item, the name of its first part */
export function outsideWords({ item, parts }: Outside): string {
  if (!item) return parts[0]?.title ?? "an event";
  const count = parts.filter(({ id }) => id != null).length;
  return `${itemName(item)}${count === 0 ? "" : count === 1 ? " and 1 comment" : ` and ${count} comments`}`;
}
