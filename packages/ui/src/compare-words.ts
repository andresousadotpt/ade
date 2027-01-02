import type { SharedItem } from "@ade/client";
import { moneyWords } from "./usage-words.ts";
import { readAfterLimit, readAfterRestart, readBegin, readEdits, readLimits, readSharedColours } from "./shared-values.ts";

// What two computers wrote for the same setting, line by line. docs/settings.md is the contract.

/** `raw` is all of it, also what the text leaves out. Two versions are compared by it. */
export type Line = { key: string; label: string; text: string; raw: string };
type Agents = (id: string) => string;
/** What the personal settings are called, and what is in them. */
type Personal = readonly { name: string; title: string; check: (content: unknown) => unknown; words: (content: unknown) => string }[];

/** Settings and setups that two computers changed at the same time. The user can look at no others. */
export const clashesOf = (items: readonly SharedItem[] | undefined): SharedItem[] => (items ?? []).filter(({ item, others }) => /^(?:setting|setup)\/./.test(item) && others.length > 0);

const isObject = (value: unknown): value is Record<string, unknown> => value !== null && typeof value === "object" && !Array.isArray(value);
const plain = (value: unknown): string => (typeof value === "string" ? value : JSON.stringify(value) ?? "");
/** The same text for the same content, whatever comes first in it. */
const rawOf = (value: unknown): string => JSON.stringify(value, (_, part: unknown) => (isObject(part) ? Object.fromEntries(Object.entries(part).sort(([a], [b]) => (a < b ? -1 : 1))) : part)) ?? "";
const line = (key: string, label: string, text: string, value: unknown): Line => ({ key, label, text, raw: rawOf(value) });
/** Somebody else chose the name, so it must not look like one of ADE's own. */
const unknown = ([name, value]: [string, unknown]): Line => line(`?${name}`, `Unknown: ${name}`, plain(value), value);

export function titleOf({ item, content, others }: Pick<SharedItem, "item" | "content" | "others">, personal: Personal, agentName: Agents): string {
  const setup = /^setup\//.test(item);
  if (setup) {
    const name = [content, ...others.map((other) => other.content)].map((one) => isObject(one) && one.name).find((one) => typeof one === "string" && one !== "");
    return name ? `Setup ${name as string}` : "A setup";
  }
  const name = item.slice("setting/".length);
  const own = /^app\/(.+)$/.exec(name)?.[1];
  const agent = /^agents\/(.+)$/.exec(name)?.[1];
  if (own !== undefined) return personal.find((one) => one.name === own)?.title ?? name;
  if (agent !== undefined) return `How ${agentName(agent)} begins`;
  return TITLES.get(name) ?? name;
}

const TITLES = new Map([["edits", "Editing files without asking"], ["after-restart", "Go on after a restart"], ["after-limit", "Go on after a limit"], ["limits", "Usage limits"], ["project-colours", "Colours of projects"]]);
const LABELS = new Map([["name", "Name"], ["server", "Server"], ["project", "Project"], ["agent", "Agent"], ["options", "Choices"], ["model", "Model"], ["worktree", "Separate copy"], ["permission", "Edits without asking"], ["text", "Text"], ["apps", "Apps"], ["variables", "Variables"]]);

/** One of them as lines. What ADE doesn't know is shown as it is. */
export function linesOf(item: string, content: unknown, personal: Personal): Line[] {
  const only = (text: string) => [line("", "", text, content)];
  if (content === null) return only(item.startsWith("setup/") ? "Deleted" : "Not set");
  const own = personal.find(({ name }) => item === `setting/app/${name}`);
  if (own) {
    const value = own.check(content);
    return only(value === undefined ? plain(content) : Array.isArray(value) ? value.map((one) => plain(isObject(one) ? one.value : one)).join(", ") || "None" : own.words(value));
  }
  if (item === "setting/edits") return only(readEdits(content) === "never" ? "Never" : "As the setup says");
  if (item === "setting/after-restart") return only(readAfterRestart(content) === "go-on" ? "On" : "Off");
  if (item === "setting/after-limit") return only(readAfterLimit(content) === "go-on" ? "On" : "Off");
  if (!isObject(content)) return only(plain(content));
  if (item === "setting/limits") {
    const limits = readLimits(content);
    if (limits) return [line("hours", "Hours of work", limits.hours === null ? "No limit" : String(limits.hours), limits.hours), line("cost", "Cost", limits.cost ? moneyWords(limits.cost.amount, limits.cost.currency) : "No limit", limits.cost)];
  }
  if (item === "setting/project-colours") {
    const known = readSharedColours(content);
    return [...[...known].map(([name, colour]) => line(name, name, `Colour ${colour + 1}`, colour)), ...Object.entries(content).filter(([name]) => !known.has(name)).map(unknown)];
  }
  if (/^setting\/agents\//.test(item) && isObject(content.options)) {
    const { options, ...more } = content;
    const [known, others] = [Object.entries(readBegin(content)), Object.entries(options as object).filter(([, value]) => typeof value !== "string")];
    return [...known.map(([name, value]) => line(name, name, value, value)), ...others.map(([name, value]) => unknown([`options ${name}`, value])), ...Object.entries(more).map(unknown)];
  }
  return Object.entries(content).map((part) => {
    const label = item.startsWith("setup/") ? LABELS.get(part[0]) : undefined;
    return label === undefined ? unknown(part) : line(part[0], label, setupWords(...part), part[1]);
  });
}

function setupWords(key: string, value: unknown): string {
  if (key === "permission") return value === "edits" ? "Yes, in its own copy" : value === "ask" ? "No" : plain(value);
  if (value === null) return key === "server" ? "The one in the form" : key === "apps" ? "All" : "None";
  if (typeof value === "boolean") return value ? "Yes" : "No";
  if (Array.isArray(value)) return value.map((one) => (isObject(one) ? [one.app, one.account].filter((part) => typeof part === "string").join(" ") || plain(one) : plain(one))).join(", ") || "None";
  if (!isObject(value)) return plain(value) || "None";
  if (key === "options") return Object.entries(value).map(([name, one]) => `${name}: ${plain(one)}`).join(", ") || "None";
  if (key === "project" || key === "server" || key === "agent") return [value.name, key === "project" && value.path].filter((part) => typeof part === "string").join(", ") || plain(value);
  return plain(value);
}

export type Compared = { key: string; label: string; used: string; kept: string; same: boolean };
/** Every line of both, and whether they say the same there. What is different comes first. */
export function compareLines(used: Line[], kept: Line[]): Compared[] {
  const [a, b] = [new Map(used.map((one) => [one.key, one])), new Map(kept.map((one) => [one.key, one]))];
  const all = new Map([...b, ...a]);
  return [...new Set([...a.keys(), ...b.keys()])].map((key) => {
    const [mine, other] = [a.get(key), b.get(key)];
    const same = mine?.raw === other?.raw;
    // Two servers, accounts or agents can have the same name. Then all of it is shown.
    const isHidden = !same && (mine?.text ?? "") === (other?.text ?? "");
    const textOf = (one: Line | undefined) => (!one ? "" : isHidden ? `${one.text} ${one.raw}`.trim() : one.text);
    return { key, label: all.get(key)!.label, used: textOf(mine), kept: textOf(other), same };
  }).sort((one, two) => Number(one.same) - Number(two.same));
}
