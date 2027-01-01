import type { CodeAccount, CodeCheck, CodeComment, CodeDetail, CodeItem, CodeProject, CodeRef } from "@ade/client";
import { problemWords } from "./account-words.ts";
import { client, frameStore } from "./core.ts";
import { checksMark, firstFollowed, mergeItems, readFollowed, refKey, sourceKey, sourcesOf, type Followed, type Item, type Mark, type Source, type View } from "./issue-lists.ts";

// What GitHub and GitLab said the last time. In memory only, so that a list is there at once when the user comes back to it.

/** The list on screen and the open item are asked again after this. */
export const AGAIN = 60_000;
/** The other lists, which only show how many there are, and what the checks of a row say. */
const LATER = 5 * 60_000;
/** Rows that say what their checks do. Each one is two requests. */
const MARKED = 10;
/** An item can have thousands of comments. */
const COMMENT_PAGES = 4;
const FOLLOWED = "ade:issue-projects";

type Part = { items: Item[]; /** How many pages were asked for. */ pages: number; next: string | null; at: number; problem: string; loading: boolean };
export type Opened = {
  detail: CodeDetail | undefined;
  comments: CodeComment[];
  /** There are more of them. */
  more: boolean;
  checks: CodeCheck[];
  /** Some checks can be missing. Undefined: nobody asked, or the sign-in may not see them. */
  partly: boolean | undefined;
  at: number;
  problem: string;
  loading: boolean;
};
export type ListState = { items: Item[]; more: boolean; loading: boolean; /** Nothing of it was ever here. */ empty: boolean; problems: string[] };
type State = { accounts: CodeAccount[] | undefined; followed: Followed[] | undefined; problem: string };

const { subscribe, changed } = frameStore();
const parts = new Map<string, Part>();
const opened = new Map<string, Opened>();
const marks = new Map<string, { mark: Mark | undefined; at: number; updatedAt: number }>();
let state: State = { accounts: undefined, followed: readFollowed(localStorage.getItem(FOLLOWED)), problem: "" };
/** Grows with each change, so that the screen knows when to look. */
let version = 0;
const news = () => {
  version++;
  changed();
};

export const subscribeIssues = subscribe;
export const issuesVersion = (): number => version;
export const getIssues = (): State => state;
const accountOf = (id: string): CodeAccount | undefined => state.accounts?.find((account) => account.id === id);
const asItem = (item: CodeItem, { id, kind, address }: CodeAccount): Item => ({ ...item, account: id, app: kind, address });

/** What is known of a list. Accounts come in their order, so the first one has the items that several see. */
export function listOf(view: View): ListState {
  const sources = sourcesOf(view, state.accounts ?? [], state.followed ?? []);
  const found = sources.map((source) => parts.get(sourceKey(source)));
  const problems = new Set(found.map((part) => part?.problem ?? "").filter(Boolean));
  return {
    items: mergeItems(found.map((part) => part?.items ?? [])),
    more: found.some((part) => part?.next != null), loading: found.some((part) => part?.loading), problems: [...problems],
    empty: found.every((part) => !part || (part.at === 0 && part.problem === "")) && sources.length > 0,
  };
}
export const openedOf = (ref: CodeRef): Opened | undefined => opened.get(refKey(ref));
export const markOf = (ref: CodeRef): Mark | undefined => marks.get(refKey(ref))?.mark;

/** `older`: one page more than before. */
async function loadPart(source: Source, older = false): Promise<void> {
  const key = sourceKey(source);
  const account = accountOf(source.account);
  const before = parts.get(key);
  if (!account || before?.loading) return;
  const pages = (before?.pages ?? 1) + (older ? 1 : 0);
  parts.set(key, { ...(before ?? { items: [], next: null, at: 0, problem: "" }), pages, loading: true });
  news();
  try {
    const items: Item[] = [];
    let next: string | null = null;
    for (let page = 0; page < pages && (page === 0 || next !== null); page++) {
      const answer: { items: CodeItem[]; next: string | null } = await client.home.codeItems(source.account, source.list, next);
      items.push(...answer.items.map((item) => asItem(item, account)));
      next = answer.next;
    }
    parts.set(key, { items, pages, next, at: Date.now(), problem: "", loading: false });
  } catch (error) {
    const { items = [], next = null, at = 0 } = before ?? {};
    parts.set(key, { items, next, at, pages: before?.pages ?? 1, problem: problemWords(error, account.kind), loading: false });
  }
  news();
}

/** Asks again for what is older than `age`. */
export function loadList(view: View, age = AGAIN): Promise<unknown> {
  const due = (source: Source) => {
    const part = parts.get(sourceKey(source));
    return !part || Date.now() - part.at >= age;
  };
  return Promise.all(sourcesOf(view, state.accounts ?? [], state.followed ?? []).filter(due).map((source) => loadPart(source)));
}
export const loadMore = (view: View): Promise<unknown> =>
  Promise.all(sourcesOf(view, state.accounts ?? [], state.followed ?? []).filter((source) => parts.get(sourceKey(source))?.next != null).map((source) => loadPart(source, true)));

/** All four, so that each one says how many it has. */
export function loadAll(view: View): void {
  void loadList(view);
  for (const other of ["review", "created", "assigned", "all"] as const) if (other !== view) void loadList(other, LATER);
}

let turn = 0;
/** The accounts that `followed` was made from. Undefined: the user chose it. */
let madeFrom = state.followed === undefined ? "" : undefined;
/** Nothing stays of an account that is not here any more. */
function forgetGone(accounts: CodeAccount[]): void {
  const here = new Set(accounts.map(({ id }) => id));
  const gone = [...parts].filter(([, { items }]) => items.some(({ account }) => !here.has(account)));
  if (gone.length === 0) return;
  for (const [key] of gone) parts.delete(key);
  opened.clear();
  marks.clear();
}

/** The accounts, and the projects that were used last when the user chose none. */
export async function loadAccounts(): Promise<void> {
  const mine = ++turn;
  try {
    const accounts = await client.home.codeAccounts();
    if (mine !== turn) return;
    state = { ...state, accounts, problem: "" };
    forgetGone(accounts);
    const good = accounts.filter(({ state }) => state === "ok");
    const from = good.map(({ id }) => id).join();
    if (madeFrom !== undefined && (from !== madeFrom || state.followed === undefined)) {
      const all = await Promise.all(good.map(({ id }) => client.home.codeProjects(id).then(({ projects }) => ({ account: id, projects }), () => ({ account: id, projects: [] as CodeProject[] }))));
      if (mine !== turn) return;
      madeFrom = from;
      state = { ...state, followed: firstFollowed(all) };
    }
  } catch (error) {
    if (mine !== turn) return;
    state = { ...state, problem: error instanceof TypeError ? "The server did not answer" : (error as Error).message };
  }
  news();
}

/** The projects on the left, from now on. */
export function follow(followed: Followed[]): void {
  localStorage.setItem(FOLLOWED, JSON.stringify(followed));
  madeFrom = undefined;
  state = { ...state, followed };
  news();
}

/** One item with its comments and its checks. What is known of it stays on screen until then. */
export async function loadItem(item: Item, age = AGAIN): Promise<void> {
  const key = refKey(item);
  const before = opened.get(key);
  if (before?.loading || (before && Date.now() - before.at < age)) return;
  const start: Opened = before ?? { detail: undefined, comments: [], more: false, checks: [], partly: undefined, at: 0, problem: "", loading: false };
  opened.set(key, { ...start, loading: true });
  news();
  const comments = async () => {
    const all: CodeComment[] = [];
    let next: string | null = null;
    for (let page = 0; page < COMMENT_PAGES && (page === 0 || next !== null); page++) {
      const answer: { comments: CodeComment[]; next: string | null } = await client.home.codeComments(item.account, item, next);
      all.push(...answer.comments);
      next = answer.next;
    }
    return { comments: all, more: next !== null };
  };
  try {
    const [detail, talk] = await Promise.all([client.home.codeItem(item.account, item), comments()]);
    // A sign-in can see a request and not its checks. That is no reason to show nothing.
    const found = detail.change && (await client.home.codeChecks(item.account, item, detail.change.commit).catch(() => undefined));
    opened.set(key, { detail, ...talk, checks: found?.checks ?? [], partly: found?.partly, at: Date.now(), problem: "", loading: false });
    if (detail.change) marks.set(key, { mark: checksMark(found ?? { checks: [], partly: true }, { app: item.app, change: detail.change }), at: Date.now(), updatedAt: detail.updatedAt });
  } catch (error) {
    opened.set(key, { ...start, problem: problemWords(error, item.app), loading: false });
  }
  news();
}
/** After something was sent there. */
export const reloadItem = (item: Item): Promise<void> => loadItem(item, 0);
/** A comment that was just written, before the next look. */
export function addComment(item: CodeRef, comment: CodeComment): void {
  const key = refKey(item);
  const before = opened.get(key);
  if (!before || before.comments.some(({ id }) => id === comment.id)) return;
  opened.set(key, { ...before, comments: [...before.comments, comment] });
  news();
}

/** A request that was just made, before the next look at the lists. */
export function addListed(item: CodeItem, account: CodeAccount): void {
  const key = sourceKey({ account: account.id, list: { list: "created" } });
  const part = parts.get(key);
  if (part) parts.set(key, { ...part, items: [asItem(item, account), ...part.items] });
  news();
}

let marking = false;
/** What the checks of the first rows do. One after the other, so that nobody asks for many things at once. */
export async function loadMarks(items: readonly Item[]): Promise<void> {
  if (marking) return;
  marking = true;
  try {
    for (const item of items.slice(0, MARKED)) {
      const known = marks.get(refKey(item));
      if (item.kind !== "change" || (known && known.updatedAt === item.updatedAt && Date.now() - known.at < LATER)) continue;
      const mark = await client.home.codeItem(item.account, item).then(async ({ change }) => (change ? checksMark(await client.home.codeChecks(item.account, item, change.commit), { app: item.app, change }) : undefined)).catch(() => undefined);
      marks.set(refKey(item), { mark, at: Date.now(), updatedAt: item.updatedAt });
      news();
    }
  } finally {
    marking = false;
  }
}

client.home.onCode(() => void loadAccounts());
