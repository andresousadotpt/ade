import type { Agent, MarketAgent, MarketAgents, Server } from "@ade/client";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { AgentPicture } from "./app-logo.tsx";
import { alsoOn, lastWords, serversWith } from "./agent-words.ts";
import { openAdd, openSignIn } from "./app.ts";
import { client, useAgentsVersion } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { OpenThere } from "./issue-detail.tsx";
import { ListNote } from "./market-apps.tsx";
import { agentNeedsUser, agentState, agentWarnings, hashText, hasAgent, openedAgent, searchMarket, sourceText, wayCommand } from "./market-words.ts";
import { ServerMenu } from "./server-menu.tsx";
import { PageView, shown, words } from "./page.tsx";
import { isClient, serverName } from "./server-words.ts";
import { whereText } from "./tool-words.ts";

// Agents of the registry, from the mockup 02. Each server has its own.

/** The saved list of one server first. Then it looks whether the list is old. */
function useMarketAgents(server: Server | undefined) {
  const key = server?.state === "ready" ? server.key : undefined;
  const [answers, setAnswers] = useState<ReadonlyMap<string, MarketAgents>>(new Map());
  const [problem, setProblem] = useState("");
  const [looking, setLooking] = useState(false);
  const turn = useRef(0);
  const load = useCallback(async (of: string) => {
    const mine = ++turn.current;
    try {
      const next = await client.at(of).marketAgents();
      if (mine !== turn.current) return;
      setAnswers((all) => new Map(all).set(of, next));
      setProblem("");
    } catch (error) {
      if (mine === turn.current) setProblem(words(error));
    }
  }, []);
  const look = useCallback((of: string, force: boolean) => {
    setLooking(true);
    client.at(of).lookAtMarket("agents", force).catch((error: unknown) => setProblem(words(error))).finally(() => setLooking(false));
  }, []);
  useEffect(() => {
    if (key === undefined) return;
    void load(key).then(() => look(key, false));
    return client.at(key).onMarket(() => void load(key));
  }, [key, load, look]);
  return { list: server && answers.get(server.key), problem, looking, look: () => { if (key !== undefined) look(key, true); }, load: () => { if (key !== undefined) void load(key); } };
}

type Filter = "all" | "here" | "needs";
const FILTERS: [Filter, string][] = [["all", "All"], ["here", "Installed"], ["needs", "Needs attention"]];

export function AgentsPage({ servers, first, now }: { servers: Server[]; /** Whose agents it shows at first. */ first: string | undefined; now: number }) {
  useAgentsVersion();
  const able = servers.filter((server) => !isClient(server));
  const [chosen, setChosen] = useState(first);
  const server = able.find(({ key }) => key === chosen) ?? able.find(({ key }) => key === "") ?? able[0];
  const { list, problem, looking, look, load } = useMarketAgents(server);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  /** As it was when the user opened it. */
  const [open, setOpen] = useState<MarketAgent>();
  const [said, setSaid] = useState("");
  const away = server !== undefined && server.state !== "ready";
  const agentsOf = (key: string) => client.server(key)?.agents();
  const lastOf = (id: string) => agentsOf(server?.key ?? "")?.find((one) => one.id === id);
  const also = (id: string) => alsoOn(serversWith(id, server?.key ?? "", able, agentsOf).map(whereText));
  const isOut = (id: string) => lastOf(id)?.last?.how === "signed_out";
  const found = searchMarket(list?.agents ?? [], query, ({ id, name, about, authors }) => [id, name, about, ...authors]).filter((agent) => (filter === "all" ? true : filter === "here" ? hasAgent(agent) : agentNeedsUser(agent) || (hasAgent(agent) && isOut(agent.id))));
  const here = found.filter(hasAgent);
  const others = searchMarket(list?.others ?? [], query, ({ id, name }) => [id, name]).filter(({ id }) => filter !== "needs" || isOut(id));
  const rest = found.filter((agent) => !hasAgent(agent));
  if (!server) return <PageView name="Agents" about="Agents from the ACP registry" testId="market-agents-page"><p className="settings-note">No computer of this group runs agents. Add a server first.</p></PageView>;
  const row = (one: MarketAgent) => <AgentRow key={one.id} server={server} agent={one} own={lastOf(one.id)} also={also(one.id)} now={now} canInstall={list!.canInstall && !away} open={() => { setSaid(""); setOpen(one); }} failed={setSaid} again={load} />;
  return (
    <PageView name="Agents" about="Install coding agents from the ACP registry. Each server has its own." testId="market-agents-page">
      <MarketSearch count={list ? `Search ${list.agents.length} agents` : "Search agents"} change={setQuery} filters={FILTERS} filter={filter} pick={setFilter} action={<ServerMenu testId="market-server" on servers={able} chosen={server} disabled={false} pick={(key) => { setSaid(""); setChosen(key); }} add={() => openAdd("choose")} />} />
      {away && <p className="settings-note" role="status">{serverName(server)} is away. This is what it said last, and nothing can be changed now.</p>}
      {problem && <p className="settings-note" role="alert">{problem} <button type="button" className="quiet-button" onClick={load}>Try again</button></p>}
      {list && !list.canInstall && <p className="key-note market-warning" data-testid="market-closed"><Icon name="alert" /><span>{serverName(server)} was started with a token that an agent could read, so it installs none. The agents in its agents.json are not for this page.</span></p>}
      <p className="settings-note" role="status" data-testid="market-done">{said}</p>
      {(here.length > 0 || others.length > 0) && (
        <section data-testid="market-here">
          <h2>On {whereText(server)} <small>{here.length + others.length}</small></h2>
          <ul className="market-agents">
            {here.map(row)}
            {others.map((one) => <OwnRow key={one.id} server={server} agent={one} own={lastOf(one.id)} also={also(one.id)} now={now} />)}
          </ul>
        </section>
      )}
      {rest.length > 0 && <section data-testid="market-available"><h2>Available <small>{rest.length}</small></h2><ul className="market-agents">{rest.map(row)}</ul></section>}
      {list && found.length + others.length === 0 && <p className="settings-note" data-testid="market-none">{query.trim() === "" ? "Nothing here." : "No agent has these words."}</p>}
      {list && list.leftOut > 0 && <p className="settings-note">{list.leftOut} {list.leftOut === 1 ? "entry" : "entries"} of the registry can't be read, so {list.leftOut === 1 ? "it is" : "they are"} not here.</p>}
      <ListNote list={list} now={now} looking={looking} look={look} />
      {open && <AgentDialog key={open.id} server={server} seen={open} newest={list?.agents.find(({ id }) => id === open.id)} show={setOpen} canInstall={list!.canInstall && !away} close={() => setOpen(undefined)} finish={(done) => { setSaid(done); setOpen(undefined); }} load={load} />}
    </PageView>
  );
}

/** What both lists have above them. */
export function MarketSearch<F extends string>({ count, change, filters, filter, pick, action, children }: { count: string; change: (query: string) => void; filters: [F, string][]; filter: F; pick: (filter: F) => void; /** Beside the field. */ action?: ReactNode; children?: ReactNode }) {
  return (
    <div className="market-search">
      <div className="market-field"><label><Icon name="search" /><input type="text" data-testid="market-search" placeholder={count} aria-label={count} spellCheck={false} autoComplete="off" maxLength={100} onInput={(event) => change(event.currentTarget.value)} /></label>{action}</div>
      {children}
      <div className="market-filters" role="radiogroup" aria-label="What is shown">{filters.map(([id, name]) => <label key={id}><input type="radio" name="market-filter" data-testid={`market-filter-${id}`} checked={filter === id} onChange={() => pick(id)} />{name}</label>)}</div>
    </div>
  );
}

/** One of agents.json that the registry doesn't know. */
function OwnRow({ server, agent: { id, name, icon }, own, also, now }: { server: Server; agent: MarketAgents["others"][number]; own: Agent | undefined; also: string; now: number }) {
  const last = own && lastWords(own, now);
  const about = ["Only in agents.json of this server", own?.last !== undefined && last?.about, also].filter(Boolean).join(". ");
  const state = last?.state ?? { words: "From agents.json", tone: "allowed" };
  return (
    <li data-testid="market-agent" data-name={id}>
      <AgentPicture name={name} icon={icon?.startsWith("data:image/svg+xml") ? icon : undefined} />
      <div className="app-name"><span className="code-order">{shown(name)}</span><small className="code-order">{shown(about)}</small></div>
      <span className={`status ${state.tone}`}><span>{state.words}</span></span>
      {own?.last?.how === "signed_out" && <SignInButton server={server} id={id} name={name} />}
    </li>
  );
}
const SignInButton = ({ server, id, name }: { server: Server; id: string; name: string }) => (
  <button type="button" className="secondary" data-testid="market-sign-in" data-value={id} disabled={server.state !== "ready"} aria-label={`Sign in to ${shown(name)}`} onClick={() => openSignIn(id, { server: server.key })}>Sign in</button>
);

function AgentRow({ server, agent, own, also, now, canInstall, open, failed, again }: { server: Server; agent: MarketAgent; /** As this server can start it. */ own: Agent | undefined; also: string; now: number; canInstall: boolean; open: () => void; failed: (said: string) => void; again: () => void }) {
  const { id, name, version, about, job, installed, update, ofFile, needs, way } = agent;
  const isHere = (installed !== null || ofFile) && !job;
  const last = isHere && own ? lastWords(own, now) : undefined;
  const isOut = own?.last?.how === "signed_out";
  // What went wrong with an installation counts more than how it was used before.
  const state = last && !agent.failed ? last.state ?? (own!.last === null ? undefined : agentState({ ...agent, update: false })) : agentState(agent);
  const more = isHere ? [update && `${shown(version)} is available`, ofFile && "From agents.json", own?.last !== undefined && last?.about, also].filter(Boolean).join(". ") : job ? "" : also;
  const signIn = isHere && isOut && !agent.failed;
  const isReady = last !== undefined && !last.signIn && !update && !agent.failed;
  const stop = () => void client.at(server.key).stopAgentInstall(id).catch((error: unknown) => failed(words(error)));
  const label = shown(name);
  const warns = agentWarnings(agent).length > 0;
  return (
    <li data-testid="market-agent" data-name={id} data-state={job ? job.stage : installed ? "installed" : "none"}>
      <AgentPicture name={name} icon={agent.icon} />
      <button type="button" className="app-name" data-testid="market-agent-open" onClick={open}><span className="code-order">{label} <code>{shown(installed?.version ?? version)}</code></span><small className="code-order">{agent.failed && !job ? shown(agent.failed.words) : isHere && more ? shown(more) : [shown(about).replace(/\.$/, ""), shown(more)].filter(Boolean).join(". ")}</small></button>
      {warns && !state && <span className="status needs_you"><span>Look first</span></span>}
      {state && <span className={`status ${state.tone}`}><span>{shown(state.words)}</span></span>}
      {job ? job.stage !== "removes" && <button type="button" className="secondary" data-testid="market-stop" aria-label={`Stop ${label}`} onClick={stop}>Stop</button>
        : signIn && !update ? <SignInButton server={server} id={id} name={name} />
        : isReady ? null
        : installed || ofFile || way === null ? <button type="button" className="secondary" data-testid="market-agent-details" aria-label={`${update ? "Update" : "Details of"} ${label}`} onClick={open}>{update && canInstall && !ofFile ? "Update" : "Details"}</button>
        : needs ? <button type="button" className="secondary" data-testid="market-again" aria-label={`Look again for ${label}`} onClick={again}>Retry</button>
        : canInstall && <button type="button" className="secondary with-icon" data-testid="market-install-open" aria-label={`Install ${label}`} onClick={open}><Icon name="download" />Install</button>}
    </li>
  );
}

/** Everything about it before it is installed, and what one can do with it after that. */
export function AgentDialog({ server, seen, newest, show, canInstall, close, finish, load }: { server: Server; seen: MarketAgent; newest: MarketAgent | undefined; show: (agent: MarketAgent) => void; canInstall: boolean; close: () => void; finish: (said: string) => void; load: () => void }) {
  const { agent, changed } = openedAgent(seen, newest);
  const { id, name, version, authors, license, way, needs, installed, update, ofFile, failed, asks, job, print } = agent;
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const isOver = useRef(false);
  useEffect(() => { isOver.current = false; return () => { isOver.current = true; }; }, []);
  const label = shown(name);
  const picture = <AgentPicture name={name} icon={agent.icon} />;
  const where = whereText(server);
  const at = client.at(server.key);
  const run = (work: Promise<unknown>, then: () => void) => {
    setBusy(true);
    setProblem("");
    work.then(() => { if (!isOver.current) then(); }, (error: unknown) => {
      // The list can have something else now. The user has to see it before they say yes again.
      load();
      if (isOver.current) return;
      setBusy(false);
      setProblem(words(error));
    });
  };
  const shownWay = installed && !update ? installed.way : way;
  const isNew = !installed || update;
  const can = canInstall && !changed && isNew && !ofFile && way !== null && needs === null && print !== null && job === null;
  const hash = shownWay && hashText(shownWay, label);
  const sha256 = shownWay?.kind === "program" ? (isNew ? shownWay.sha256 : (installed?.sha256 ?? null)) : null;
  const variables = shownWay ? Object.entries(shownWay.env) : [];
  if (asking) {
    return (
      <Dialog name="market-agent-dialog" title={`Remove ${label}?`} about={`From ${where}`} picture={picture} close={() => { if (!busy) close(); }}>
        <p>Its program goes. Your sessions with it stay, and you can read them. What it saved in your home folder, such as its sign-in, stays too.</p>
        {busy && <p className="status running"><span>Ends its sessions that do nothing, and removes it</span></p>}
        {problem && <p className="dialog-error" role="alert" data-testid="market-problem">{problem}</p>}
        <div className="dialog-actions">
          <button type="button" className="refuse" disabled={busy} onClick={() => { setAsking(false); setProblem(""); }}>Back</button>
          <button type="button" className="secondary error" data-testid="market-remove" disabled={busy} onClick={() => run(at.removeAgent(id), () => finish(`${label} is removed from ${where}.`))}>{busy ? "Removing" : "Remove"}</button>
        </div>
      </Dialog>
    );
  }
  return (
    <Dialog name="market-agent-dialog" title={installed && !update ? label : `${update ? "Update" : "Install"} ${label}${can ? "?" : ""}`} about={`On ${where}`} picture={picture} close={close}>
      {agentWarnings(agent).map((said) => <p key={said} className="key-note" data-testid="market-warning"><Icon name="alert" /><span className="code-order">{shown(said)}</span></p>)}
      {failed && !job && (
        <div className="market-failed" data-testid="market-failed" role="alert">
          <p className="dialog-error">{shown(failed.words)}.</p>
          {failed.expected !== undefined && <dl className="market-facts"><dt>The registry says</dt><dd><code>{shown(failed.expected)}</code></dd><dt>It was</dt><dd><code>{shown(failed.got ?? "")}</code></dd></dl>}
          {failed.printed && <pre className="tool-printed code-order" tabIndex={0}>{shown(failed.printed)}</pre>}
        </div>
      )}
      <dl className="market-facts" data-testid="market-facts">
        <dt>Made by</dt><dd className="code-order">{authors.length > 0 ? `${shown(authors.join(", "))} (only its entry says this)` : "Its entry names nobody"}</dd>
        <dt>Version</dt><dd className="code-order">{installed && update ? `${shown(installed.version)} now, then ${shown(version)}` : shown(installed?.version ?? version)}</dd>
        <dt>Licence</dt><dd className="code-order">{shown(license) || "Its entry has none"}</dd>
        {shownWay && (
          <>
            <dt>Comes from</dt><dd className="code-order" data-testid="market-source">{shown(sourceText(shownWay))}</dd>
            <dt>Runs</dt><dd><code className="code-order" data-testid="market-command">{shown(wayCommand(shownWay))}</code></dd>
            {variables.length > 0 && <><dt>With</dt><dd>{variables.map(([variable, value]) => <code key={variable} className="code-order">{shown(`${variable}=${value}`)}</code>)}</dd></>}
            <dt>Download</dt><dd>{isNew ? hash!.words : shownWay.kind !== "program" ? hash!.words : hash!.sure ? "It was the file that the registry names." : "The registry had no hash for it."}{sha256 && <code data-testid="market-hash">{shown(sha256)}</code>}</dd>
          </>
        )}
        {(agent.website !== null || agent.repository !== null) && <><dt>Pages</dt><dd className="market-pages">{agent.website !== null && <OpenThere url={agent.website} testId="market-website">{URL.parse(agent.website)?.host ?? "Website"}</OpenThere>}{agent.repository !== null && agent.repository !== agent.website && <OpenThere url={agent.repository} testId="market-repository">Its code</OpenThere>}</dd></>}
      </dl>
      {ofFile && <p className="form-note" data-testid="market-of-file">agents.json on {where} has this agent, and ADE doesn't change that file. Take it out there to install this one.</p>}
      {way === null && !ofFile && <p className="form-note">The registry has nothing of it for the system of {where}, or ADE can't use what it has.</p>}
      {needs !== null && isNew && !ofFile && !changed && <p className="key-note" data-testid="market-needs"><Icon name="alert" /><span>It needs {needs === "node" ? "Node.js with npm" : "uv"}, which {where} doesn't have. Install that first, and look again.</span></p>}
      {hash && !hash.sure && can && <p className="key-note" data-testid="market-no-hash"><Icon name="alert" /><span>Nobody can say whether this download is the right file. Install it only if you trust its address.</span></p>}
      {(can || installed) && !asks && !ofFile && <p className="key-note" data-testid="market-decides"><Icon name="alert" /><span>It decides by itself when to ask you. ADE doesn't know how to tell it that it must ask before it changes something.</span></p>}
      {can && <p data-testid="market-trust">It runs on {where} as you, with the same access to your files that you have. The registry only looks whether an agent starts. Nobody checks what it does.</p>}
      {installed?.skippedScripts && !update && <p className="form-note" data-testid="market-scripts">A package of it wanted to run a script during the installation. ADE didn't let it. If something is missing, this can be why.</p>}
      {changed && <p className="key-note" role="alert" data-testid="market-changed"><Icon name="alert" /><span>{newest ? "The registry has something else for this agent now. Look at it before you go on." : "The registry doesn't have this agent any more."}</span>{newest && <button type="button" className="secondary" data-testid="market-show-new" onClick={() => show(newest)}>Show it</button>}</p>}
      {problem && <p className="dialog-error" role="alert" data-testid="market-problem">{problem}</p>}
      <div className="dialog-actions">
        {installed && !ofFile && job === null && <button type="button" className="quiet-button apart" data-testid="market-remove-open" disabled={busy || server.state !== "ready"} onClick={() => { setProblem(""); setAsking(true); }}>Remove</button>}
        {needs !== null && isNew && !ofFile && <button type="button" className="secondary" data-testid="market-again" onClick={load}>Retry</button>}
        {installed && !ofFile && !update && job === null && <button type="button" className="secondary" data-testid="market-sign-in" disabled={server.state !== "ready"} onClick={() => { close(); openSignIn(id, { server: server.key }); }}>Sign in</button>}
        <button type="button" className="refuse" disabled={busy} onClick={close}>{can ? "Cancel" : "Close"}</button>
        {can && <button type="button" className="primary" data-testid="market-install" disabled={busy} onClick={() => run(at.installAgent(id, print), () => finish(""))}>{update ? "Update" : "Install"}</button>}
      </div>
    </Dialog>
  );
}
