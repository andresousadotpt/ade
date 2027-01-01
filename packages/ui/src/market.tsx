import type { CodeAccount, MadeAccount, MarketApp, Server, ToolApp } from "@ade/client";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { AccountDialog, ConnectDialog, RenewDialog } from "./account-dialogs.tsx";
import { accountName, appState, needsYou, needsToken, place, programName, rightsWords, stateWords } from "./account-words.ts";
import { closeMarket, computer, openMarket, type MarketPage } from "./app.ts";
import { AppIcon } from "./app-icon.tsx";
import { APPS, type App } from "./apps.ts";
import { getNow, subscribeNow } from "./clock.ts";
import { client, useConnected, useServers } from "./core.ts";
import { Icon } from "./icons.tsx";
import { AgentsPage, MarketSearch } from "./market-agents.tsx";
import { connectedAs, EntryPage, EntryRow, fromMarket, ListNote, useMarketApps } from "./market-apps.tsx";
import { appTexts, searchMarket } from "./market-words.ts";
import { moveFocus, PageView, SectionView, shown, words, type Row } from "./page.tsx";
import { serverName } from "./server-words.ts";
import { AddToolDialog } from "./tool-dialogs.tsx";
import { LetterIcon, ToolPage } from "./tool-page.tsx";
import { needsUser, placeText, toolAppState } from "./tool-words.ts";
import { useToolApps, type ServerApps } from "./use-tool-apps.ts";
import "./market.css";

// The section Marketplace, from the mockups 01, 03 and 15: the apps, and a page for each with its accounts. The pages of
// connected apps are in tool-page.tsx, those of the registry in market-apps.tsx, and the agents in market-agents.tsx.

type Filter = "all" | "connected" | "needs";
const FILTERS: [Filter, string][] = [["all", "All"], ["connected", "Connected"], ["needs", "Needs attention"]];
/** Of what a search found, until the user wants more. */
const SHOWN = 40;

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
  /** An app of the registry that is being connected. */
  const [taking, setTaking] = useState<MarketApp>();
  const market = useMarketApps();
  const app = APPS.find(({ id }) => id === page);
  const tool = typeof page === "string" || "entry" in page ? undefined : page;
  const entry = typeof page !== "string" && "entry" in page ? page.entry : undefined;
  const from = tool && connected.all.find(({ server }) => server.key === tool.server);
  const toolApp = from?.apps.find(({ id }) => id === tool!.app);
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
  const isGone = from !== undefined && !toolApp;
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
      {page === "agents" ? <AgentsPage servers={servers} now={now} />
        : entry !== undefined ? <EntryPage key={entry} app={market.list?.apps.find(({ id }) => id === entry)} servers={ready} here={connectedFrom(market.list?.apps.find(({ id }) => id === entry), connected.all)} connect={() => setTaking(market.list?.apps.find(({ id }) => id === entry))} />
        : app ? <AppPage key={app.id} app={app} accounts={accounts?.filter(({ kind }) => kind === app.id)} now={now} trouble={trouble} done={done?.app === app.id ? done.said : ""} connect={() => connect(app)} clear={() => setDone(undefined)} say={(said) => say(app, said)} />
        : toolApp && from ? <ToolPage key={`${from.server.key} ${toolApp.id}`} server={from.server} several={servers.length > 1} app={toolApp} projects={from.projects} now={now} trouble={unread} done={done?.app === toolApp.id ? done.said : ""} say={(said) => setDone({ app: toolApp.id, said })} /> : (
        <PageView name="Apps" about="Connect the services that you work with. Each one can have several accounts." testId="market-page" action={ready.length > 0 && <button type="button" className="secondary with-icon" data-testid="tool-add-open" onClick={() => { setDone(undefined); setAdding(true); }}><Icon name="plus" />Add an app</button>}>
          {trouble}
          {unread}
          {done?.app === "apps" && <p className="settings-note" role="status" data-testid="market-done">{done.said}</p>}
          <AppLists accounts={accounts} connected={connected.all} several={servers.length > 1} market={market} now={now} connect={connect} take={ready.length > 0 ? (one) => { setDone(undefined); setTaking(one); } : undefined} />
        </PageView>
      )}
      {adding && ready.length > 0 && <AddToolDialog servers={ready} close={() => setAdding(false)} finish={made} />}
      {taking && ready.length > 0 && <AddToolDialog key={taking.id} servers={ready} from={fromMarket(taking)} close={() => setTaking(undefined)} finish={made} />}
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

type Lists = { accounts: CodeAccount[] | undefined; connected: ServerApps[]; several: boolean; market: ReturnType<typeof useMarketApps>; now: number; connect: (app: App) => void; take: ((app: MarketApp) => void) | undefined };
/** What is connected, what ADE has chosen, and what a search found. */
function AppLists({ accounts, connected, several, market: { list, problem, looking, look }, now, connect, take }: Lists) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [asked, setAsked] = useState<{ query: string; ids?: string[]; problem?: string }>();
  const [all, setAll] = useState(false);
  const text = query.trim();
  const accountsOf = ({ id }: App) => accounts?.filter(({ kind }) => kind === id) ?? [];
  const own = searchMarket([...APPS], query, ({ name, about }) => [name, about]);
  const tools = searchMarket(connected.flatMap(({ server, apps }) => apps.map((app) => ({ server, app }))), query, ({ app }) => [app.name, app.says, placeText(app.place)]);
  const entries = (list?.apps ?? []).filter((app) => connectedAs(app, connected).length === 0);
  const picks = searchMarket(entries.filter(({ pick }) => pick), query, appTexts);
  const answer = asked?.query === text ? asked : undefined;
  const ids = new Set(answer?.ids);
  const others = entries.filter(({ pick }) => !pick);
  const fits = new Set(searchMarket(others, query, appTexts));
  const found = text === "" ? [] : others.filter((app) => ids.has(app.id) || fits.has(app));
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
  const busy = answer !== undefined && !answer.ids && answer.problem === undefined;
  return (
    <>
      <MarketSearch count={list ? `Search ${list.apps.length + APPS.length} apps` : "Search apps"} change={(next) => { setQuery(next); setAll(false); }} filters={FILTERS} filter={filter} pick={setFilter} />
      {problem && <p className="settings-note" role="alert">{problem}</p>}
      {many > 0 && (
        <section data-testid="market-connected">
          <h2>Connected <small>{many}</small></h2>
          <ul className="apps">
            {mine.map((app) => <AppRow key={app.id} app={app} accounts={accountsOf(app)} now={now} connect={() => connect(app)} />)}
            {shownTools.map(({ server, app }) => <ToolRow key={`${server.key} ${app.id}`} server={server} several={several} app={app} />)}
          </ul>
        </section>
      )}
      {filter === "all" && free.length + picks.length > 0 && (
        <section data-testid="market-available">
          <h2>Available <small>{free.length + picks.length}</small></h2>
          <ul className="apps">
            {free.map((app) => <AppRow key={app.id} app={app} accounts={accounts && []} now={now} connect={() => connect(app)} />)}
            {picks.map(row)}
          </ul>
        </section>
      )}
      {filter === "all" && text !== "" && (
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
      {many + free.length + picks.length === 0 && text === "" && <p className="settings-note" data-testid="market-none">{needs ? "Nothing needs you." : "Nothing is connected yet."}</p>}
      <ListNote list={list} now={now} looking={looking} look={() => look(true)} />
    </>
  );
}

function AppRow({ app, accounts, now, connect }: { app: App; accounts: CodeAccount[] | undefined; now: number; connect: () => void }) {
  const state = accounts && appState(accounts, now);
  return (
    <li data-testid="app" data-name={app.id}>
      <AppIcon app={app.id} />
      <button type="button" className="app-name" data-testid="app-open" onClick={() => openMarket(app.id)}><span>{app.name}</span><small>{app.about}</small></button>
      {state ? <span className={`status ${state.tone}`}><span className="code-order">{shown(state.words)}</span></span>
        : accounts && <button type="button" className="secondary with-icon" data-testid="app-connect" aria-label={`Connect ${app.name}`} onClick={connect}><Icon name="plus" />Connect</button>}
    </li>
  );
}

function ToolRow({ server, several, app }: { server: Server; several: boolean; app: ToolApp }) {
  const state = toolAppState(app);
  return (
    <li data-testid="tool-app" data-name={app.name}>
      <LetterIcon name={app.name} />
      <button type="button" className="app-name" data-testid="tool-app-open" onClick={() => openMarket({ server: server.key, app: app.id })}><span className="code-order">{shown(app.name)}</span><small className="code-order">{several ? `${serverName(server)}, ` : ""}{shown(placeText(app.place))}</small></button>
      <span className={`status ${state.tone}`}><span className="code-order">{shown(state.words)}</span></span>
    </li>
  );
}

type Open = { dialog: "account" | "renew"; id: string };
type Of = { app: App; accounts: CodeAccount[] | undefined; now: number; trouble: ReactNode; done: string; connect: () => void; clear: () => void; say: (said: string) => void };

function AppPage({ app, accounts, now, trouble, done, connect, clear, say }: Of) {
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
        <button type="button" className="quiet-button app-back" data-testid="app-back" onClick={() => openMarket("apps")}><Icon name="back" />Apps</button>
        <header>
          <AppIcon app={app.id} />
          <div>
            <h1>{app.name}</h1>
            <p>{app.about}</p>
          </div>
          {accounts && <button type="button" className="primary with-icon" data-testid="account-add" onClick={connect}><Icon name="plus" />{accounts.length === 0 ? "Connect" : "Add account"}</button>}
        </header>
        <div className="app-parts">
          <div>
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
          </div>
          <dl className="app-facts">
            <dt>Made by</dt><dd>ADE. It is a part of this app</dd>
            <dt>Address</dt><dd>{app.address}</dd>
            <dt>Sign-in</dt><dd>{app.signIn}</dd>
            <dt>Accounts are kept</dt><dd>Encrypted on {computer === "This Mac" ? computer : "this computer"}. ADE gives their tokens to no agent and no other server</dd>
          </dl>
        </div>
      </div>
      {/* Not in the page, whose styles are for its own parts. */}
      {open && chosen && createPortal(open.dialog === "renew" ? <RenewDialog key={chosen.id} account={chosen} close={close} finish={() => finish(`${shown(accountName(chosen))} has a new token.`)} />
        : <AccountDialog key={chosen.id} account={chosen} now={now} close={close} renew={() => show({ dialog: "renew", id: chosen.id })} finish={finish} />, document.body)}
    </section>
  );
}
