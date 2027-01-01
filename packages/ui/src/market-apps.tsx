import type { MarketApp, MarketApps, Server, ToolApp } from "@ade/client";
import { useCallback, useEffect, useRef, useState } from "react";
import { openMarket } from "./app.ts";
import { client, useConnected } from "./core.ts";
import { Icon } from "./icons.tsx";
import { OpenThere } from "./issue-detail.tsx";
import { appWarnings, entriesOf, isSameApp, listWords } from "./market-words.ts";
import { SectionView, shown, words } from "./page.tsx";
import { serverName } from "./server-words.ts";
import type { FromMarket } from "./tool-dialogs.tsx";
import { LetterIcon } from "./tool-page.tsx";
import { placeText } from "./tool-words.ts";
import { whenWords } from "./variables.ts";

// Apps of the registry, from the mockups 01 and 03. The list is the one that this computer has saved.

/** The saved list first. Then the server looks whether it is old. */
export function useMarketApps() {
  const connected = useConnected();
  const [list, setList] = useState<MarketApps>();
  const [problem, setProblem] = useState("");
  const [looking, setLooking] = useState(false);
  const turn = useRef(0);
  const load = useCallback(async () => {
    const mine = ++turn.current;
    try {
      const next = await client.home.marketApps();
      if (mine !== turn.current) return;
      setList(next);
      setProblem("");
    } catch (error) {
      if (mine === turn.current) setProblem(words(error));
    }
  }, []);
  const look = useCallback((force: boolean) => {
    setLooking(true);
    client.home.lookAtMarket("apps", force).catch((error: unknown) => setProblem(words(error))).finally(() => setLooking(false));
  }, []);
  useEffect(() => {
    if (connected) void load().then(() => look(false));
    return client.home.onMarket(() => void load());
  }, [connected, load, look]);
  return { list, problem, looking, look, load };
}

export const fromMarket = (app: MarketApp): FromMarket => ({ name: app.name, about: `From ${app.publisher}, version ${app.version}`, entries: entriesOf(app), warnings: appWarnings(app) });

/** `connect`: nothing for one that the user has to look at first. */
export function EntryRow({ app, connect }: { app: MarketApp; connect: (() => void) | undefined }) {
  const open = () => openMarket({ entry: app.id });
  const warns = app.looksLike !== null || app.hidden;
  return (
    <li data-testid="market-app" data-name={app.id}>
      <LetterIcon name={app.name} />
      <button type="button" className="app-name" data-testid="market-app-open" onClick={open}><span className="code-order">{shown(app.name)}</span><small className="code-order">{app.pick ? app.about : `${shown(app.publisher)}. ${shown(app.about)}`}</small></button>
      {warns && <span className="status needs_you"><span className="code-order">{app.looksLike === null ? "Look first" : `Not ${shown(app.looksLike)}`}</span></span>}
      {connect ? <button type="button" className="secondary with-icon" data-testid="market-connect" aria-label={`Connect ${shown(app.name)}`} onClick={connect}><Icon name="plus" />Connect</button>
        : <button type="button" className="secondary" data-testid="market-details" aria-label={`Details of ${shown(app.name)}`} onClick={open}>Details</button>}
    </li>
  );
}

/** How old the list is, and who checks what is in it. */
export function ListNote({ list, now, looking, look }: { list: { readAt: number | null; problem: MarketApps["problem"] } | undefined; now: number; looking: boolean; look: () => void }) {
  return (
    <p className="settings-note market-age" role="status" data-testid="market-age">
      {list && listWords(list, (at) => whenWords(at, now))} <button type="button" className="quiet-button" data-testid="market-look" disabled={looking} onClick={look}>{looking ? "Looking" : "Look for news"}</button>
    </p>
  );
}

/** `here`: where it is connected already. */
export function EntryPage({ app, servers, here, connect }: { app: MarketApp | undefined; servers: Server[]; here: { server: Server; app: ToolApp }[]; connect: () => void }) {
  const id = app?.id;
  const isPick = app?.pick;
  // The registry can have taken it back since then.
  useEffect(() => { if (id !== undefined && !isPick) client.home.lookAtMarketApp(id).catch(() => {}); }, [id, isPick]);
  const back = <button type="button" className="quiet-button app-back" data-testid="app-back" onClick={() => openMarket("apps")}><Icon name="back" />Apps</button>;
  if (!app) {
    return (
      <section className="settings-page" data-testid="market-entry" aria-label="An app"><div>{back}<p className="settings-note" role="status" data-testid="market-gone">The registry doesn't have this app any more, so ADE doesn't offer it.</p></div></section>
    );
  }
  const canConnect = app.ways.length > 0 && servers.length > 0;
  const facts = app.ways.flatMap(({ fields }) => fields);
  const asks = [...new Map(facts.map((field) => [field.name, field])).values()];
  return (
    <section className="settings-page" data-testid="market-entry" data-name={app.id} aria-label={shown(app.name)}>
      <div>
        {back}
        <header>
          <LetterIcon name={app.name} />
          <div>
            <h1 className="code-order">{shown(app.name)}</h1>
            <p className="code-order">{shown(app.about)}</p>
          </div>
          {canConnect && <button type="button" className="primary with-icon" data-testid="market-connect" onClick={connect}><Icon name="plus" />Connect</button>}
        </header>
        <div className="app-parts">
          <div>
            {appWarnings(app).map((said) => <p key={said} className="key-note market-warning" data-testid="market-warning"><Icon name="alert" /><span className="code-order">{shown(said)}</span></p>)}
            {here.length > 0 && (
              <SectionView
                section={{
                  title: "Connected", rows: here.map(({ server, app: one }) => ({
                    id: server.key || "home", name: serverName(server), about: `As ${one.name}`, icon: <Icon name={server.key === "" ? "laptop" : "server"} />, testId: "market-here", dataName: server.name,
                    control: <button type="button" className="secondary" onClick={() => openMarket({ server: server.key, app: one.id })}>Open</button>,
                  })),
                }}
              />
            )}
            <section>
              <h2>{app.ways.length > 1 ? "Ways to connect it" : "How it is connected"}</h2>
              {app.ways.length > 0 && <ul className="settings-rows">{app.ways.map(({ place }, i) => (
                <li key={i} className="setting market-way" data-testid="market-way"><span className="setting-icon"><Icon name={"url" in place ? "web" : "terminal"} /></span><div><p>{"url" in place ? "At an address" : "As a program on your server"}</p><p className="setting-about code-order">{shown(placeText(place))}</p></div></li>
              ))}</ul>}
              {app.ways.some(({ place }) => "command" in place) && <p className="settings-note">A program runs as you, with the same access to your files that you have.</p>}
              {app.left.length > 0 && <p className="settings-note" data-testid="market-left">{app.ways.length === 0 ? "ADE can't connect it. It needs " : "It also has ways that ADE can't use: "}{app.left.join(", ")}.</p>}
            </section>
            {asks.length > 0 && (
              <section>
                <h2>What it asks for</h2>
                <ul className="market-asks">{asks.map(({ name, about, required }) => <li key={name} data-testid="market-ask" data-name={name}><code className="code-order">{shown(name)}</code> <small>{required ? "needed" : "not needed"}</small>{about && <p className="code-order">{shown(about)}</p>}</li>)}</ul>
              </section>
            )}
          </div>
          <dl className="app-facts">
            <dt>Made by</dt><dd className="code-order" data-testid="market-publisher">{shown(app.publisher)}</dd>
            <dt>Checked</dt><dd>The registry knows that this name belongs to {shown(app.publisher)}. Nobody checked what the app does</dd>
            <dt>Version</dt><dd className="code-order">{shown(app.version)}</dd>
            <dt>Name in the registry</dt><dd className="code-order">{shown(app.id)}</dd>
            {(app.website !== null || app.repository !== null) && <><dt>Pages</dt><dd className="market-pages">{app.website !== null && <OpenThere url={app.website} testId="market-website">{URL.parse(app.website)?.host ?? "Website"}</OpenThere>}{app.repository !== null && app.repository !== app.website && <OpenThere url={app.repository} testId="market-repository">Its code</OpenThere>}</dd></>}
          </dl>
        </div>
      </div>
    </section>
  );
}

/** Where this app is connected. */
export const connectedAs = (app: MarketApp, all: { server: Server; apps: ToolApp[] }[]): { server: Server; app: ToolApp }[] =>
  all.flatMap(({ server, apps }) => apps.filter(({ place }) => isSameApp(app, place)).map((one) => ({ server, app: one })));
