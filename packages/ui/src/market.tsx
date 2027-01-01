import type { CodeAccount } from "@ade/client";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { AccountDialog, ConnectDialog, RenewDialog } from "./account-dialogs.tsx";
import { accountName, appState, needsYou, needsToken, place, programName, rightsWords, stateWords } from "./account-words.ts";
import { closeMarket, computer, openMarket, type MarketPage } from "./app.ts";
import { AppIcon } from "./app-icon.tsx";
import { APPS, type App } from "./apps.ts";
import { getNow, subscribeNow } from "./clock.ts";
import { client, useConnected } from "./core.ts";
import { Icon } from "./icons.tsx";
import { moveFocus, PageView, SectionView, shown, words, type Row } from "./page.tsx";
import "./market.css";

// The section Marketplace, from the mockups 01, 03 and 15: the apps, and a page for each with its accounts.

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
  const app = APPS.find(({ id }) => id === page);
  const waiting = (accounts ?? []).filter((account) => needsYou(account, now)).length;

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
  const say = (of: App, said: string) => {
    setDone({ app: of.id, said });
    load();
  };
  const trouble = problem && <p className="settings-note" role="alert">{problem} <button type="button" className="quiet-button" onClick={load}>Try again</button></p>;
  return (
    <div className="settings" data-testid="market">
      <nav ref={nav} aria-label="Marketplace" onKeyDown={(event) => moveFocus(event, [...nav.current!.querySelectorAll<HTMLElement>("button")])}>
        <h1>Marketplace</h1>
        <div className="settings-group">
          <button type="button" data-testid="market-apps" aria-current onClick={() => openMarket("apps")}>
            <Icon name="servers" /><span>Apps</span>{waiting > 0 && <small>{waiting} {waiting === 1 ? "needs" : "need"} you</small>}
          </button>
        </div>
      </nav>
      {app ? <AppPage key={app.id} app={app} accounts={accounts?.filter(({ kind }) => kind === app.id)} now={now} trouble={trouble} done={done?.app === app.id ? done.said : ""} connect={() => connect(app)} clear={() => setDone(undefined)} say={(said) => say(app, said)} /> : (
        <PageView name="Apps" about="Connect the services that you work with. Each one can have several accounts." testId="market-page">
          {trouble}
          <ul className="apps">
            {APPS.map((one) => <AppRow key={one.id} app={one} accounts={accounts?.filter(({ kind }) => kind === one.id)} now={now} connect={() => connect(one)} />)}
          </ul>
        </PageView>
      )}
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
