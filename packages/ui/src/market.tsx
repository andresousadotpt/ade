import type { CodeAccount, MadeAccount, MarketApp, Server, ToolAccount, ToolApp } from "@ade/client";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { AccountDialog, ConnectDialog, RenewDialog } from "./account-dialogs.tsx";
import { accountName, appState, needsYou, needsToken, place, programName, rightsWords, stateWords } from "./account-words.ts";
import { closeMarket, computer, getScreen, openMarket, type MarketPage } from "./app.ts";
import { AppIcon } from "./app-icon.tsx";
import { AppLogo } from "./app-logo.tsx";
import { AppHead, Back, Columns, isList, pagesOf, type From } from "./app-parts.tsx";
import { APPS, type App } from "./apps.ts";
import { getNow, subscribeNow } from "./clock.ts";
import { client, useConnected, useServers } from "./core.ts";
import { Icon } from "./icons.tsx";
import { AgentsPage, MarketSearch } from "./market-agents.tsx";
import { connectedAs, EntryPage, EntryRow, fromMarket, ListNote, useMarketApps } from "./market-apps.tsx";
import { appTexts, CATEGORIES, categoryName, entryFinder, searchMarket } from "./market-words.ts";
import { moveFocus, PageView, SectionView, shown, words, type Row } from "./page.tsx";
import { serverName } from "./server-words.ts";
import { AddToolDialog, RenewToolDialog } from "./tool-dialogs.tsx";
import { ToolPage } from "./tool-page.tsx";
import { needsUser, placeText, toolAccountName, toolAccountState, toolAppState } from "./tool-words.ts";
import { useToolApps, type ServerApps } from "./use-tool-apps.ts";
import "./market.css";

// The section Marketplace, from the mockups 01, 03 and 15: the apps by their categories, and a page for each with its accounts. The pages of
// connected apps are in tool-page.tsx, those of the registry in market-apps.tsx, and the agents in market-agents.tsx.

type Filter = "all" | "connected" | "needs";
const FILTERS: [Filter, string][] = [["all", "All"], ["connected", "Connected"], ["needs", "Needs attention"]];
/** Of what a search found, until the user wants more. */
const SHOWN = 40;
/** Of a category, in the list of all of them. */
const FIRST = 6;
/** GitHub and GitLab. */
const OWN_CATEGORY = "coding";

/** Asks again when one of them changed. */
function useAccounts() {
  const connected = useConnected();
  const [accounts, setAccounts] = useState<CodeAccount[]>();
  const [problem, setProblem] = useState("");
  const turn = useRef(0);
  const load = useCallback(() => {
    const mine = ++turn.current;
    client.home.codeAccounts().then(
      (next) => { if (mine === turn.current) { setAccounts(next); setProblem(""); } },
      (error: unknown) => { if (mine === turn.current) setProblem(words(error)); },
    );
  }, []);
  useEffect(() => {
    if (connected) load();
    return client.home.onCode(load);
  }, [connected, load]);
  return { accounts, problem, load };
}

export default function Market({ page }: { page: MarketPage }) {
  const { accounts, problem, load } = useAccounts();
  const now = useSyncExternalStore(subscribeNow, getNow);
  const nav = useRef<HTMLElement>(null);
  const [connecting, setConnecting] = useState<App>();
  const [done, setDone] = useState<{ app: string; said: string }>();
  const servers = useServers();
  const connected = useToolApps(servers);
  const ready = servers.filter(({ state }) => state === "ready");
  const [adding, setAdding] = useState(false);
  /** An account whose sign-in ended, from the list. */
  const [renewing, setRenewing] = useState<Renewing>();
  const over = (said: string) => {
    setDone({ app: "apps", said });
    setRenewing(undefined);
  };
  /** An app of the registry that is being connected. */
  const [taking, setTaking] = useState<MarketApp>();
  const market = useMarketApps();
  const app = APPS.find(({ id }) => id === page);
  const tool = typeof page !== "string" && "app" in page ? page : undefined;
  const entry = typeof page !== "string" && "entry" in page ? page.entry : undefined;
  const at = tool && connected.all.find(({ server }) => server.key === tool.server);
  const toolApp = at?.apps.find(({ id }) => id === tool!.app);
  const find = useMemo(() => entryFinder(market.list?.apps ?? []), [market.list]);
  /** Where a page of an app goes back to. */
  const list = useRef<From>("apps");
  if (isList(page)) list.current = page;
  const from = list.current;
  const waiting = (accounts ?? []).filter((account) => needsYou(account, now)).length + connected.all.flatMap(({ apps }) => apps.flatMap((one) => one.accounts.filter(needsUser))).length;

  useLayoutEffect(() => nav.current!.querySelector<HTMLElement>("[aria-current]")?.focus(), []);
  useEffect(() => {
    const keyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing || event.defaultPrevented || document.querySelector("dialog[open]")) return;
      event.preventDefault();
      closeMarket();
      document.querySelector<HTMLElement>('[data-testid="rail-market"]')?.focus();
    };
    window.addEventListener("keydown", keyDown);
    return () => window.removeEventListener("keydown", keyDown);
  }, []);
  const connect = (one: App) => {
    setDone(undefined);
    setConnecting(one);
  };
  // Its last account is gone, and so is its page.
  const isGone = at !== undefined && !toolApp;
  useEffect(() => {
    if (!isGone) return;
    setDone((last) => last && { ...last, app: "apps" });
    openMarket("apps");
  }, [isGone]);
  const made = (server: Server, { app: id }: MadeAccount, said: string) => {
    connected.load(server.key);
    setAdding(false);
    setTaking(undefined);
    setDone({ app: id, said });
    openMarket({ server: server.key, app: id });
  };
  const say = (of: App, said: string) => {
    setDone({ app: of.id, said });
    load();
  };
  const trouble = problem && <p className="settings-note" role="alert">{problem} <button type="button" className="quiet-button" onClick={load}>Try again</button></p>;
  const unread = connected.problems.map(({ server, words: said }) => <p key={server.key} className="settings-note" role="alert">{servers.length > 1 ? `${serverName(server)}: ` : ""}{said} <button type="button" className="quiet-button" onClick={() => connected.load(server.key)}>Try again</button></p>);
  return (
    <div className="settings" data-testid="market">
      <nav ref={nav} aria-label="Marketplace" onKeyDown={(event) => moveFocus(event, [...nav.current!.querySelectorAll<HTMLElement>("button")])}>
        <h1>Marketplace</h1>
        <div className="settings-group">
          <button type="button" data-testid="market-apps" aria-current={page !== "agents" || undefined} onClick={() => openMarket("apps")}>
            <Icon name="servers" /><span>Apps</span>{waiting > 0 && <small>{waiting} {waiting === 1 ? "needs" : "need"} you</small>}
          </button>
          <button type="button" data-testid="market-agents" aria-current={page === "agents" || undefined} onClick={() => openMarket("agents")}><Icon name="bot" /><span>Agents</span></button>
        </div>
      </nav>
      {page === "agents" ? <AgentsPage servers={servers} first={getScreen().marketServer} now={now} />
        : entry !== undefined ? <EntryPage key={entry} from={from} app={market.list?.apps.find(({ id }) => id === entry)} servers={ready} here={connectedFrom(market.list?.apps.find(({ id }) => id === entry), connected.all)} connect={() => setTaking(market.list?.apps.find(({ id }) => id === entry))} />
        : app ? <AppPage key={app.id} from={from} app={app} accounts={accounts?.filter(({ kind }) => kind === app.id)} now={now} trouble={trouble} done={done?.app === app.id ? done.said : ""} connect={() => connect(app)} clear={() => setDone(undefined)} say={(said) => say(app, said)} />
        : toolApp && at ? <ToolPage key={`${at.server.key} ${toolApp.id}`} server={at.server} several={servers.length > 1} app={toolApp} entry={find(toolApp.place)} from={from} projects={at.projects} now={now} trouble={unread} done={done?.app === toolApp.id ? done.said : ""} say={(said) => setDone({ app: toolApp.id, said })} /> : (
        <PageView
          key={from === "apps" ? "" : from.category} back={from === "apps" ? undefined : <Back to="apps" />}
          name={from === "apps" ? "Apps" : categoryName(from.category)} about="Connect the services that you work with. Each one can have several accounts." testId="market-page">
          {trouble}
          {unread}
          {done?.app === "apps" && <p className="settings-note" role="status" data-testid="market-done">{done.said}</p>}
          <AppLists accounts={accounts} connected={connected.all} find={find} category={from === "apps" ? undefined : from.category} several={servers.length > 1} market={market} now={now} connect={connect} take={ready.length > 0 ? (one) => { setDone(undefined); setTaking(one); } : undefined} add={ready.length > 0 && <button type="button" className="primary with-icon" data-testid="tool-add-open" onClick={() => { setDone(undefined); setAdding(true); }}><Icon name="plus" />Add an app</button>} renew={(next) => { setDone(undefined); setRenewing(next); }} />
        </PageView>
      )}
      {adding && ready.length > 0 && <AddToolDialog servers={ready} close={() => setAdding(false)} finish={made} />}
      {taking && ready.length > 0 && <AddToolDialog key={taking.id} servers={ready} from={fromMarket(taking)} picture={<AppLogo name={taking.name} app={taking} />} close={() => setTaking(undefined)} finish={made} />}
      {renewing && ("code" in renewing ? <RenewDialog account={renewing.code} close={() => setRenewing(undefined)} finish={() => { load(); over(`${shown(accountName(renewing.code))} has a new token.`); }} />
        : <RenewToolDialog server={renewing.server} app={renewing.app} account={renewing.account} picture={<AppLogo name={renewing.app.name} app={find(renewing.app.place)} />} close={() => setRenewing(undefined)} finish={over} />)}
      {connecting && (
        <ConnectDialog app={connecting} close={() => setConnecting(undefined)} finish={(account) => {
          say(connecting, `${shown(accountName(account))} is connected.`);
          setConnecting(undefined);
          openMarket(connecting.id);
        }} />
      )}
    </div>
  );
}

const connectedFrom = (app: MarketApp | undefined, all: ServerApps[]) => (app ? connectedAs(app, all) : []);

type Lists = { accounts: CodeAccount[] | undefined; connected: ServerApps[]; find: ReturnType<typeof entryFinder>; /** Only this one. */ category: string | undefined; several: boolean; market: ReturnType<typeof useMarketApps>; now: number; connect: (app: App) => void; take: ((app: MarketApp) => void) | undefined; add: ReactNode; renew: (what: Renewing) => void };
/** What gets a new sign-in. */
type Renewing = { server: Server; app: ToolApp; account: ToolAccount } | { code: CodeAccount };
/** What is connected, what ADE has chosen, and what a search found. */
function AppLists({ accounts, connected, find, category, several, market: { list, problem, looking, look }, now, connect, take, add, renew }: Lists) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [asked, setAsked] = useState<{ query: string; ids?: string[]; problem?: string }>();
  const [all, setAll] = useState(false);
  const text = query.trim();
  const accountsOf = ({ id }: App) => accounts?.filter(({ kind }) => kind === id) ?? [];
  const isIn = (one: string | undefined) => category === undefined || one === category;
  const own = searchMarket(isIn(OWN_CATEGORY) ? [...APPS] : [], query, ({ name, about }) => [name, about]);
  const tools = searchMarket(connected.flatMap(({ server, apps }) => apps.map((app) => ({ server, app, entry: find(app.place) }))).filter(({ entry }) => isIn(entry?.pick?.category)), query, ({ app }) => [app.name, app.says, placeText(app.place)]);
  const entries = (list?.apps ?? []).filter((app) => connectedAs(app, connected).length === 0);
  const picks = searchMarket(entries.filter(({ pick }) => pick && isIn(pick.category)), query, appTexts);
  const answer = asked?.query === text ? asked : undefined;
  const ids = new Set(answer?.ids);
  const others = entries.filter(({ pick }) => !pick);
  const fits = new Set(searchMarket(others, query, appTexts));
  const found = text === "" || category !== undefined ? [] : others.filter((app) => ids.has(app.id) || fits.has(app));
  const needs = filter === "needs";
  const mine = own.filter((app) => (needs ? accountsOf(app).some((account) => needsYou(account, now)) : accountsOf(app).length > 0));
  const shownTools = tools.filter(({ app }) => !needs || app.accounts.some(needsUser));
  const free = filter === "all" ? own.filter((app) => accountsOf(app).length === 0) : [];
  const search = () => {
    setAsked({ query: text });
    setAll(false);
    client.home.searchMarket(text).then((next) => setAsked((last) => (last?.query === text ? { query: text, ids: next } : last)), (error: unknown) => setAsked((last) => (last?.query === text ? { query: text, problem: words(error) } : last)));
  };
  const row = (app: MarketApp) => <EntryRow key={app.id} app={app} connect={take && app.pick && app.looksLike === null && !app.hidden ? () => take(app) : undefined} />;
  const many = mine.length + shownTools.length;
  const freeRow = (app: App) => <AppRow key={app.id} app={app} accounts={accounts && []} now={now} connect={() => connect(app)} renew={() => {}} />;
  const groups = CATEGORIES.map(([id, name]) => ({ id, name, rows: [...(id === OWN_CATEGORY ? free.map(freeRow) : []), ...picks.filter(({ pick }) => pick!.category === id).map(row)] }));
  /** Under their categories, until the user looks for something. */
  const grouped = text === "" && category === undefined;
  const busy = answer !== undefined && !answer.ids && answer.problem === undefined;
  return (
    <>
      <MarketSearch count={category !== undefined ? `Search ${categoryName(category)}` : list ? `Search ${list.apps.length + APPS.length} apps` : "Search apps"} change={(next) => { setQuery(next); setAll(false); }} filters={FILTERS} filter={filter} pick={setFilter} action={add} />
      {problem && <p className="settings-note" role="alert">{problem}</p>}
      {many > 0 && (
        <section data-testid="market-connected">
          <h2>Connected <small>{many}</small></h2>
          <ul className="apps">
            {mine.map((app) => <AppRow key={app.id} app={app} accounts={accountsOf(app)} now={now} connect={() => connect(app)} renew={(code) => renew({ code })} />)}
            {shownTools.map(({ server, app, entry }) => <ToolRow key={`${server.key} ${app.id}`} server={server} several={several} app={app} entry={entry} renew={(account) => renew({ server, app, account })} />)}
          </ul>
        </section>
      )}
      {filter === "all" && grouped && groups.map(({ id, name, rows }) => rows.length > 0 && (
        <section key={id} data-testid="market-category" data-name={id}>
          <h2>{name} <small>{rows.length}</small>{rows.length > FIRST && <button type="button" className="quiet-button" data-testid="market-all" aria-label={`See all of ${name}`} onClick={() => openMarket({ category: id })}>See all</button>}</h2>
          <ul className="apps">{rows.slice(0, FIRST)}</ul>
        </section>
      ))}
      {filter === "all" && !grouped && free.length + picks.length > 0 && (
        <section data-testid="market-available">
          <h2>Available <small>{free.length + picks.length}</small></h2>
          <ul className="apps">
            {free.map(freeRow)}
            {picks.map(row)}
          </ul>
        </section>
      )}
      {filter === "all" && text !== "" && category === undefined && (
        <section data-testid="market-found">
          <h2>From the registry {found.length > 0 && <small>{found.length}</small>}</h2>
          <p className="settings-note">Everybody can put an app there. The registry checks who the publisher is. Nobody checks what an app does.</p>
          {found.length > 0 && <ul className="apps">{(all ? found : found.slice(0, SHOWN)).map(row)}</ul>}
          {!all && found.length > SHOWN && <button type="button" className="quiet-button" data-testid="market-more" onClick={() => setAll(true)}>Show all {found.length}</button>}
          {answer?.ids ? <p className="settings-note" role="status" data-testid="market-searched">{answer.ids.length === 0 ? "The registry has nothing for these words." : `The registry has ${answer.ids.length === 100 ? "100 or more" : answer.ids.length} for these words.`}</p>
            : <p className="settings-note" role="status"><button type="button" className="secondary with-icon" data-testid="market-search-registry" disabled={busy} onClick={search}><Icon name="search" />{busy ? "Searching" : "Search the registry"}</button> <span>This sends “{shown(text)}” to registry.modelcontextprotocol.io.</span></p>}
          {answer?.problem !== undefined && <p className="dialog-error" role="alert" data-testid="market-search-problem">{answer.problem}</p>}
        </section>
      )}
      {many + free.length + picks.length === 0 && (text === "" || category !== undefined) && <p className="settings-note" data-testid="market-none">{text !== "" ? "Nothing here has these words." : needs ? "Nothing needs you." : "Nothing is connected yet."}</p>}
      <ListNote list={list} now={now} looking={looking} look={() => look(true)} />
    </>
  );
}

/** The one thing that waits for the user, when a new sign-in is all that it needs. */
const onlyOne = <T,>(waiting: T[], can: (one: T) => boolean): T | undefined => (waiting.length === 1 && can(waiting[0]!) ? waiting[0] : undefined);

function AppRow({ app, accounts, now, connect, renew }: { app: App; accounts: CodeAccount[] | undefined; now: number; connect: () => void; renew: (account: CodeAccount) => void }) {
  const waits = onlyOne((accounts ?? []).filter((account) => needsYou(account, now)), (account) => needsToken(account, now));
  const state = waits ? stateWords(waits, now) : accounts && appState(accounts, now);
  return (
    <li data-testid="app" data-name={app.id}>
      <AppIcon app={app.id} />
      <button type="button" className="app-name" data-testid="app-open" onClick={() => openMarket(app.id)}><span>{app.name}</span><small>{app.about}</small></button>
      {state ? <span className={`status ${state.tone}`}><span className="code-order">{shown(state.words)}</span></span>
        : accounts && <button type="button" className="secondary with-icon" data-testid="app-connect" aria-label={`Connect ${app.name}`} onClick={connect}><Icon name="plus" />Connect</button>}
      {waits && <button type="button" className="secondary" data-testid="app-renew" aria-label={`Renew ${shown(accountName(waits))} of ${app.name}`} onClick={() => renew(waits)}>Renew</button>}
    </li>
  );
}

function ToolRow({ server, several, app, entry, renew }: { server: Server; several: boolean; app: ToolApp; entry: MarketApp | undefined; renew: (account: ToolAccount) => void }) {
  const waits = server.state === "ready" ? onlyOne(app.accounts.filter(needsUser), ({ how }) => how !== "none") : undefined;
  const state = waits ? toolAccountState(waits) : toolAppState(app);
  return (
    <li data-testid="tool-app" data-name={app.name}>
      <AppLogo name={app.name} app={entry} />
      <button type="button" className="app-name" data-testid="tool-app-open" onClick={() => openMarket({ server: server.key, app: app.id })}><span className="code-order">{shown(app.name)}</span><small className="code-order">{several ? `${serverName(server)}. ` : ""}{shown(entry?.about || placeText(app.place))}</small></button>
      <span className={`status ${state.tone}`}><span className="code-order">{shown(state.words)}</span></span>
      {waits && <button type="button" className="secondary" data-testid="tool-app-renew" aria-label={`Reconnect ${shown(toolAccountName(waits, app.place))} of ${shown(app.name)}`} onClick={() => renew(waits)}>Reconnect</button>}
    </li>
  );
}

type Open = { dialog: "account" | "renew"; id: string };
type Of = { app: App; from: From; accounts: CodeAccount[] | undefined; now: number; trouble: ReactNode; done: string; connect: () => void; clear: () => void; say: (said: string) => void };

function AppPage({ app, from, accounts, now, trouble, done, connect, clear, say }: Of) {
  const [open, setOpen] = useState<Open>();
  const close = () => setOpen(undefined);
  const finish = (said: string) => {
    say(said);
    close();
  };
  const show = (next: Open) => {
    clear();
    setOpen(next);
  };
  const rows = (accounts ?? []).map((account): Row => {
    const { id, kind, address, login, how, rights, givenName } = account;
    const about = [
      ...(givenName === null ? [] : [login]), place(address), how === "token" ? "with a token" : `through ${programName(kind)}`,
      ...(rightsWords(kind, rights)?.more.length ? ["can do more than read"] : []),
    ];
    const name = shown(accountName(account));
    return {
      id, name: accountName(account), about: about.join(", "), icon: <Icon name="person" />, state: stateWords(account, now), testId: "account", dataName: login,
      control: (
        <>
          {needsToken(account, now) && <button type="button" className="secondary" data-testid="account-renew" aria-label={`Renew ${name}`} onClick={() => show({ dialog: "renew", id })}>Renew</button>}
          <button type="button" className="secondary" data-testid="account-open" aria-label={`Details of ${name}`} onClick={() => show({ dialog: "account", id })}>Details</button>
        </>
      ),
    };
  });
  const chosen = open && accounts?.find(({ id }) => id === open.id);
  return (
    <section className="settings-page" data-testid="app-page" data-name={app.id} aria-label={app.name}>
      <div>
        <Back to={from} />
        <AppHead logo={<AppIcon app={app.id} />} name={app.name} about={app.about} state={accounts && (appState(accounts, now) ?? { words: "Not connected", tone: "info" })}>
          {accounts && <button type="button" className="primary with-icon" data-testid="account-add" onClick={connect}><Icon name="plus" />{accounts.length === 0 ? "Connect" : "Add account"}</button>}
        </AppHead>
        <Columns facts={[
          ["Developer", app.name],
          ["Category", categoryName(OWN_CATEGORY)],
          ["Connected by", "ADE itself, without another program"],
          ["Address", app.address],
          ["Sign-in", app.signIn],
          ["Accounts are kept", `Encrypted on ${computer === "This Mac" ? computer : "this computer"}. ADE gives their tokens to no agent and no other server`],
          ...pagesOf(app),
        ]}>
            <SectionView
              section={{
                title: "Accounts", rows,
                note: (
                  <>
                    {trouble}
                    {accounts?.length === 0 && <p className="settings-note" data-testid="account-none">None yet. ADE asks {app.name} nothing before you connect one.</p>}
                    <p className="settings-note" role="status" data-testid="account-done">{done}</p>
                  </>
                ),
              }}
            />
        </Columns>
      </div>
      {open && chosen && (open.dialog === "renew" ? <RenewDialog key={chosen.id} account={chosen} close={close} finish={() => finish(`${shown(accountName(chosen))} has a new token.`)} />
        : <AccountDialog key={chosen.id} account={chosen} now={now} close={close} renew={() => show({ dialog: "renew", id: chosen.id })} finish={finish} />)}
    </section>
  );
}
