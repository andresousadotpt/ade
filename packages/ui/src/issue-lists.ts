import type { CodeAccount, CodeChecks, CodeDetail, CodeHostKind, CodeItem, CodeList, CodeProject, CodeRef, Session } from "@ade/client";
import { hostName } from "./account-words.ts";
import type { IconName } from "./icons.tsx";
import { plain } from "./session-list.ts";

// What the section Issues and reviews knows without asking anybody. See docs/issues.md.

/** An issue or a request, with the account that saw it. */
export type Item = CodeItem & { account: string; app: CodeHostKind; address: string };
/** A project on the left, with the account that sees it. */
export type Followed = { account: string; path: string };
/** One of the lists, or one project. */
export type View = "review" | "created" | "assigned" | "all" | Followed;
/** One thing to ask for. A view is made of several. */
export type Source = { account: string; list: CodeList };

/** So many projects can be chosen. */
export const MOST_FOLLOWED = 20;
/** And so many are there before the user chose. */
const FIRST_FOLLOWED = 5;

export const sourceKey = ({ account, list }: Source): string => JSON.stringify([account, "list" in list ? list.list : [list.project, list.kind]]);
export const viewKey = (view: View): string => (typeof view === "string" ? view : `${view.account} ${view.path}`);

export function sourcesOf(view: View, accounts: readonly CodeAccount[], followed: readonly Followed[]): Source[] {
  const good = new Set(accounts.filter(({ state }) => state === "ok").map(({ id }) => id));
  if (typeof view === "object") return good.has(view.account) ? (["issue", "change"] as const).map((kind) => ({ account: view.account, list: { project: view.path, kind } })) : [];
  if (view === "all") return followed.filter(({ account }) => good.has(account)).map(({ account, path }) => ({ account, list: { project: path, kind: "issue" } }));
  return [...good].map((account) => ({ account, list: { list: view } }));
}

/** The same item for two accounts is one. */
export const refKey = ({ address, project, kind, number }: Pick<CodeRef, "address" | "project" | "kind" | "number">): string => `${address} ${project.toLowerCase()} ${kind} ${number}`;
export const refOf = ({ app, address, project, kind, number }: CodeRef): CodeRef => ({ app, address, project, kind, number });

/** All of them, each one once, and what changed last is first. */
export function mergeItems(lists: readonly (readonly Item[])[]): Item[] {
  const all = new Map<string, Item>();
  for (const item of lists.flat()) if (!all.has(refKey(item))) all.set(refKey(item), item);
  return [...all.values()].sort((a, b) => b.updatedAt - a.updatedAt);
}

export const lastPart = (path: string): string => path.slice(path.lastIndexOf("/") + 1);
/** "#311", "PR #318" or "MR !57", as people write it there. */
export const numberName = ({ app, kind, number }: Pick<CodeRef, "app" | "kind" | "number">): string => (kind === "issue" ? `#${number}` : app === "github" ? `PR #${number}` : `MR !${number}`);
export const itemName = (ref: CodeRef): string => `${lastPart(ref.project)} ${numberName(ref)}`;
/** What a request is called there. */
export const requestName = (app: CodeHostKind): string => (app === "github" ? "pull request" : "merge request");

export function searchItems(items: readonly Item[], query: string): Item[] {
  const words = plain(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return [...items];
  return items.filter((item) => {
    const text = plain(`${item.title} ${item.project} ${numberName(item)} ${item.labels.join(" ")} ${item.author.login}`);
    return words.every((word) => text.includes(word));
  });
}

/** What the list is limited to. */
export type ItemFilter = { kind?: Item["kind"] | undefined; project?: string | undefined; label?: string | undefined; session?: "with" | "without" | undefined };
/** The name of a project in a filter. Two code hosts can have the same one. */
export const projectKey = ({ address, project }: Pick<Item, "address" | "project">): string => `${address} ${project}`;

export function filterItems(items: readonly Item[], filter: ItemFilter, sessions: readonly Session[]): Item[] {
  const { kind, project, label, session } = filter;
  const fits = (item: Item) => (
    (kind === undefined || item.kind === kind) && (project === undefined || projectKey(item) === project) && (label === undefined || item.labels.includes(label))
    && (session === undefined || (sessionsOf(sessions, item).length > 0) === (session === "with"))
  );
  return items.filter(fits);
}

/** The sessions that belong to an item. What the user has to look at is first. */
export function sessionsOf(sessions: readonly Session[], ref: CodeRef): Session[] {
  const key = refKey(ref);
  const order = ({ settled, status }: Session) => (settled ? 3 : status === "needs_you" ? 0 : status === "running" ? 1 : 2);
  return sessions.filter(({ items = [] }) => items.some((item) => refKey(item) === key)).sort((a, b) => order(a) - order(b) || b.statusAt - a.statusAt);
}

export type Mark = { words: string; icon: IconName; tone: "error" | "running" | "allowed" | "needs_you" | "info" };

/** What the checks of a request say, and whether it can go in. Nothing when there is nothing to say. */
export function checksMark({ checks, partly }: CodeChecks, { app, change }: { app: CodeHostKind; change: CodeDetail["change"] }): Mark | undefined {
  const failed = checks.filter(({ state }) => state === "failed").length;
  if (failed > 0) return { words: failed === 1 ? "1 check failed" : `${failed} checks failed`, icon: "alert", tone: "error" };
  if (change && change.approvals.changes.length > 0) return { words: "Changes wanted", icon: "comment", tone: "needs_you" };
  if (change?.merge === "conflicts") return { words: "Has conflicts", icon: "alert", tone: "needs_you" };
  if (checks.some(({ state }) => state === "running" || state === "waiting")) return { words: app === "gitlab" ? "Pipeline running" : "Checks running", icon: "running", tone: "running" };
  if (change?.merge === "ready" && !partly) return { words: "Ready to merge", icon: "check", tone: "allowed" };
  return checks.length > 0 && !partly ? { words: "Checks passed", icon: "check", tone: "allowed" } : undefined;
}

/** "3 files, +71 −12" */
export function sizeWords({ files, added, removed }: NonNullable<CodeDetail["change"]>): string {
  const lines = [added !== null && `+${added}`, removed !== null && `−${removed}`].filter(Boolean).join(" ");
  return [files !== null && (files === 1 ? "1 file" : `${files} files`), lines].filter(Boolean).join(", ");
}

/** How long a check took: "2 min 4 s" */
export function tookWords(ms: number): string {
  const all = Math.max(1, Math.round(ms / 1_000));
  const [hours, minutes, seconds] = [Math.floor(all / 3_600), Math.floor(all / 60) % 60, all % 60];
  const parts = hours > 0 ? [[hours, "h"], [minutes, "min"]] : [[minutes, "min"], [seconds, "s"]];
  return parts.filter(([count]) => count !== 0).map(([count, unit]) => `${count} ${unit}`).join(" ");
}

/** "2 days ago". Nothing for an unknown time. */
export function agoWords(at: number, now: number): string {
  if (at <= 0) return "";
  const minutes = Math.max(0, Math.floor((now - at) / 60_000));
  const say = (count: number, unit: string) => `${count} ${unit}${count === 1 ? "" : "s"} ago`;
  if (minutes < 1) return "just now";
  if (minutes < 60) return say(minutes, "minute");
  if (minutes < 1_440) return say(Math.floor(minutes / 60), "hour");
  const days = Math.floor(minutes / 1_440);
  return days < 60 ? say(days, "day") : days < 730 ? say(Math.floor(days / 30), "month") : say(Math.floor(days / 365), "year");
}

// ---- Which project it is ----

const hostOf = (address: string): string => URL.parse(address)?.hostname ?? "";
/** The same form as the server gives for where a branch is pushed, such as "github.com/acme/api". */
export const placeOf = (address: string, project: string): string => `${hostOf(address)}/${project}`.toLowerCase();

/**
 * The project of an account that `place` means, such as "github.com/acme/api". Over ssh, a place doesn't have the path of
 * a GitLab that isn't at the top of its address, and over https it does.
 */
export function projectAt(place: string, { address }: Pick<CodeAccount, "address">): string | undefined {
  const url = URL.parse(address);
  if (!url || !place.toLowerCase().startsWith(`${url.hostname}/`)) return undefined;
  const path = place.slice(url.hostname.length + 1);
  const above = url.pathname.replace(/^\/|\/$/g, "");
  return above !== "" && path.toLowerCase().startsWith(`${above.toLowerCase()}/`) ? path.slice(above.length + 1) : path;
}
/** Whether a folder on a server is this project. `undefined`: nobody can tell. */
export function isProject(origin: string | null | undefined, { address, project }: Pick<CodeRef, "address" | "project">): boolean | undefined {
  if (origin == null) return undefined;
  return projectAt(origin, { address })?.toLowerCase() === project.toLowerCase();
}

// ---- The projects on the left ----

/** Those that were used last, of all accounts in turn. */
export function firstFollowed(all: readonly { account: string; projects: readonly CodeProject[] }[]): Followed[] {
  const found: Followed[] = [];
  const longest = Math.max(0, ...all.map(({ projects }) => projects.length));
  for (let i = 0; i < longest && found.length < FIRST_FOLLOWED; i++) {
    for (const { account, projects } of all) {
      const project = projects[i];
      if (project && !project.archived && found.length < FIRST_FOLLOWED) found.push({ account, path: project.path });
    }
  }
  return found;
}

/** What is in the storage of the page. Anything else is as if the user had not chosen. */
export function readFollowed(text: string | null): Followed[] | undefined {
  try {
    const all: unknown = JSON.parse(text ?? "null");
    const isOne = (one: Partial<Followed> | null): boolean => typeof one?.account === "string" && typeof one.path === "string";
    return Array.isArray(all) && all.every(isOne) ? all.slice(0, MOST_FOLLOWED).map(({ account, path }: Followed) => ({ account, path })) : undefined;
  } catch {
    return undefined;
  }
}

/** The words that begin in the field. The user changes them. */
export function firstTask(item: Pick<Item, "app" | "kind">, view: View, { failed, open }: { failed: number; open: number }): string {
  const name = requestName(item.app);
  if (item.kind === "issue") return `Fix this issue and propose a ${name}.`;
  if (view === "review") return `Review this ${name}. Don't change anything.`;
  const parts = [failed > 0 && (failed === 1 ? "fix the check that failed" : "fix the checks that failed"), open > 0 && (open === 1 ? "answer the comment" : "answer the comments")].filter(Boolean).join(" and ");
  return parts === "" ? `Go on with this ${name}.` : `${parts[0]!.toUpperCase()}${parts.slice(1)}.`;
}

/** A name for a branch, from what the work is called. */
export function branchName(title: string): string {
  const words = plain(title).replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 40).replace(/-+$/, "");
  return `ade/${words || "changes"}`;
}

/** Where the text of a request says which issue it ends. Both code hosts read this. */
export const closes = (ref: CodeRef): string => `Closes #${ref.number}`;
export const openIn = (app: CodeHostKind): string => `Open in ${hostName(app)}`;
