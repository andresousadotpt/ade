import type { SharedItem } from "@ade/client";
import { moneyWords } from "./usage-words.ts";
import { readBegin, readEdits, readLimits, readSharedColours } from "./shared-values.ts";

// What two computers wrote for the same setting, line by line. docs/settings.md is the contract.

export type Line = [label: string, text: string];
type Agents = (id: string) => string;
/** What the personal settings are called, and what is in them. */
type Personal = readonly { name: string; title: string; check: (content: unknown) => unknown; words: (content: unknown) => string }[];

/** Settings and setups that two computers changed at the same time. The user can look at no others. */
export const clashesOf = (items: readonly SharedItem[] | undefined): SharedItem[] => (items ?? []).filter(({ item, others }) => /^(?:setting|setup)\/./.test(item) && others.length > 0);

const isObject = (value: unknown): value is Record<string, unknown> => value !== null && typeof value === "object" && !Array.isArray(value);
const plain = (value: unknown): string => (typeof value === "string" ? value : JSON.stringify(value) ?? "");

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
  return { edits: "Editing files without asking", limits: "Usage limits", "project-colours": "Colours of projects" }[name] ?? name;
}

const LABELS: Record<string, string> = { name: "Name", server: "Server", project: "Project", agent: "Agent", options: "Choices", model: "Model", worktree: "Separate copy", permission: "Edits without asking", text: "Text", apps: "Apps", variables: "Variables" };

/** One of them as lines. What ADE doesn't know is shown as it is. */
export function linesOf(item: string, content: unknown, personal: Personal): Line[] {
  if (content === null) return [["", item.startsWith("setup/") ? "Deleted" : "Not set"]];
  const own = personal.find(({ name }) => item === `setting/app/${name}`);
  if (own) {
    const value = own.check(content);
    return [["", value === undefined ? plain(content) : Array.isArray(value) ? value.map((one) => plain(isObject(one) ? one.value : one)).join(", ") || "None" : own.words(value)]];
  }
  if (item === "setting/edits") return [["", readEdits(content) === "never" ? "Never" : "As the setup says"]];
  if (item === "setting/limits") {
    const limits = readLimits(content);
    if (limits) return [["Hours of work", limits.hours === null ? "No limit" : String(limits.hours)], ["Cost", limits.cost ? moneyWords(limits.cost.amount, limits.cost.currency) : "No limit"]];
  }
  if (item === "setting/project-colours") return [...readSharedColours(content)].map(([name, colour]): Line => [name, `Colour ${colour + 1}`]);
  if (/^setting\/agents\//.test(item)) return Object.entries(readBegin(content));
  if (!isObject(content)) return [["", plain(content)]];
  return Object.entries(content).map(([key, value]): Line => [LABELS[key] ?? key, setupWords(key, value)]);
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

/** Every label of both, and whether they say the same there. What is different comes first. */
export function compareLines(used: Line[], kept: Line[]): { label: string; used: string; kept: string; same: boolean }[] {
  const labels = new Set([...used, ...kept].map(([label]) => label));
  const of = (lines: Line[], label: string) => lines.find((line) => line[0] === label)?.[1] ?? "";
  return [...labels].map((label) => ({ label, used: of(used, label), kept: of(kept, label), same: of(used, label) === of(kept, label) })).sort((a, b) => Number(a.same) - Number(b.same));
}
