import type { Machine, Row, Server, Session, Shared } from "@ade/client";
import { serverOf } from "@ade/client";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import { AgentIcon, useAgent } from "./agent-icon.tsx";
import { closeServers, computer, newSessionOn, openAdd, openMarket, openServers, openServerTerminal, openSession, type ServersPage } from "./app.ts";
import { few, nameWithKey } from "./backup-names.ts";
import { CleanUp } from "./cleanup.tsx";
import { useNow } from "./clock.ts";
import { copiesSection, copiesSpace, RemoveCopy, useCopies } from "./copies.tsx";
import { client, useSelf, useServers } from "./core.ts";
import { LeaveQuestion } from "./leave-group.tsx";
import { Dialog } from "./dialog.tsx";
import { EnvironmentPage } from "./environment.tsx";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { moveFocus, PageView, SectionView, shown, words } from "./page.tsx";
import { CarryHelp } from "./carry-help.tsx";
import { InstallServer, type Wanted } from "./install.tsx";
import { ServerAgents } from "./server-agents.tsx";
import { isOlder } from "./install-words.ts";
import { runsHere } from "./role.ts";
import { useLooks, type Look } from "./server-looks.ts";
import { addressProblem, addressWords, awayWords, behindWords, clientsOf, countSessions, countWords, cpuWords, facts, isClient, keyWords, memoryWords, seenWords, serverName, span, STATES, usedWords, allWants, wayWords, isDirect } from "./server-words.ts";
import { Yes } from "./link-panel.tsx";
import { countLinks, linkKey, linksOf, linkWords, projectWords, type LinkLook, type MapLink } from "./server-links.ts";
import { MapPage } from "./server-map.tsx";
import { ConnectedApps, Ports, Projects, TABS, type ServerTab } from "./server-tabs.tsx";
import { useLinks } from "./use-links.ts";
import { useProcesses, useTailnet } from "./use-processes.ts";
import { SharedPage } from "./shared-page.tsx";
import { groupSessions } from "./session-list.ts";
import { space } from "./settings-pages.ts";
import { useAllVariables } from "./use-variables.ts";
import { list } from "./variables.ts";
import "./servers.css";

// The section Servers, from the mockups 07 and 08: all of them, the variables of each, and a page for one.

/** The list on the left has all of them. */
const MOST_SESSIONS = 12;

const useSessions = () => useSyncExternalStore(client.subscribeSessions, client.sessions);

/** The version of the server of this app, which the others can get. It only changes with the app. */
let ownVersion = "";
function useOwnVersion(): string {
  const [version, setVersion] = useState(ownVersion);
  useEffect(() => {
    if (ownVersion === "") client.home.about().then((about) => setVersion((ownVersion = about.version)), () => {});
  }, []);
  return version;
}

export default function Servers({ page }: { page: ServersPage }) {
  const servers = useServers();
  const self = useSelf();
  const sessions = useSessions();
  const book = useAllVariables(servers);
  const [removing, setRemoving] = useState<Server>();
  const [installing, setInstalling] = useState<Wanted>();
  const nav = useRef<HTMLElement>(null);
  const on = typeof page === "object" && "server" in page ? servers.find(({ key }) => key === page.server) : undefined;
  const isSelf = typeof page === "object" && "server" in page && page.server === "" && !runsHere();

  useLayoutEffect(() => nav.current!.querySelector<HTMLElement>("[aria-current]")?.focus(), []);
  useEffect(() => {
    const keyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing || event.defaultPrevented || document.querySelector("dialog[open]") || (event.target as Element | null)?.closest?.(".pty")) return;
      event.preventDefault();
      closeServers();
      document.querySelector<HTMLElement>('[data-testid="rail-servers"]')?.focus();
    };
    window.addEventListener("keydown", keyDown);
    return () => window.removeEventListener("keydown", keyDown);
  }, []);
  const move = (event: KeyboardEvent) => moveFocus(event, [...nav.current!.querySelectorAll<HTMLElement>("button")]);
  const onMap = page === "map" || (typeof page === "object" && "link" in page);
  const item = (name: string, icon: "servers" | "link" | "sync" | "key" | "laptop" | "server", to: ServersPage, current: boolean, testId: string, side: string) => (
    <button key={testId + name} type="button" data-testid={testId} data-name={name} aria-current={current || undefined} onClick={() => openServers(to)}>
      <Icon name={icon} /><span className="cut">{name}</span>{side && <small>{side}</small>}
    </button>
  );
  const side = (server: Server) => {
    if (server.state !== "ready") return STATES[server.state].words;
    const { waiting, running } = countSessions(sessions.filter(({ id }) => serverOf(id) === server.key));
    return waiting > 0 ? `${waiting} ${waiting === 1 ? "needs" : "need"} you` : running > 0 ? `${running} running` : "";
  };
  return (
    <div className="settings" data-testid="servers">
      <nav ref={nav} aria-label="Servers" onKeyDown={move}>
        <h1>Servers</h1>
        <div className="settings-group">
          {item("All servers", "servers", "all", page === "all", "servers-all", String(servers.length))}
          {item("Map", "link", "map", onMap, "servers-map", countLinks(linksOf(servers, client.shared()?.items, NO_LOOKS).length))}
          {item("Shared settings", "sync", "shared", page === "shared", "servers-shared", behindWords(servers))}
          {item("Environment", "key", "environment", page === "environment", "servers-environment", book.all.length > 0 ? String(book.all.length) : "")}
          {servers.map((server) => item(serverName(server), server.key === "" ? "laptop" : "server", { server: server.key }, on === server, "servers-one", side(server)))}
          {!runsHere() && item(serverName(self), "laptop", { server: "" }, isSelf, "servers-self", "")}
        </div>
      </nav>
      {onMap ? <MapOfServers servers={servers} sessions={sessions} open={typeof page === "object" && "link" in page ? page.link : undefined} />
        : page === "environment" ? <EnvironmentPage servers={servers} book={book} />
        : page === "shared" ? <SharedPage servers={servers} remove={setRemoving} />
        : isSelf ? <ThisClient self={self} />
        : on ? <OneServer key={on.key} server={on} copies={typeof page === "object" && "server" in page ? page.copies : undefined} servers={servers} sessions={sessions} remove={() => setRemoving(on)} install={(task) => setInstalling({ task, server: on })} />
        : <AllServers servers={servers} sessions={sessions} add={() => openAdd("choose")} remove={setRemoving} />}
      {installing && <InstallServer wanted={installing} close={() => setInstalling(undefined)} />}
      {removing && <RemoveServer server={removing} servers={servers} close={() => setRemoving(undefined)} />}
    </div>
  );
}

const NO_LOOKS: ReadonlyMap<string, LinkLook> = new Map();

function MapOfServers({ servers, sessions, open }: { servers: Server[]; sessions: Session[]; open: string | undefined }) {
  return <MapPage servers={servers} sessions={sessions} looks={useLooks(servers)} open={open} now={useNow()} />;
}

/** More access of other servers that waits for a yes here. */
function Wants({ server, servers, links, reload }: Visits) {
  return links.map((link) => link.wants && <Yes key={link.from} wants={link.wants} from={servers.find(({ id }) => id === link.from)!} to={server} servers={servers} done={reload} />);
}
/** The links that lead to this server. */
type Visits = { server: Server; servers: Server[]; links: MapLink[]; reload: () => Promise<void> };
function Visitors({ server, servers, links: own }: Omit<Visits, "reload">) {
  const nameOf = (id: string) => servers.find((one) => one.id === id)!;
  return (
    <section data-testid="server-visitors">
      <h2>Agents of other servers</h2>
      {own.some(({ access }) => access.level !== "none") && (
        <ul className="settings-rows">
          {own.filter(({ access }) => access.level !== "none").map((link) => (
            <li key={link.from} className="setting" data-testid="server-visitor" data-name={nameOf(link.from).name}>
              <span className="setting-icon"><Icon name="link" /></span>
              <div><p>Agents on {serverName(nameOf(link.from))}</p><p className="setting-about">{linkWords(link)}. {projectWords(link.access)}</p></div>
              <button type="button" className="secondary" aria-label={`Change what agents on ${serverName(nameOf(link.from))} may do`} onClick={() => openServers({ link: linkKey(link) })}>Change</button>
            </li>
          ))}
        </ul>
      )}
      {own.length === 0 && <p className="settings-note">None may use {serverName(server)}. You can let them on the map of your servers.</p>}
    </section>
  );
}

const isAway = ({ state }: Server) => state !== "ready" && state !== "connecting";

// All servers

function AllServers({ servers, sessions, add, remove }: { servers: Server[]; sessions: Session[]; add: () => void; remove: (server: Server) => void }) {
  const now = useNow();
  const looks = useLooks(servers);
  const waiting = groupSessions(sessions).needs_you.filter(({ id }) => servers.some((server) => server.key === serverOf(id) && server.state === "ready")).sort((a, b) => a.statusAt - b.statusAt);
  const removed = client.shared()?.removedBy;
  const self = useSelf();
  // A server can say at any time that it runs no agents, and is then not in the list.
  const clients = clientsOf(servers, client.shared()).filter(({ id }) => id !== self.id).map(({ id, name }, _, all) => shown(nameWithKey(id!, name, [...servers, ...all])));
  return (
    <PageView
      name="Servers" about={runsHere() ? `Computers that run your agents. Sessions on the other ones go on when ${computer.replace(/^T/, "t")} is off.` : "Computers that run your agents. Their sessions go on when this one is off."} testId="servers-page"
      action={<button type="button" className="primary with-icon" data-testid="server-add" onClick={add}><Icon name="plus" />Add server</button>}
    >
      {removed && servers.length === 1 && <p className="form-note warning" data-testid="servers-removed">Another computer removed this one from the group. Its own sessions and settings are still here.</p>}
      <ul className="server-rows">
        {servers.map((server) => <ServerRow key={server.key} server={server} sessions={sessions} look={looks.get(server.key)} now={now} remove={() => remove(server)} />)}
      </ul>
      {clients.length > 0 && (
        <div className="server-box" data-testid="server-clients">
          <p>{list(few(clients))} {clients.length === 1 ? "is in the group, too, and only controls" : "are in the group, too, and only control"} other computers.</p>
          <button type="button" className="secondary" onClick={() => openServers("shared")}>Shared settings</button>
        </div>
      )}
      {waiting.length > 0 && (
        <section>
          <h2>Waiting for you</h2>
          <ul className="settings-rows">{waiting.map((session) => <WaitingRow key={session.id} session={session} server={servers.find(({ key }) => key === serverOf(session.id))!} now={now} />)}</ul>
        </section>
      )}
    </PageView>
  );
}

function ServerRow({ server, sessions, look, now, remove }: { server: Server; sessions: Session[]; look: Look | undefined; now: number; remove: () => void }) {
  const agents = useSyncExternalStore(client.subscribeAgents, () => client.server(server.key)?.agents());
  const { words: state, tone } = STATES[server.state];
  const away = isAway(server);
  const name = serverName(server);
  const about = server.key === "" ? look?.about.system ?? "" : wayWords(server);
  const newest = useOwnVersion();
  const load = server.state === "ready" ? (look && server.key !== "" && isOlder(look.about.version, newest) ? `ADE ${shown(look.about.version)} is older than this app` : look ? `CPU ${cpuWords(look.about)}, ${memoryWords(look.about)} memory` : "")
    : server.state === "reconnecting" ? "Connection lost, trying again"
    : server.state === "refused" ? "It doesn't let this app in"
    : server.state === "offline" ? seenWords(server.lastSeen, now) : "";
  return (
    <li data-testid="server" data-name={server.name} data-state={server.state}>
      <button type="button" className="server-name" data-testid="server-open" onClick={() => openServers({ server: server.key })}><span>{name}</span><small className="code-order">{about}</small></button>
      <span className={`status ${tone}`}><span>{state}</span></span>
      <span className="server-fact">{countWords(countSessions(sessions.filter(({ id }) => serverOf(id) === server.key)), away)}</span>
      <span className="server-fact">{load}</span>
      <span className="server-agents">{agents?.slice(0, 4).map(({ id, name, icon }) => <AgentIcon key={id} name={name} icon={icon} />)}</span>
      <Menu button={<Icon name="more" />} label={`More about ${name}`} testId="server-menu" className="icon-button">
        {(close) => (
          <div role="menu" aria-label={name} className="menu-items">
            <button type="button" role="menuitem" data-testid="server-new-session" disabled={server.state !== "ready"} onClick={() => { close(); newSessionOn(server.key); }}>New session here</button>
            {server.key !== "" && <button type="button" role="menuitem" data-testid="server-remove" onClick={() => { close(); remove(); }}>Remove</button>}
          </div>
        )}
      </Menu>
    </li>
  );
}

const WANTS = { approval: "wants your approval", question: "has a question", value: "needs a value", command: "wants to run a command with secrets", proposal: "wrote something for you to send" } as const;

function WaitingRow({ session, server, now }: { session: Session; server: Server; now: number }) {
  const agent = useAgent(session.agent, session.id);
  const name = agent?.name ?? session.agent;
  const { id, statusAt, waiting, lastSeq, link } = session;
  const [rows, setRows] = useState<Row[]>();
  useEffect(() => setRows(undefined), [id, statusAt, waiting]);
  // Each new row can be another one that waits, or an answer.
  useEffect(() => {
    if (link || (waiting !== "approval" && waiting !== "question")) return;
    let on = true;
    // Without it, the line says less.
    client.of(id).openRows(id).then((next) => on && setRows(next), () => on && setRows(undefined));
    return () => {
      on = false;
    };
  }, [id, statusAt, waiting, lastSeq, link !== undefined]);
  return (
    <SessionLine
      testId="waiting" session={session} title={`${shown(name)} ${link ? "wants to use this server" : waiting ? (allWants(rows) ?? WANTS[waiting]) : "needs you"}`} about={`${shown(session.title)}, ${shown(session.project)} on ${serverName(server)}`}
      icon={<AgentIcon name={name} icon={agent?.icon} />} state={span(session.statusAt, now)} tone="needs_you" button="Review"
    />
  );
}

function SessionLine({ testId, session, title, about, icon, state, tone, button }: { testId: string; session: Session; title: string; about: string; icon: ReactNode; state: string; tone: string; button: string }) {
  return (
    <li className="setting" data-testid={testId} data-session={session.id}>
      <span className="setting-icon">{icon}</span>
      <div><p>{title}</p><p className="setting-about">{about}</p></div>
      <span className={`status ${tone}`}><span>{state}</span></span>
      <button type="button" className="secondary" aria-label={`${button} ${shown(session.title)}`} onClick={() => openSession(session.id)}>{button}</button>
    </li>
  );
}

// One server

type Visited = { server: Server; /** The user asked for them, and how often. */ copies: number | undefined; servers: Server[]; sessions: Session[]; remove: () => void; install: (task: "update" | "remove") => void };
function OneServer({ server, copies, servers, sessions, remove, install }: Visited) {
  const now = useNow();
  const look = useLooks([server]).get(server.key);
  const { processes, problem: unseen } = useProcesses(server);
  const direct = isDirect(server, useTailnet([server]));
  const { links, reload } = useLinks(servers);
  const visits = links.filter(({ to }) => to === server.id);
  const [tab, setTab] = useState<ServerTab>(copies === undefined ? "overview" : "settings");
  useEffect(() => {
    if (copies !== undefined) setTab("settings");
  }, [copies]);
  const newest = useOwnVersion();
  const { needs_you, working, done } = groupSessions(sessions.filter(({ id }) => serverOf(id) === server.key));
  const all = sessions.filter(({ id }) => serverOf(id) === server.key);
  const own = [...needs_you, ...working, ...done];
  const home = server.key === "";
  const ready = server.state === "ready";
  const away = isAway(server);
  const old = !home && look !== undefined && isOlder(look.about.version, newest);
  const about = home ? "The server of this app" : wayWords(server);
  const problem = ready ? undefined
    : server.state === "refused" ? `The app on ${serverName(server)} has not let this app in. Open Servers there, choose that computer, and turn on this one in its Settings, under "Apps that can use it".`
    : `${awayWords(server)}. ${seenWords(server.lastSeen, now)}. What is saved here can still be read.`;
  return (
    <PageView
      name={serverName(server)} about={about} testId="server-page"
      action={(
        <>
          <button type="button" className="secondary with-icon" data-testid="server-terminal" disabled={!ready} onClick={() => openServerTerminal(server.key)}><Icon name="terminal" />Open terminal</button>
          <button type="button" className="primary with-icon" data-testid="server-new-session" disabled={!ready} onClick={() => newSessionOn(server.key)}><Icon name="plus" />New session here</button>
        </>
      )}
    >
      <div className="page-tabs" role="tablist" aria-label={serverName(server)} onKeyDown={(event) => moveAcross(event)}>
        {TABS.map(([id, name]) => <button key={id} type="button" role="tab" data-testid="server-tab" data-tab={id} aria-selected={tab === id} tabIndex={tab === id ? undefined : -1} onClick={() => setTab(id)}>{name}</button>)}
      </div>
      {problem && <p className={server.state === "connecting" ? "settings-note" : "form-note warning"} role="status" data-testid="server-away">{problem}</p>}
      {old && (
        <div className="server-box update-box" data-testid="server-old">
          <p>{serverName(server)} runs ADE {shown(look!.about.version)}, and this app has {newest}. What is new may not work there.</p>
          <button type="button" className="secondary" data-testid="server-update" onClick={() => install("update")}>Update</button>
        </div>
      )}
      <Wants server={server} servers={servers} links={visits} reload={reload} />
      {tab === "projects" && <Projects server={server} sessions={all} />}
      {tab === "apps" && <ConnectedApps server={server} />}
      {tab === "ports" && <Ports server={server} processes={processes} problem={unseen} sessions={all} />}
      {tab === "overview" && <>
        {!away && <dl className="server-facts">{facts(look?.about, look?.ms, now, direct).map(([name, value]) => <div key={name}><dt>{name}</dt><dd>{shown(value)}</dd></div>)}</dl>}
        <section>
          <h2>Sessions</h2>
          {own.length > 0 && <ul className="settings-rows">{own.slice(0, MOST_SESSIONS).map((session) => <OwnSession key={session.id} session={session} used={away ? undefined : processes?.sessions[session.id]} away={away} now={now} />)}</ul>}
          {own.length === 0 ? <p className="settings-note">There are none.</p> : own.length > MOST_SESSIONS && <p className="settings-note">And {own.length - MOST_SESSIONS} more, in the list of sessions.</p>}
        </section>
        <section>
          <h2>Agents on this server</h2>
          <ServerAgents server={server} big testId="server-agent" none={<p className="settings-note">It has no agents yet. <button type="button" className="text-button" onClick={() => openMarket("agents", server.key)}>Get one from the Marketplace</button></p>} />
        </section>
      </>}
      {tab === "settings" && <>
        {server.machine && <Card key={JSON.stringify([server.machine.name, server.machine.addresses])} server={server} />}
        <SeparateCopies key={`copies ${copies}`} server={server} asked={copies !== undefined} />
        <Settled server={server} sessions={sessions} />
        {(ready || server.state === "connecting") && <Apps server={server} />}
        {servers.length > 1 && <Visitors server={server} servers={servers} links={visits} />}
        {!home && (
          <section>
            <h2>Remove</h2>
            <div className="server-box">
              <p>{serverName(server)} leaves the group of your computers, and its sessions go away here.</p>
              <button type="button" className="secondary error" data-testid="server-remove" onClick={remove}>Remove</button>
            </div>
            <div className="server-box">
              <p>ADE's server and its data are deleted there, over SSH.</p>
              <button type="button" className="secondary error" data-testid="server-uninstall" onClick={() => install("remove")}>Uninstall</button>
            </div>
          </section>
        )}
        {home && <Leave />}
      </>}
    </PageView>
  );
}

/** The arrow keys go through the tabs, and open them. */
function moveAcross(event: KeyboardEvent<HTMLElement>): void {
  const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
  const tabs = [...event.currentTarget.querySelectorAll<HTMLElement>("button")];
  const next = step === undefined ? undefined : tabs[tabs.indexOf(document.activeElement as HTMLElement) + step];
  if (!next) return;
  event.preventDefault();
  next.focus();
  next.click();
}

/** The sessions of a server that the user settled, and the way to delete them. */
function Settled({ server, sessions }: { server: Server; sessions: readonly Session[] }) {
  const [done, setDone] = useState("");
  const count = sessions.filter(({ id, settled, asker }) => settled && !asker && serverOf(id) === server.key).length;
  return (
    <section>
      <h2>Settled sessions</h2>
      <div className="server-box">
        <p>{done || (count === 0 ? "No session is settled." : `${count} ${count === 1 ? "session is" : "sessions are"} settled. Cleaning up deletes old ones, with their separate copies.`)}</p>
        <CleanUp server={server.key} name={serverName(server)} disabled={server.state !== "ready" || count === 0} done={setDone} />
      </div>
    </section>
  );
}

/** Git looks at each of them, so the server is asked only when the user wants to see them. */
function SeparateCopies({ server, asked }: { server: Server; asked: boolean }) {
  const [open, setOpen] = useState(asked);
  const place = useRef<HTMLDivElement>(null);
  const ready = server.state === "ready";
  const name = serverName(server);
  return (
    <div ref={place} data-testid="server-copies">
      {open ? <OpenCopies server={server} arrived={() => { if (asked) place.current!.scrollIntoView({ block: "start" }); }} /> : (
        <section>
          <h2>Separate copies</h2>
          <div className="server-box">
            <p>{ready ? `Copies of your projects that ADE made on ${name}, and the space that they use.` : `They can be seen when ${name} is connected.`}</p>
            <button type="button" className="secondary" data-testid="server-copies-show" disabled={!ready} onClick={() => setOpen(true)}>Show</button>
          </div>
        </section>
      )}
    </div>
  );
}

function OpenCopies({ server, arrived }: { server: Server; arrived: () => void }) {
  const copies = useCopies(server.key);
  const { answer, problem, tryLoad, removing } = copies;
  // Not earlier: the place is there only after everything in it.
  useEffect(() => {
    arrived();
  }, [answer === undefined]);
  if (!answer) {
    return (
      <section>
        <h2>Separate copies</h2>
        <p className="settings-note" role="status">{problem ? <>{problem} <button type="button" className="quiet-button" onClick={tryLoad}>Try again</button></> : server.state === "ready" ? "Counting, this can take a moment" : `They can be seen when ${serverName(server)} is connected.`}</p>
      </section>
    );
  }
  const section = copiesSection(copies);
  const count = answer.copies.length;
  return (
    <>
      <SectionView section={{ ...section, title: count === 0 ? section.title : `${section.title}, ${space(copiesSpace(answer.copies))}` }} />
      {problem && <p className="settings-note" role="alert">{problem}</p>}
      {removing && <RemoveCopy copies={copies} path={removing} />}
    </>
  );
}

/** This computer, when it only controls others. */
function ThisClient({ self }: { self: Server }) {
  return (
    <PageView name={serverName(self)} about="It only controls your other computers. You can change that in Settings." testId="server-page">
      {self.machine && <Card key={self.machine.name} server={self} />}
      <Leave />
    </PageView>
  );
}

function OwnSession({ session, used, away, now }: { session: Session; /** The memory of its agent, while that runs. */ used: number | undefined; away: boolean; now: number }) {
  const agent = useAgent(session.agent, session.id);
  const name = agent?.name ?? session.agent;
  const waits = session.status === "needs_you";
  const since = `${away ? "was " : ""}${waits ? "waiting for you" : "running"}, ${span(session.statusAt, now)}`;
  const state = session.status === "done" ? "Done" : since[0]!.toUpperCase() + since.slice(1);
  return (
    <SessionLine
      testId="server-session" session={session} title={shown(session.title)} about={`${shown(name)} in ${shown(session.project)}${used === undefined ? "" : `, ${usedWords(used)}`}`} icon={<AgentIcon name={name} icon={agent?.icon} />}
      state={state} tone={away || session.status === "done" ? "info" : waits ? "needs_you" : "running"} button={waits && !away ? "Review" : "Open"}
    />
  );
}

/** The name counts for every computer. An address of another one counts only here, because only it can say where it is. */
function Card({ server: { key, machine } }: { server: Server }) {
  const { id, name, addresses } = machine!;
  const home = key === "";
  /** Nobody connects to a computer that only controls others. */
  const isReached = !home || runsHere();
  const form = useRef<HTMLFormElement>(null);
  const [problem, setProblem] = useState("");
  const [said, setSaid] = useState("");
  const [busy, setBusy] = useState(false);
  const save = (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const [nameField, addressField] = [...form.current!.querySelectorAll("input")];
    const address = (addressField?.value ?? addresses[0] ?? "").trim();
    const wrong = nameField!.value.trim() === "" ? "It needs a name" : address === "" ? undefined : addressProblem(address);
    setSaid("");
    if (wrong) return setProblem(wrong);
    setProblem("");
    setBusy(true);
    client.home.setMachine(id, nameField!.value.trim(), address === "" ? [] : [address, ...addresses.slice(1)]).then(() => setSaid("Saved"), (error: unknown) => setProblem(words(error))).finally(() => setBusy(false));
  };
  const door = client.shared()?.door;
  return (
    <section>
      <h2>{isReached ? "Name and address" : "Name"}</h2>
      <form ref={form} className="server-box server-card" onSubmit={save} onInput={() => { setProblem(""); setSaid(""); }}>
        <label>Name<input type="text" className="value-field" data-testid="machine-name" maxLength={60} autoComplete="off" spellCheck={false} defaultValue={name} /></label>
        {isReached && <label>Address<input type="text" className="value-field" data-testid="machine-address" maxLength={300} autoComplete="off" spellCheck={false} placeholder="http://mac-mini:41830" defaultValue={addresses[0] ?? ""} /></label>}
        <button type="submit" className="secondary" data-testid="machine-save" disabled={busy}>Save</button>
        {(problem || said) && <p className={problem ? "form-note error" : "form-note"} role={problem ? "alert" : "status"} data-testid="machine-said">{problem || said}</p>}
        <p className="form-note code-order">Key: {keyWords(id)}</p>
        <p className="form-note">{!isReached ? "Your other computers see this name." : home ? "Your other computers see this name, and reach this one at the address." : "The name changes on all your computers. The address is only where this computer looks for it."}</p>
        {machine!.problem && !home && <p className="form-note warning">Copying settings: {shown(machine!.problem)}</p>}
      </form>
      {home && isReached && (door ? <CarryHelp port={door} /> : <p className="settings-note">Other computers can't connect, because the port for them is in use. Another ADE may run on this computer.</p>)}
    </section>
  );
}

/** Which apps may use this server. Only the server itself knows, so this asks it. */
function Apps({ server }: { server: Server }) {
  const from = client.at(server.key);
  const ready = server.state === "ready";
  const [shared, setShared] = useState<Shared>();
  const [problem, setProblem] = useState("");
  const [unread, setUnread] = useState("");
  /** The computer that the user is asked about. */
  const [sure, setSure] = useState<Machine>();
  const load = useCallback(() => void from.shared().then((next) => { setShared(next); setUnread(""); }, (error: unknown) => setUnread(words(error))), [from]);
  useEffect(() => {
    if (ready) load();
    return from.onShared(load);
  }, [ready, from, load]);
  const mine = client.shared()?.me;
  const nameOf = ({ id, name }: Machine) => (id === mine ? serverName(client.self()) : shown(name));
  const aboutOf = (machine: Machine) => `${machine.id === mine ? "This app" : addressWords(machine.addresses[0])}, key ${keyWords(machine.id)}`;
  const others = shared?.machines.filter(({ id }) => id !== shared.me) ?? [];
  const change = (id: string, allowed: boolean) => {
    setSure(undefined);
    setProblem("");
    from.setControl(id, allowed).then(load, (error: unknown) => {
      // That server ends the connection of this app with its own no, so there is no answer.
      if (!(id === mine && server.key !== "" && error instanceof TypeError)) setProblem(words(error));
      load();
    });
  };
  return (
    <section data-testid="server-apps">
      <h2>Apps that can use it</h2>
      {others.length > 0 && (
        <ul className="settings-rows">
          {others.map((machine) => (
            <li key={machine.id} className="setting" data-testid="app-switch" data-name={machine.name}>
              <span className="setting-icon"><Icon name="monitor" /></span>
              <div><p>The app on {nameOf(machine)}</p><p className="setting-about code-order">{aboutOf(machine)}</p></div>
              <input
                type="checkbox" role="switch" className="switch" aria-label={`The app on ${nameOf(machine)} can use ${serverName(server)}`} checked={machine.control} disabled={!ready}
                onChange={() => (!machine.control || (machine.id === mine && server.key !== "") ? setSure(machine) : change(machine.id, false))}
              />
            </li>
          ))}
        </ul>
      )}
      {sure && !sure.control && (
        <Dialog name="let-in" title={`Let the app on ${nameOf(sure)} use ${serverName(server)}?`} about={`It can then do everything on ${serverName(server)}`} close={() => setSure(undefined)}>
          <ul className="facts">
            <li><Icon name="key" /><span>Its key begins with <b className="code-order">{keyWords(sure.id)}</b>. Any of your computers can change a name, so compare this with the page of that server in its own app.</span></li>
            <li className="warn"><Icon name="alert" /><span>It can start agents, open terminals, answer requests and change variables. Agents on that computer could use this, too.</span></li>
          </ul>
          <div className="dialog-actions">
            <button type="button" className="secondary" data-testid="let-in-sure" onClick={() => change(sure.id, true)}>Let it in</button>
            <button type="button" className="primary" onClick={() => setSure(undefined)}>Don't</button>
          </div>
        </Dialog>
      )}
      {sure?.control && (
        <Dialog name="lock-out" title={`Stop using ${serverName(server)} from here?`} about="Only the app there can turn this on again" close={() => setSure(undefined)}>
          <p>It counts at once and ends this connection, so this app can't hear whether {serverName(server)} could save it. To be sure, look at the same switch there.</p>
          <div className="dialog-actions">
            <button type="button" className="secondary error" data-testid="lock-out-sure" onClick={() => change(sure.id, false)}>Turn off</button>
            <button type="button" className="primary" onClick={() => setSure(undefined)}>Keep it</button>
          </div>
        </Dialog>
      )}
      {(problem || unread) && <p className="form-note error" role="alert">{problem || unread}</p>}
      <p className="settings-note">{others.length === 0 && shared ? "There is no other computer yet. " : ""}An app that is on can do everything here: start agents, open terminals, answer requests and change variables. Agents on that computer could use this, too.</p>
    </section>
  );
}

function Leave() {
  const [asked, setAsked] = useState(false);
  const alone = (client.shared()?.machines.length ?? 1) < 2;
  if (alone) return null;
  return (
    <section>
      <h2>Leave the group</h2>
      <div className="server-box">
        <p>This computer is then alone. Your other computers keep the shared settings, and so does this one.</p>
        <button type="button" className="secondary error" data-testid="group-leave" onClick={() => setAsked(true)}>Leave</button>
      </div>
      {asked && <LeaveQuestion close={() => setAsked(false)} />}
    </section>
  );
}

/** "DATABASE_URL, STRIPE_KEY and 2 more". */
const someOf = (names: string[]) => (names.length > 6 ? `${names.slice(0, 5).join(", ")} and ${names.length - 5} more` : list(names));

/** Says what is only on that computer before it goes away here. */
function RemoveServer({ server, servers, close }: { server: Server; servers: Server[]; close: () => void }) {
  const { all, shared } = useAllVariables(servers);
  const there = [...new Set(all.filter(({ kind, on, sealedFor }) => kind === "secret" && [...on, ...sealedFor].some((one) => one.server.key === server.key)).map((one) => one.name))];
  const known = new Set(all.map(({ id }) => id));
  const unnamed = (shared?.variables ?? []).filter(({ id, machine }) => machine === server.id && !known.has(id)).length;
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const name = serverName(server);
  const keep = useRef<HTMLButtonElement>(null);
  useEffect(() => keep.current!.focus(), []);
  const remove = () => {
    setBusy(true);
    client.home.removeMachine(server.id!).then(() => {
      close();
      openServers(isClient(server) ? "shared" : "all");
    }, (error: unknown) => {
      setBusy(false);
      setProblem(words(error));
    });
  };
  return (
    <Dialog name="remove-server" title={`Remove ${name}?`} about="From all your computers, not only from this one" close={close}>
      <ul className="facts">
        {isClient(server) ? <li><Icon name="laptop" /><span>Nothing is deleted on {name}. It can't use your other computers any more.</span></li> : (
          <>
            <li><Icon name="server" /><span>Nothing is deleted on {name}. ADE's server goes on there, alone, and so do its agents.</span></li>
            <li className="warn"><Icon name="alert" /><span>Its sessions and chats, and code that was not pushed, are only there. This app forgets what it saved of them.</span></li>
          </>
        )}
        <li><Icon name="key" /><span>Its key begins with <b className="code-order" data-testid="remove-server-key">{keyWords(server.id!)}</b>. Two computers can have the same name.</span></li>
        <li className="warn"><Icon name="alert" /><span>It can't come back with the same key. To add it again, it needs a new invitation.</span></li>
        {there.length + unnamed > 0 && <li className="warn" data-testid="remove-server-variables"><Icon name="lock" /><span>{there.length > 0 ? `It still knows ${someOf(there)}${unnamed > 0 ? `, and ${unnamed} more without a name here` : ""}` : `It still knows ${unnamed === 1 ? "1 variable" : `${unnamed} variables`}`}. Afterwards, the page Environment shows what to replace.</span></li>}
      </ul>
      <p className="dialog-error" role="alert">{problem}</p>
      <div className="dialog-actions">
        <button type="button" className="secondary error" data-testid="remove-server-sure" disabled={busy} onClick={remove}>{busy ? "Removing" : "Remove"}</button>
        <button ref={keep} type="button" className="primary" onClick={close}>Keep it</button>
      </div>
    </Dialog>
  );
}
