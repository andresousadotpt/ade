import type { Server, Sum } from "@ade/client";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent, type ReactNode } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { closeUsage, openSession, showUsage, type UsagePage } from "./app.ts";
import { getNow, subscribeNow } from "./clock.ts";
import { client, serverByKey, useServers } from "./core.ts";
import { Icon } from "./icons.tsx";
import { moveFocus, shown } from "./page.tsx";
import { many } from "./schedule-words.ts";
import { isClient, serverName } from "./server-words.ts";
import { badge } from "./session-list.ts";
import { addUp, axisOf, barLabel, barWords, bestFirst, COLORS, costWords, countWords, gapWords, giveColors, mainCurrency, METRICS, metricsOf, metricWords, newTokens, NO_COLOR, NOT_REPORTED, tickWords, timeWords, topSessions, valueOf, yearsSince, type All, type Metric } from "./usage-words.ts";
import { awayNotes, useUsage, useYear } from "./use-usage.ts";
import { YearReview } from "./year-review.tsx";
import "./settings.css";
import "./issues.css";
import "./usage.css";

// The section Usage, from the mockups 20 and 21. See docs/usage.md.

const PERIODS = [[1, "24 hours"], [7, "7 days"], [30, "30 days"], [90, "90 days"]] as const;
const KNOWN_COLORS = "ade.usage-colors";

/** The colour of each agent. It stays the same on each page, and after the app starts again. */
function useColors(agents: readonly string[]): ReadonlyMap<string, string> {
  const wanted = JSON.stringify(agents);
  const order = useMemo(() => {
    let known: unknown;
    try {
      known = JSON.parse(localStorage.getItem(KNOWN_COLORS) ?? "[]");
    } catch { /* Something else wrote there, so the colours start again. */ }
    return giveColors(Array.isArray(known) ? known.filter((name) => typeof name === "string") : [], JSON.parse(wanted) as string[]);
  }, [wanted]);
  useEffect(() => localStorage.setItem(KNOWN_COLORS, JSON.stringify(order)), [order]);
  return useMemo(() => new Map(order.map((name, i) => [name, COLORS[i]!])), [order]);
}

/** The icons of the agents, by their names. */
function useIcons(servers: readonly Server[]): (name: string) => ReactNode {
  useSyncExternalStore(client.subscribeAgents, () => servers.map(({ key }) => client.server(key)?.agents()?.length ?? 0).join());
  const icons = new Map(servers.flatMap(({ key }) => client.server(key)?.agents() ?? []).map(({ name, icon }) => [name, icon]));
  return (name) => <AgentIcon name={name} icon={icons.get(name)} />;
}

export default function Usage({ page }: { page: UsagePage }) {
  const { server: only, year, days } = page;
  const now = useSyncExternalStore(subscribeNow, getNow);
  const all = useServers();
  const servers = useMemo(() => all.filter((server) => !isClient(server)), [all]);
  const answers = useUsage(servers, days);
  const years = useYear(servers, year);
  const nav = useRef<HTMLElement>(null);
  const everything = useMemo(() => addUp([...answers.values()].flatMap(({ value }) => value ?? [])), [answers]);
  const view = useMemo(() => (only === undefined ? everything : addUp([answers.get(only)?.value ?? []].flat())), [everything, answers, only]);
  const colors = useColors(bestFirst(everything.agents, "time", undefined).map(({ name }) => name));
  const icon = useIcons(servers);

  useLayoutEffect(() => nav.current!.querySelector<HTMLElement>("[aria-current]")?.focus(), []);
  useEffect(() => {
    const keyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing || event.defaultPrevented || document.querySelector("dialog[open], .popover")) return;
      event.preventDefault();
      closeUsage();
      document.querySelector<HTMLElement>('[data-testid="rail-usage"]')?.focus();
    };
    window.addEventListener("keydown", keyDown);
    return () => window.removeEventListener("keydown", keyDown);
  }, []);

  const metric = metricsOf(everything)[0]!;
  /** In the same unit for all, so that they can be compared. */
  const amount = (total: Sum | undefined) => (total === undefined || total.turns === 0 ? "" : metric === "cost" ? (total.costs.length === 0 ? NOT_REPORTED : costWords(total)) : metricWords(valueOf(total, metric, undefined), metric, undefined));
  const loaded = [...answers.values()].some(({ value }) => value !== undefined);
  return (
    <div className="usage" data-testid="usage">
      <nav ref={nav} className="issue-nav" aria-label="Usage" onKeyDown={(event) => moveFocus(event, [...nav.current!.querySelectorAll<HTMLElement>("button")])}>
        <h1>Usage</h1>
        <div className="settings-group">
          <button type="button" data-testid="usage-all" aria-current={(year === undefined && only === undefined) || undefined} onClick={() => showUsage({ ...page, year: undefined, server: undefined })}>
            <Icon name="servers" /><span>All servers</span><small>{amount(everything.total)}</small>
          </button>
          {servers.map((server) => (
            <button key={server.key} type="button" data-testid="usage-server" data-name={server.name} aria-current={(year === undefined && only === server.key) || undefined} title={answers.get(server.key)?.problem} onClick={() => showUsage({ ...page, year: undefined, server: server.key })}>
              <Icon name={server.key === "" ? "laptop" : "server"} /><span className="cut">{serverName(server)}</span><small>{amount(answers.get(server.key)?.value?.total)}</small>
            </button>
          ))}
          {yearsSince(everything.since, now).map((one) => (
            <button key={one} type="button" data-testid="usage-year" data-year={one} aria-current={year === one || undefined} onClick={() => showUsage({ ...page, year: one })}>
              <Icon name="clock" /><span>{one} in review</span>
            </button>
          ))}
        </div>
      </nav>
      {year !== undefined ? <YearReview key={year} year={year} servers={servers} answers={years} colors={colors} icon={icon} now={now} />
        : (
          <Period
            key={only ?? " all"} page={page} view={view} colors={colors} icon={icon} loaded={loaded}
            notes={awayNotes(only === undefined ? servers : servers.filter(({ key }) => key === only), answers, now)}
          />
        )}
    </div>
  );
}

const TABS = [["projects", "Projects"], ["sessions", "Sessions"], ["agents", "Agents"], ["models", "Models"], ["bars", "Days"]] as const;
type Tab = (typeof TABS)[number][0];

function Period({ page, view, colors, icon, loaded, notes }: { page: UsagePage; view: All; colors: ReadonlyMap<string, string>; icon: (name: string) => ReactNode; loaded: boolean; notes: string[] }) {
  const { days } = page;
  const [wanted, setWanted] = useState<Metric>();
  const [tab, setTab] = useState<Tab>("projects");
  const { total } = view;
  const metrics = metricsOf(view);
  const metric = wanted && metrics.includes(wanted) ? wanted : metrics[0]!;
  const currency = mainCurrency(total);
  const first = view.bars[0]?.at;
  const about = [
    ...(metric === "cost" && total.costs.length > 1 ? [`The chart shows only ${shown(currency!)}.`] : []),
    ...gapWords(view.agents), ...notes,
    ...(view.since !== null && first !== undefined && view.since > first ? [`Counted since ${new Date(view.since).toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric" })}.`] : []),
  ];
  return (
    <section className="usage-page" data-testid="usage-page" aria-label={page.server === undefined ? "All servers" : serverName(serverByKey(page.server))}>
      <header className="usage-head">
        <h1>{page.server === undefined ? "Usage" : serverName(serverByKey(page.server))}</h1>
        <div className="usage-choices" role="group" aria-label="How long">
          {PERIODS.map(([value, name]) => <button key={value} type="button" className="secondary" data-testid="usage-days" data-days={value} aria-pressed={days === value} onClick={() => showUsage({ ...page, days: value })}>{name}</button>)}
        </div>
      </header>
      {total.turns === 0 ? (
        <p className="note" data-testid="usage-none">{!loaded && notes.length === 0 ? "Loading" : [loaded && (view.since === null ? "No agent has worked since ADE counts. Work from before, and work outside of ADE, is not here." : "No agent worked in this time."), ...notes].filter(Boolean).join(" ")}</p>
      ) : (
        <>
          <div className="usage-sum">
            <div>
              <h2 data-testid="usage-headline">{metric === "cost" ? costWords(total) : metricWords(valueOf(total, metric, currency), metric, currency)} {METRICS[metric].title}</h2>
              <p>{METRICS[metric].about}</p>
            </div>
            <dl>
              <Fact name="Time" value={timeWords(total.ms)} />
              <Fact name="New tokens" value={countWords(newTokens(total))} />
              <Fact name="Cached tokens" value={countWords(total.cached)} />
              <Fact name="Sessions" value={total.sessions.toLocaleString("en")} />
            </dl>
          </div>
          <Chart view={view} metric={metric} currency={currency} colors={colors} />
          <div className="usage-legend">
            <Legend view={view} metric={metric} currency={currency} colors={colors} />
            {metrics.length > 1 && (
              <div className="usage-choices" role="group" aria-label="What the chart shows">
                {metrics.map((one) => <button key={one} type="button" className="secondary" data-testid="usage-metric" data-metric={one} aria-pressed={metric === one} onClick={() => setWanted(one)}>{METRICS[one].name}</button>)}
              </div>
            )}
          </div>
          {about.length > 0 && <p className="usage-note" data-testid="usage-note">{about.join(" ")}</p>}
          <div className="usage-choices usage-tabs" role="tablist" aria-label="Lists" onKeyDown={(event) => moveFocus(event, [...event.currentTarget.querySelectorAll<HTMLElement>("button")])}>
            {TABS.map(([id, name]) => <button key={id} type="button" role="tab" className="secondary" data-testid="usage-tab" data-tab={id} aria-selected={tab === id} onClick={() => setTab(id)}>{id === "bars" && days === 1 ? "Hours" : name}</button>)}
          </div>
          <Table tab={tab} view={view} metric={metric} currency={currency} colors={colors} icon={icon} hours={days === 1} />
        </>
      )}
    </section>
  );
}

const Fact = ({ name, value }: { name: string; value: string }) => <div><dt>{name}</dt><dd data-testid="usage-fact" data-name={name}>{value}</dd></div>;
export const Swatch = ({ color }: { color: string | undefined }) => <i className="usage-swatch" style={{ background: color ?? NO_COLOR }} />;

const OTHERS = "Other agents";
type Part = { name: string; color: string; value: number };
/** Each agent with a colour, always in the same order, and then the rest together. What is not reported has no part. */
function partsOf(agents: readonly ({ name: string } & Sum)[], metric: Metric, currency: string | undefined, colors: ReadonlyMap<string, string>): Part[] {
  const parts = [...colors].flatMap(([name, color]) => {
    const value = agents.filter((agent) => agent.name === name).map((agent) => valueOf(agent, metric, currency))[0];
    return value ? [{ name, color, value }] : [];
  });
  const rest = agents.filter(({ name }) => !colors.has(name)).reduce((sum, agent) => sum + (valueOf(agent, metric, currency) ?? 0), 0);
  return rest > 0 ? [...parts, { name: OTHERS, color: NO_COLOR, value: rest }] : parts;
}
const HEIGHT = 132;

function Chart({ view: { bars }, metric, currency, colors }: { view: All; metric: Metric; currency: string | undefined; colors: ReadonlyMap<string, string> }) {
  const [at, setAt] = useState<number>();
  const columns = useMemo(() => bars.map(({ at, agents }) => ({ at, parts: partsOf(agents, metric, currency, colors) })), [bars, metric, currency, colors]);
  const sum = (parts: readonly Part[]) => parts.reduce((sum, { value }) => sum + value, 0);
  const axis = axisOf(Math.max(...columns.map(({ parts }) => sum(parts))), metric);
  const open = at === undefined ? undefined : columns[at];
  const move = (event: KeyboardEvent) => {
    const step = ({ ArrowLeft: -1, ArrowRight: 1, Home: -Infinity, End: Infinity } as Record<string, number>)[event.key];
    if (step === undefined) return;
    event.preventDefault();
    setAt(Math.max(0, Math.min(bars.length - 1, (at ?? bars.length - 1) + step)));
  };
  const words = (value: number) => metricWords(value, metric, currency);
  return (
    <div className="usage-chart" data-testid="usage-chart" role="group" aria-label={`${METRICS[metric].name} over time. Left and right go from one to the next`} tabIndex={0} onKeyDown={move} onFocus={(event) => { if (event.currentTarget.matches(":focus-visible")) setAt(at ?? bars.length - 1); }} onBlur={() => setAt(undefined)} onPointerLeave={() => setAt(undefined)}>
      <div className="usage-plot" style={{ height: HEIGHT }}>
        {axis.ticks.map((tick) => <span key={tick} className="usage-tick" style={{ bottom: `${(tick / axis.top) * 100}%` }}>{tickWords(tick, metric, currency)}</span>)}
        <div className="usage-bars">
          {columns.map(({ at: time, parts }, index) => (
            <div key={time} className="usage-column" data-testid="usage-bar" data-on={at === index || undefined} onPointerEnter={() => setAt(index)}>
              {parts.map(({ name, color, value }) => <i key={name} data-name={name} style={{ height: `${(value / axis.top) * 100}%`, background: color }} />)}
              <span>{barLabel(bars, index)}</span>
            </div>
          ))}
        </div>
        {open && (
          <div className="usage-tip" data-testid="usage-tip" role="status" style={{ "--at": (at! + 0.5) / columns.length } as React.CSSProperties}>
            <p>{barWords(open.at, bars.length === 24)}</p>
            {open.parts.map(({ name, color, value }) => <p key={name}><i style={{ background: color }} /><b>{words(value)}</b> {shown(name)}</p>)}
            {open.parts.length > 1 && <p><i /><b>{words(sum(open.parts))}</b> Together</p>}
            {open.parts.length === 0 && <p>{bars[at!]!.agents.length === 0 ? "No work" : NOT_REPORTED}</p>}
          </div>
        )}
      </div>
    </div>
  );
}

function Legend({ view: { agents }, metric, currency, colors }: { view: All; metric: Metric; currency: string | undefined; colors: ReadonlyMap<string, string> }) {
  return (
    <ul data-testid="usage-legend">
      {partsOf(agents, metric, currency, colors).map(({ name, color, value }) => <li key={name}><Swatch color={color} />{shown(name)} {metricWords(value, metric, currency)}</li>)}
    </ul>
  );
}

type Line = { key: string; name: ReactNode; sum: Sum };
function Table({ tab, view, metric, currency, colors, icon, hours }: { tab: Tab; view: All; metric: Metric; currency: string | undefined; colors: ReadonlyMap<string, string>; icon: (name: string) => ReactNode; hours: boolean }) {
  const sorted = <T extends Sum>(parts: readonly T[]) => bestFirst(parts, metric, currency);
  const lines = (): Line[] => {
    switch (tab) {
      case "projects": return sorted(view.projects).map((sum) => {
        const { letters, colour } = badge(sum.name);
        return { key: sum.name, sum, name: <><span className={`badge colour-${colour}`} aria-hidden>{letters}</span><span className="cut">{shown(sum.name)}</span></> };
      });
      case "sessions": return topSessions(view, metric, currency).map((sum) => ({ key: `${sum.id} ${sum.agent}`, sum, name: <>{icon(sum.agent)}<button type="button" className="cut usage-open" data-testid="usage-session" onClick={() => openSession(sum.id)}>{shown(sum.name)}</button></> }));
      case "agents": return sorted(view.agents).map((sum) => ({ key: sum.name, sum, name: <><Swatch color={colors.get(sum.name)} />{icon(sum.name)}<span className="cut">{shown(sum.name)}</span></> }));
      case "models": return sorted(view.models).map((sum) => ({ key: JSON.stringify([sum.name, sum.chosen]), sum, name: <><span className="cut">{sum.name === null ? NOT_REPORTED : shown(sum.name)}</span>{sum.chosen && <small>as chosen in the session</small>}</> }));
      case "bars": return view.bars.filter(({ agents }) => agents.length > 0).reverse().map(({ at, total }) => ({ key: String(at), sum: total, name: <span className="cut">{barWords(at, hours)}</span> }));
    }
  };
  const all = lines();
  return (
    <>
      <div className="usage-scroll"><table className="usage-table" data-testid="usage-table" data-tab={tab}>
        <thead><tr><th scope="col">Name</th>{tab !== "sessions" && <th scope="col">Sessions</th>}<th scope="col">Turns</th><th scope="col">Time</th><th scope="col">New tokens</th><th scope="col">Cached</th><th scope="col">Cost</th></tr></thead>
        <tbody>
          {all.map(({ key, name, sum }) => (
            <tr key={key} data-testid="usage-line">
              <th scope="row"><div>{name}</div></th>
              {tab !== "sessions" && <td>{sum.sessions.toLocaleString("en")}</td>}<td>{sum.turns.toLocaleString("en")}</td><td>{timeWords(sum.ms)}</td>
              <Gap text={countWords(newTokens(sum))} /><Gap text={countWords(sum.cached)} /><Gap text={costWords(sum)} />
            </tr>
          ))}
        </tbody>
      </table></div>
      {tab === "models" && <p className="usage-note">A turn with several models stands with the one that had the most tokens. Its time and its cost do, too.</p>}
      {tab === "sessions" && view.total.sessions > all.length && <p className="usage-note">{many(all.length, "session")} of {view.total.sessions.toLocaleString("en")}. The others are in the sums.</p>}
    </>
  );
}
const Gap = ({ text }: { text: string }) => <td className={text === NOT_REPORTED ? "usage-gap" : undefined}>{text}</td>;
