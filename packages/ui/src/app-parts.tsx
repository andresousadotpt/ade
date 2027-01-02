import type { MarketApp, MarketPick } from "@ade/client";
import type { ReactNode } from "react";
import { openMarket, type MarketPage } from "./app.ts";
import { AppLogo } from "./app-logo.tsx";
import { Icon } from "./icons.tsx";
import { OpenThere } from "./issue-detail.tsx";
import { categoryName, webText } from "./market-words.ts";
import { shown } from "./page.tsx";
import type { Tone } from "./tool-words.ts";

// What the pages of all apps have in common: where they came from, their name with its state, examples, and facts.

/** The list that the page was opened from. */
export type From = "apps" | { category: string };

export const Back = ({ to }: { to: From }) => (
  <button type="button" className="quiet-button app-back" data-testid="app-back" onClick={() => openMarket(to)}><Icon name="back" />{to === "apps" ? "Apps" : categoryName(to.category)}</button>
);

export function AppHead({ logo, name, about, state, children }: { logo: ReactNode; name: string; about: string; state: { words: string; tone: Tone } | undefined; children: ReactNode }) {
  return (
    <header>
      {logo}
      <div>
        <div className="app-title">
          <h1 className="code-order">{shown(name)}</h1>
          {state && <span className={`status app-state ${state.tone}`} data-testid="app-state"><span className="code-order">{shown(state.words)}</span></span>}
        </div>
        <p className="code-order">{shown(about)}</p>
      </div>
      {children}
    </header>
  );
}

/** What an agent can do with it. `start`: opens a new session, when it is connected. */
export function Examples({ app, pick, start }: { app: MarketApp; pick: MarketPick; start: ((text: string) => void) | undefined }) {
  return (
    <section data-testid="app-examples">
      <h2>What you can ask an agent</h2>
      <ul className="settings-rows">
        {pick.examples.map((text) => (
          <li key={text} className="setting app-example" data-testid="app-example">
            <AppLogo name={app.name} app={app} />
            <div><p>{text}</p></div>
            {start && <button type="button" className="secondary" data-testid="app-example-start" aria-label={`New session: ${text}`} onClick={() => start(`Use ${app.name}: ${text}`)}>New session</button>}
          </li>
        ))}
      </ul>
    </section>
  );
}

export type Fact = [name: string, value: ReactNode, testId?: string];

/** What you change stands at the left, and the facts at the right. On a narrow page they come after it. */
export const Columns = ({ facts, children }: { facts: (Fact | false | undefined)[]; children: ReactNode }) => (
  <div className="app-columns">
    <div>{children}</div>
    <aside aria-label="Information">
      <dl className="app-facts" data-testid="app-facts">
        {facts.filter((fact) => fact !== undefined && fact !== false).map(([name, value, testId]) => <div key={name}><dt>{name}</dt><dd className="code-order" data-testid={testId}>{value}</dd></div>)}
      </dl>
    </aside>
  </div>
);

export const WebLink = ({ url, testId }: { url: string; testId: string }) => <OpenThere url={url} testId={testId}>{shown(webText(url))}</OpenThere>;

/** The pages of the company that runs it. */
export const pagesOf = ({ website, privacy, terms }: { website: string | null; privacy: string | null; terms: string | null }): (Fact | false)[] => [
  website !== null && ["Website", <WebLink url={website} testId="market-website" />],
  privacy !== null && ["Privacy policy", <WebLink url={privacy} testId="market-privacy" />],
  terms !== null && ["Terms of service", <WebLink url={terms} testId="market-terms" />],
];

export const isList = (page: MarketPage): page is From => page === "apps" || (typeof page !== "string" && "category" in page);
