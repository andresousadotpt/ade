import type { Agent, MarketAgent, MarketAgents, Server } from "@ade/client";
import { useEffect, useState, type ReactNode } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { lastWords, missingAgents, onlyThere, serversWith } from "./agent-words.ts";
import { AgentPicture } from "./app-logo.tsx";
import { openMarket, openSignIn } from "./app.ts";
import { useNow } from "./clock.ts";
import { client, useAgentsVersion, useServers } from "./core.ts";
import { Icon } from "./icons.tsx";
import type { AgentDialog } from "./market-agents.tsx";
import { agentState } from "./market-words.ts";
import { RowView, shown, type Row } from "./page.tsx";
import { whereText } from "./tool-words.ts";
import "./market.css";

// The agents of one server: whether they are ready, and those that are only on another one. From the mockups 08, 09, 35 and 42.

/** What the marketplace of this server has saved. It asks no registry. */
function useSaved(server: Server) {
  const [list, setList] = useState<MarketAgents>();
  const key = server.state === "ready" ? server.key : undefined;
  const load = () => {
    // An older server has none. Then the rows say less.
    if (key !== undefined) client.at(key).marketAgents().then(setList, () => {});
  };
  useEffect(() => {
    load();
    return key === undefined ? undefined : client.at(key).onMarket(load);
  }, [key]);
  return { list, load };
}

type Props = {
  server: Server;
  /** With large logos, as in the marketplace. */
  big?: boolean;
  /** Also those that are ready can sign in once more. */
  again?: boolean;
  testId: string;
  /** When there is no agent at all. */
  none: ReactNode;
};
export function ServerAgents({ server, big = false, again = false, testId, none }: Props) {
  const now = useNow();
  const servers = useServers();
  useAgentsVersion();
  const agentsOf = (key: string) => client.server(key)?.agents();
  const agents = agentsOf(server.key);
  const { list, load } = useSaved(server);
  const [open, setOpen] = useState<MarketAgent>();
  // The whole marketplace is only needed for its dialog.
  const [Install, setInstall] = useState<typeof AgentDialog>();
  const install = (entry: MarketAgent) => void import("./market-agents.tsx").then(({ AgentDialog }) => {
    setInstall(() => AgentDialog);
    setOpen(entry);
  }, () => openMarket("agents", server.key));
  const ready = server.state === "ready";
  const entryOf = (id: string) => list?.agents.find((one) => one.id === id);

  const here = (agent: Agent): Row => {
    const { id, name, icon } = agent;
    const { state, about, signIn } = lastWords(agent, now);
    const label = shown(name);
    return {
      id: `agent-${id}`, testId, dataName: id, name, about, icon: picture(name, icon), ...(state ? { state } : {}), version: entryOf(id)?.installed?.version,
      control: signIn
        ? <button type="button" className="secondary" data-testid="agent-sign-in" data-value={id} disabled={!ready} aria-label={`Sign in to ${label}`} onClick={() => openSignIn(id, { server: server.key })}>Sign in</button>
        : again && <button type="button" className="quiet-button" data-testid="agent-sign-in" data-value={id} disabled={!ready} aria-label={`Sign in again to ${label}`} onClick={() => openSignIn(id, { server: server.key })}>Sign in again</button>,
    };
  };
  const picture = (name: string, icon: string | null | undefined) => (big ? <AgentPicture name={name} icon={icon ?? undefined} /> : <AgentIcon name={name} icon={icon} />);
  const elsewhere = ({ id, name, icon }: Agent): Row | undefined => {
    const entry = entryOf(id);
    // Nothing that this server could not install.
    if (!entry || (!entry.job && (!list!.canInstall || entry.way === null))) return undefined;
    const state = agentState(entry);
    return {
      id: `agent-${id}`, testId: "agent-elsewhere", dataName: id, name, about: onlyThere(serversWith(id, server.key, servers, agentsOf).map(whereText)), icon: picture(name, icon),
      ...(state && state.tone !== "allowed" ? { state } : {}),
      control: !entry.job && <button type="button" className="secondary with-icon" data-testid="agent-install" data-value={id} disabled={!ready} aria-label={`Install ${shown(name)}`} onClick={() => install(entry)}><Icon name="download" />Install</button>,
    };
  };
  const others = agents ? missingAgents(agents, servers.filter(({ key }) => key !== server.key).map(({ key }) => agentsOf(key) ?? [])) : [];
  const rows = [...(agents ?? []).map(here), ...others.map(elsewhere).filter((row) => row !== undefined)];
  return (
    <>
      {rows.length > 0 && <ul className={big ? "market-agents" : "settings-rows"}>{rows.map((row) => (big ? <BigRow key={row.id} row={row} /> : <RowView key={row.id} row={row} />))}</ul>}
      {!agents ? <p className="settings-note">ADE asks for them when it is connected.</p> : agents.length === 0 && none}
      {open && Install && <Install key={open.id} server={server} seen={open} newest={entryOf(open.id)} show={setOpen} canInstall={list!.canInstall && ready} close={() => setOpen(undefined)} finish={() => setOpen(undefined)} load={load} />}
    </>
  );
}

function BigRow({ row: { name, version, about, icon, state, control, testId, dataName } }: { row: Row }) {
  return (
    <li data-testid={testId} data-name={dataName}>
      {icon}
      <div className="app-name"><span className="code-order">{shown(name)}{version && <> <code>{shown(version)}</code></>}</span><small className="code-order">{shown(about)}</small></div>
      {state && <span className={`status ${state.tone}`}><span>{state.words}</span></span>}
      {control}
    </li>
  );
}

export const FindAgents = ({ leave, server, quiet = false }: { /** Before the page of the marketplace opens. */ leave?: () => void; server: string; quiet?: boolean }) => (
  <button type="button" className={quiet ? "quiet-button apart" : "secondary"} data-testid="find-agents" onClick={() => { leave?.(); openMarket("agents", server); }}>Find more agents</button>
);
