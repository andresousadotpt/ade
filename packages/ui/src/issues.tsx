import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { accountName, hostName } from "./account-words.ts";
import { AppIcon } from "./app-icon.tsx";
import { closeIssues, openMarket, showIssues, type IssuesPage } from "./app.ts";
import { getNow, subscribeNow } from "./clock.ts";
import { client, useConnected } from "./core.ts";
import { Icon, type IconName } from "./icons.tsx";
import { IssueDetail } from "./issue-detail.tsx";
import { filterItems, itemName, lastPart, MOST_FOLLOWED, projectKey, refKey, searchItems, sessionsOf, viewKey, type Followed, type Item, type ItemFilter, type Mark, type View } from "./issue-lists.ts";
import { AGAIN, getIssues, issuesVersion, listOf, loadAccounts, loadAll, loadList, loadMarks, loadMore, markOf, subscribeIssues } from "./issue-store.ts";
import { Filters, OnlyLine, type FilterKind } from "./session-filter.tsx";
import { FollowDialog } from "./issue-projects.tsx";
import { moveFocus, shown } from "./page.tsx";
import { age, statusOf } from "./session-list.ts";
import "./settings.css";
import "./market.css";
import "./issues.css";

// The section Issues and reviews, from the mockups 13 and 14. See docs/issues.md.

const LISTS: readonly { id: Exclude<View, Followed>; name: string; icon: IconName; search: string; none: string }[] = [
  { id: "review", name: "Needs your review", icon: "request", search: "Search what needs your review", none: "Nobody waits for your review." },
  { id: "created", name: "Created by you", icon: "branch", search: "Search your pull and merge requests", none: "You have no open pull or merge request." },
  { id: "assigned", name: "Assigned to you", icon: "issue", search: "Search issues", none: "No open issue is assigned to you." },
  { id: "all", name: "All issues", icon: "servers", search: "Search issues", none: "The projects on the left have no open issue." },
];
const TONES: Record<Mark["tone"], string> = { error: "error", running: "running", allowed: "allowed", needs_you: "needs_you", info: "info" };

/** Draws again when GitHub or GitLab said something new. */
export const useIssues = () => {
  useSyncExternalStore(subscribeIssues, issuesVersion);
  return getIssues();
};

export default function Issues({ page }: { page: IssuesPage }) {
  const { accounts, followed, problem } = useIssues();
  const connected = useConnected();
  const { view, open } = page;
  const [query, setQuery] = useState("");
  const [choosing, setChoosing] = useState(false);
  const nav = useRef<HTMLElement>(null);
  const list = listOf(view);
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const [filter, setFilter] = useState<ItemFilter>({});
  const isFiltered = Object.values(filter).some((value) => value !== undefined);
  const found = filterItems(searchItems(list.items, query), filter, sessions);
  const good = accounts?.filter(({ state }) => state === "ok").map(({ id }) => id).join() ?? "";
  const chosen = followed?.map(viewKey).join() ?? "";

  useEffect(() => { if (connected) void loadAccounts(); }, [connected]);
  useEffect(() => {
    if (good === "") return;
    loadAll(view);
    const look = () => { if (document.visibilityState === "visible") void loadList(view); };
    const timer = setInterval(look, AGAIN);
    document.addEventListener("visibilitychange", look);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", look);
    };
  }, [viewKey(view), good, chosen]);
  useEffect(() => { if (view === "created") void loadMarks(found); }, [viewKey(view), found.slice(0, 10).map(refKey).join()]);
  useLayoutEffect(() => nav.current!.querySelector<HTMLElement>("[aria-current]")?.focus(), []);
  useEffect(() => {
    const keyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing || event.defaultPrevented || document.querySelector("dialog[open], .popover")) return;
      event.preventDefault();
      closeIssues();
      document.querySelector<HTMLElement>('[data-testid="rail-issues"]')?.focus();
    };
    window.addEventListener("keydown", keyDown);
    return () => window.removeEventListener("keydown", keyDown);
  }, []);

  const pick = (next: View) => {
    setQuery("");
    setFilter({});
    showIssues({ view: next, open: undefined });
  };
  const one = typeof view === "string" ? LISTS.find(({ id }) => id === view)! : undefined;
  const stop = useCallback(() => setChoosing(false), []);
  return (
    <div className="issues" data-testid="issues" data-open={open !== undefined || undefined}>
      <nav ref={nav} className="issue-nav" aria-label="Issues and reviews" onKeyDown={(event) => moveFocus(event, [...nav.current!.querySelectorAll<HTMLElement>("button")])}>
        <h1>Issues and reviews</h1>
        <div className="settings-group">
          {LISTS.map(({ id, name, icon }) => (
            <button key={id} type="button" data-testid="issue-list" data-list={id} aria-current={view === id || undefined} onClick={() => pick(id)}>
              <Icon name={icon} /><span>{name}</span><Count view={id} />
            </button>
          ))}
        </div>
        {followed && accounts && accounts.length > 0 && (
          <div className="settings-group">
            <h2>Projects</h2>
            {followed.map((project) => {
              const account = accounts.find(({ id }) => id === project.account);
              return account && (
                <button key={viewKey(project)} type="button" data-testid="issue-project" title={`${shown(project.path)}, ${shown(accountName(account))}`} aria-current={viewKey(view) === viewKey(project) || undefined} onClick={() => pick(project)}>
                  <AppIcon app={account.kind} /><span className="cut code-order">{shown(lastPart(project.path))}</span><small>{hostName(account.kind)}</small>
                </button>
              );
            })}
            <button type="button" data-testid="issue-follow" onClick={() => setChoosing(true)}><Icon name="plus" /><span>Choose projects</span></button>
          </div>
        )}
      </nav>
      {accounts?.length === 0 ? <Nobody /> : (
        <>
          <section className="issue-list" aria-label={one?.name ?? shown((view as Followed).path)}>
            <div className="issue-search"><label>
              <Icon name="search" />
              <input key={viewKey(view)} type="text" data-testid="issue-search" placeholder={one?.search ?? `Search ${shown(lastPart((view as Followed).path))}`} aria-label="Search what is in this list" spellCheck={false} onInput={(event) => setQuery(event.currentTarget.value)} />
            </label><Filters kinds={filterKinds(list.items)} filter={filter} change={setFilter} /></div>
            {isFiltered && <OnlyLine words={filterWords(list.items, filter)} all="Show all of this list" clear={() => setFilter({})} />}
            <div className="issue-rows" data-testid="issue-rows" aria-busy={list.loading} onKeyDown={(event) => moveFocus(event, [...event.currentTarget.querySelectorAll<HTMLElement>("button")])}>
              {[problem, ...list.problems].filter(Boolean).map((words) => <p key={words} className="settings-note" role="alert">{words} <button type="button" className="quiet-button" onClick={() => (problem ? void loadAccounts() : void loadList(view, 0))}>Try again</button></p>)}
              {found.map((item) => <ItemRow key={refKey(item)} item={item} view={view} open={open !== undefined && refKey(open) === refKey(item)} />)}
              {accounts && list.empty && list.items.length === 0 && <p className="note">Loading</p>}
              {!list.empty && !list.loading && list.problems.length === 0 && found.length === 0 && (
                <p className="note" data-testid="issue-none">
                  {query !== "" || isFiltered ? `Nothing in this list ${isFiltered ? "fits" : "has these words"}.${list.more ? " Only what is loaded was searched." : ""}` : view === "all" && followed?.length === 0 ? "Choose the projects whose issues you want to see." : one?.none ?? "This project has nothing open."}
                </p>
              )}
              {list.more && <button type="button" className="quiet-button issue-more" data-testid="issue-more" disabled={list.loading} onClick={() => void loadMore(view)}>{list.loading ? "Loading" : "Show more"}</button>}
            </div>
          </section>
          {open ? <IssueDetail key={refKey(open)} item={list.items.find((item) => refKey(item) === refKey(open)) ?? open} view={view} close={() => showIssues({ view, open: undefined })} />
            : <section className="issue-detail issue-nothing" aria-label="Nothing is open"><p className="note">Choose one to read it and to start a session from it.</p></section>}
        </>
      )}
      {choosing && accounts && <FollowDialog accounts={accounts} followed={followed ?? []} most={MOST_FOLLOWED} close={stop} />}
    </div>
  );
}

const KINDS = { issue: "Issues", change: "Requests" } as const;
const WORK = { with: "With a session", without: "Without a session" } as const;

/** Only what makes a difference in this list. */
function filterKinds(items: readonly Item[]): FilterKind<keyof ItemFilter>[] {
  const sorted = (choices: Map<string, string>) => [...choices].sort(([, a], [, b]) => a.localeCompare(b));
  const projects = sorted(new Map(items.map((item) => [projectKey(item), shown(lastPart(item.project))])));
  const labels = sorted(new Map(items.flatMap((item) => item.labels.map((label) => [label, shown(label)]))));
  const kinds = new Set(items.map(({ kind }) => kind));
  return [
    { kind: "session", title: "Work", choices: Object.entries(WORK) },
    ...(kinds.size > 1 ? [{ kind: "kind" as const, title: "Kind", choices: Object.entries(KINDS) }] : []),
    ...(projects.length > 1 ? [{ kind: "project" as const, title: "Project", choices: projects }] : []),
    ...(labels.length > 0 ? [{ kind: "label" as const, title: "Label", choices: labels }] : []),
  ];
}

function filterWords(items: readonly Item[], { kind, project, label, session }: ItemFilter): string {
  const of = items.find((item) => projectKey(item) === project);
  return [session && WORK[session], kind && KINDS[kind], project !== undefined && shown(of ? lastPart(of.project) : lastPart(project)), label !== undefined && shown(label)].filter(Boolean).join(", ");
}

function Count({ view }: { view: View }) {
  const { items, more, empty } = listOf(view);
  return empty || getIssues().accounts?.length === 0 ? null : <small data-testid="issue-count">{items.length}{more && "+"}</small>;
}

function Nobody() {
  return (
    <section className="issue-detail issue-nothing" aria-label="No account">
      <p>Connect GitHub or GitLab to see your issues and requests here.</p>
      <button type="button" className="primary" data-testid="issue-connect" onClick={() => openMarket("apps")}>Open the Marketplace</button>
    </section>
  );
}

const SIGNS: Record<Item["state"], string> = { open: "allowed", closed: "", merged: "merged" };

function ItemRow({ item, view, open }: { item: Item; view: View; open: boolean }) {
  const now = useSyncExternalStore(subscribeNow, getNow);
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const [session] = sessionsOf(sessions, item);
  const working = session && !session.settled && session.status !== "done" ? statusOf(session, now) : undefined;
  const mark: Mark | undefined = working ? { ...working, tone: session!.status === "needs_you" ? "needs_you" : "running" } : view === "created" ? markOf(item) : undefined;
  return (
    <button type="button" className="issue-row" data-testid="issue" data-number={item.number} aria-current={open || undefined} onClick={() => showIssues({ view, open: item })}>
      <span className={`issue-sign ${item.draft ? "" : SIGNS[item.state]}`} title={item.draft ? "Draft" : undefined}><Icon name={item.kind === "issue" ? "issue" : "request"} /></span>
      <span className="issue-title cut">{shown(item.title)}</span>
      <span className="issue-age">{age(item.updatedAt, now)}</span>
      <span className="issue-about">
        <AppIcon app={item.app} />
        <span className="cut code-order">{shown(itemName(item))}</span>
        {item.draft && <span className="issue-label">Draft</span>}
        {item.labels.slice(0, 2).map((label) => <span key={label} className="issue-label cut">{shown(label)}</span>)}
      </span>
      {mark && <span className={`status with-icon ${TONES[mark.tone]}`} data-testid="issue-mark"><Icon name={mark.icon} />{mark.words}</span>}
    </button>
  );
}
