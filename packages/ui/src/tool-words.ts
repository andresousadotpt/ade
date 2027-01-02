import type { AppTool, Server, ToolAccount, ToolApp, ToolPlace, ToolRule } from "@ade/client";
import { showHidden, withoutHidden } from "./hidden-characters.ts";
import { serverName } from "./server-words.ts";
import { whenWords } from "./variables.ts";

// What the app says about connected apps. See docs/connected-apps.md.

export type Tone = "allowed" | "info" | "needs_you";
type State = { words: string; tone: Tone };
export const ALL = "*";

/** The name of a server inside of a sentence. */
export const whereText = (server: Server): string => serverName(server).replace(/^This computer$/, "this computer");
/** A command like in a terminal, with quotes where a part would be read as two. */
export const commandText = (command: string, args: string[]): string => [command, ...args].map((part) => (/^[\w@%+=:,./-]+$/.test(part) ? part : `'${part.replaceAll("'", "'\\''")}'`)).join(" ");
/** "mcp.linear.app/mcp", or the command. */
export const placeText = (place: ToolPlace): string => ("url" in place ? place.url.replace(/^https:\/\//, "").replace(/\/$/, "") : commandText(place.command, place.args));
/** It stands in the address, where everybody sees it. */
export const hasQuery = (place: ToolPlace): boolean => "url" in place && place.url.includes("?");

/** What the user calls it, or how it signs in. */
export function toolAccountName({ name, how }: Pick<ToolAccount, "name" | "how">, place: ToolPlace): string {
  return name ?? (how === "browser" ? "Signed in with the browser" : how === "none" ? "Without a sign-in" : "url" in place ? "With a token" : "With your values");
}
export const toolAccountState = ({ state }: ToolAccount): State => ({ ok: { words: "Connected", tone: "allowed" as const }, ended: { words: "Sign-in ended", tone: "needs_you" as const }, rights: { words: "Wants more rights", tone: "needs_you" as const } })[state];
export const needsUser = (account: ToolAccount): boolean => account.state !== "ok";

const tools = (count: number) => (count === 1 ? "1 tool" : `${count} tools`);
export const toolsText = ({ tools: count, leftOut }: ToolAccount): string => `${tools(count)}${leftOut > 0 ? `, and ${leftOut} that ADE can't give to agents` : ""}`;

export const withNews = ({ tools: all }: ToolApp): AppTool[] => all.filter(({ news }) => news !== null);

const some = (count: number, one: string) => (count === 1 ? `1 ${one}` : `${count} ${one}s`);
type Words = { name: string; about: string };
/** Who may use an account: "2 projects" with their names, and "All agents". An older server says nothing about agents. */
export function accessOf({ projects, agents }: ToolAccount, projectNames: ReadonlyMap<string, string>, agentNames: ReadonlyMap<string, string>): { project: Words; agent: (Words & { few: boolean }) | undefined } {
  const named = (ids: string[], names: ReadonlyMap<string, string>, gone: string) => ids.map((id) => names.get(id) ?? gone).join(", ");
  const project = projects.includes(ALL) ? { name: "All projects", about: "Including projects that come later" }
    : projects.length === 0 ? { name: "No project yet", about: "No agent can use it before you choose one" }
    : { name: some(projects.length, "project"), about: named(projects, projectNames, "a project that is gone") };
  const agent = agents === undefined ? undefined : agents === null ? { name: "All agents", about: "Including agents that you install later", few: false }
    : agents.length === 0 ? { name: "No agent", about: "No agent can use it before you choose one", few: false }
    : { name: some(agents.length, "agent"), about: named(agents, agentNames, "an agent that is gone"), few: true };
  return { project, agent };
}

/** "Browser (OAuth)". One app can have accounts of several kinds. */
export function signInText({ accounts, place }: ToolApp): string {
  const words = { browser: "Browser (OAuth)", fields: "url" in place ? "Token or header" : "Variables of the program", none: "None" };
  return [...new Set(accounts.map(({ how }) => words[how]))].join(", ");
}
/** "4 min ago by Codex in acme-api", of the account that was used last. */
export function usedText({ accounts }: ToolApp, now: number, projectNames: ReadonlyMap<string, string>, agentNames: ReadonlyMap<string, string>): string {
  const last = accounts.reduce<ToolAccount | undefined>((best, one) => (one.usedAt !== null && one.usedAt > (best?.usedAt ?? 0) ? one : best), undefined);
  if (!last) return "Never";
  const by = last.usedBy ? ` by ${agentNames.get(last.usedBy.agent) ?? "an agent that is gone"} in ${projectNames.get(last.usedBy.project) ?? "a project that is gone"}` : "";
  const words = whenWords(last.usedAt!, now);
  return `${words.charAt(0).toUpperCase()}${words.slice(1)}${by}${accounts.length > 1 && last.name !== null ? `, with ${showHidden(last.name).text}` : ""}`;
}

/** One line for an app in the list. */
export function toolAppState(app: ToolApp): State {
  const waiting = app.accounts.filter(needsUser);
  const only = app.accounts.length === 1 ? app.accounts[0] : waiting.length === 1 ? waiting[0] : undefined;
  const named = only?.name ? `${only.name}: ` : "";
  if (waiting.length > 1) return { words: `${waiting.length} accounts need you`, tone: "needs_you" };
  if (waiting.length === 1) {
    const { words } = toolAccountState(waiting[0]!);
    return { words: named ? named + words.toLowerCase() : words, tone: "needs_you" };
  }
  const news = withNews(app).length;
  if (news > 0) return { words: `${tools(news)} to look at`, tone: "info" };
  return { words: only ? (only.name ?? "Connected") : `${app.accounts.length} accounts`, tone: "allowed" };
}

/** How many tools there are for each rule: "2 allowed, 3 ask you first". */
export function rulesText(all: AppTool[]): string {
  const count = (rule: ToolRule) => all.filter((tool) => tool.rule === rule).length;
  const parts: [number, string][] = [[count("allow"), "allowed"], [count("ask"), "ask you first"], [count("block"), "blocked"]];
  return parts.filter(([many]) => many > 0).map(([many, words]) => `${many} ${words}`).join(", ");
}

/** The first letter or number of a name, for its icon. */
export const letterOf = (name: string): string => /[\p{L}\p{N}]/u.exec(withoutHidden(name).text)?.[0]?.toUpperCase() ?? "?";
