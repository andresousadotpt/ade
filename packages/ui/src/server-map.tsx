import type { Server, Session } from "@ade/client";
import { serverOf } from "@ade/client";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type CSSProperties, type PointerEvent, type ReactNode } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { openAdd, openServers } from "./app.ts";
import { client } from "./core.ts";
import { Icon } from "./icons.tsx";
import { LinkPanel, NewLink } from "./link-panel.tsx";
import { shown } from "./page.tsx";
import { APP, appMiddle, CARD, countLinks, linkArcs, linkKey, linkWords, mapHeight, middle, projectWords, rowAt, wayArc, type MapLink } from "./server-links.ts";
import { seenWords, serverName, STATES, usedAddress, viaTailscale } from "./server-words.ts";
import { plain } from "./session-list.ts";
import { useLinks } from "./use-links.ts";
import "./map.css";

// What agents of one server may do on another one, from the mockup 18: as a map, and as a list.

const VIEW = "ade:links-view";
const ZOOMS = [0.5, 0.67, 0.8, 1, 1.25, 1.5];
const KINDS = { ready: "ready", connecting: "off", reconnecting: "lost", refused: "lost", offline: "off" } as const;
type New = { from: string | undefined; to: string | undefined };
type Look = { ms: number };

export function MapPage({ servers, sessions, looks: waits, open, now }: { servers: Server[]; sessions: Session[]; looks: ReadonlyMap<string, Look>; /** The link in the panel. */ open: string | undefined; now: number }) {
  const { links, looks, loaded, reload } = useLinks(servers);
  const [adding, setAdding] = useState<New>();
  const [asList, setAsList] = useState(() => localStorage.getItem(VIEW) === "list");
  const [find, setFind] = useState("");
  const byId = new Map(servers.map((server) => [server.id, server]));
  const link = open === undefined ? undefined : links.find((one) => linkKey(one) === open);
  const show = (as: "map" | "list") => {
    localStorage.setItem(VIEW, as);
    setAsList(as === "list");
  };
  const close = () => {
    setAdding(undefined);
    openServers("map");
  };
  const pick = (one: Pick<MapLink, "from" | "to">) => {
    setAdding(undefined);
    openServers({ link: linkKey(one) });
  };
  const add = (from?: string, to?: string) => {
    if (from !== undefined && to !== undefined && links.some((one) => one.from === from && one.to === to)) return pick({ from, to });
    openServers("map");
    setAdding({ from, to });
  };
  // A link that is gone has no panel, and one that just came in stands in for the form that made it.
  const panel: ReactNode = adding ? <NewLink key={`${adding.from} ${adding.to}`} servers={servers} links={links} looks={looks} first={adding} close={close} done={(made) => void reload().then(() => pick(made))} pick={pick} />
    : link ? <LinkPanel key={open} link={link} from={byId.get(link.from)!} to={byId.get(link.to)!} servers={servers} look={looks.get(link.to)} now={now} close={close} reload={reload} />
    : undefined;
  return (
    <section className="map-page" data-testid="map-page" aria-label="Server map">
      <div className="map-main">
        <header className="panel-header">
          <h1>Server map</h1>
          <span className="map-gap" />
          <div className="segments" role="group" aria-label="Show as">
            {(["map", "list"] as const).map((as) => <label key={as}><input type="radio" name="links-view" value={as} data-testid={`links-${as}`} checked={asList === (as === "list")} onChange={() => show(as)} />{as === "map" ? "Map" : "List"}</label>)}
          </div>
          <button type="button" className="primary with-icon" data-testid="link-add" disabled={servers.length < 2} onClick={() => add()}><Icon name="plus" />Add link</button>
        </header>
        {asList ? <LinkList links={links} byId={byId} open={open} loaded={loaded} pick={pick} alone={servers.length < 2} />
          : <MapView servers={servers} sessions={sessions} links={links} waits={waits} find={find} setFind={setFind} open={open} now={now} pick={pick} add={add} />}
      </div>
      {panel}
    </section>
  );
}

const sentence = (link: MapLink, byId: ReadonlyMap<string | undefined, Server>) => `${serverName(byId.get(link.from))} to ${serverName(byId.get(link.to))}`;

function LinkList({ links, byId, open, loaded, alone, pick }: { links: MapLink[]; byId: ReadonlyMap<string | undefined, Server>; open: string | undefined; loaded: boolean; alone: boolean; pick: (link: MapLink) => void }) {
  return (
    <div className="map-list">
      {links.length > 0 && (
        <ul className="settings-rows" data-testid="link-list">
          {links.map((link) => (
            <li key={linkKey(link)} className="setting" data-testid="link-row" data-link={sentence(link, byId)}>
              <span className="setting-icon"><Icon name="link" /></span>
              <div><p>{sentence(link, byId)}</p><p className="setting-about">{link.access.level === "none" ? "Nothing is allowed yet" : `${linkWords(link)}. ${projectWords(link.access)}`}</p></div>
              {link.wants && <span className="status needs_you"><span>Waits for a yes</span></span>}
              <button type="button" className="secondary" aria-current={open === linkKey(link) || undefined} aria-label={`Change ${sentence(link, byId)}`} onClick={() => pick(link)}>Change</button>
            </li>
          ))}
        </ul>
      )}
      {links.length === 0 && loaded && <p className="settings-note">{alone ? "A link needs two servers. Add another one first." : "There are no links. Agents on one server can't use another one."}</p>}
    </div>
  );
}

type MapProps = { servers: Server[]; sessions: Session[]; links: MapLink[]; waits: ReadonlyMap<string, Look>; find: string; setFind: (text: string) => void; open: string | undefined; now: number; pick: (link: MapLink) => void; add: (from?: string, to?: string) => void };

function MapView({ servers, sessions, links, waits, find, setFind, open, now, pick, add }: MapProps) {
  const view = useRef<HTMLDivElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const [scale, setScale] = useState(1);
  const [drag, setDrag] = useState<{ from: number; x: number; y: number; over: number | undefined }>();
  /** The click that ends a drag is none. */
  const dragged = useRef(false);
  const rows = new Map(servers.map(({ id }, row) => [id, row]));
  const { arcs, width } = linkArcs(links.map(({ from, to }) => ({ from: rows.get(from)!, to: rows.get(to)! })));
  const size = { width, height: mapHeight(servers.length) };
  const wanted = plain(find.trim());
  const isFound = (server: Server) => wanted === "" || plain(serverName(server)).includes(wanted);
  const found = servers.filter(isFound).length;
  const fit = () => {
    const { clientWidth, clientHeight } = view.current!;
    setScale(Math.max(0.5, Math.min(1, (clientWidth - 8) / size.width, (clientHeight - 8) / size.height)));
  };
  useLayoutEffect(fit, [servers.length]);
  useEffect(() => {
    if (!drag) return;
    const stop = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      setDrag(undefined);
    };
    window.addEventListener("keydown", stop, true);
    return () => window.removeEventListener("keydown", stop, true);
  }, [drag !== undefined]);
  const at = (event: PointerEvent) => {
    const { left, top } = stage.current!.getBoundingClientRect();
    return { x: (event.clientX - left) / scale, y: (event.clientY - top) / scale };
  };
  const began = useRef<{ x: number; y: number }>(undefined);
  const handlers = (row: number) => ({
    onPointerDown: (event: PointerEvent<HTMLButtonElement>) => {
      if (event.button !== 0 || servers.length < 2) return;
      dragged.current = false;
      began.current = at(event);
      event.currentTarget.setPointerCapture(event.pointerId);
    },
    onPointerMove: (event: PointerEvent) => {
      const from = began.current;
      if (!from) return;
      const to = at(event);
      if (!dragged.current && Math.hypot(to.x - from.x, to.y - from.y) < 6) return;
      dragged.current = true;
      const over = rowAt(to, servers.length);
      setDrag({ from: row, ...to, over: over === row ? undefined : over });
    },
    onPointerUp: (event: PointerEvent) => {
      const over = began.current && dragged.current ? rowAt(at(event), servers.length) : undefined;
      began.current = undefined;
      setDrag(undefined);
      if (drag && over !== undefined && over !== row) add(servers[row]!.id, servers[over]!.id);
    },
    onPointerCancel: () => {
      began.current = undefined;
      setDrag(undefined);
    },
    onClick: () => {
      if (!dragged.current) add(servers[row]!.id);
      dragged.current = false;
    },
  });
  const step = (by: 1 | -1) => setScale(by > 0 ? (ZOOMS.find((zoom) => zoom > scale + 0.01) ?? scale) : (ZOOMS.findLast((zoom) => zoom < scale - 0.01) ?? scale));
  const appAt = appMiddle(servers.length);
  const byId = new Map(servers.map((server) => [server.id, server]));
  return (
    <>
      <div className="map-view" ref={view}>
        <label className="map-find"><Icon name="search" /><input type="text" data-testid="map-find" placeholder="Find a server" aria-label="Find a server" autoComplete="off" spellCheck={false} value={find} onChange={(event) => setFind(event.target.value)} onKeyDown={(event) => { if (event.key === "Escape" && find !== "") { event.preventDefault(); setFind(""); } }} /></label>
        {wanted !== "" && found === 0 && <p className="map-none" role="status">No server has this name</p>}
        <div className="map-stage" style={{ width: size.width * scale, height: size.height * scale }}>
          <div ref={stage} className="map-zoom" data-testid="map-stage" style={{ ...size, transform: `scale(${scale})` }}>
            <svg width={size.width} height={size.height} aria-hidden>
              <defs><marker id="map-arrow" viewBox="0 0 12 12" refX="10" refY="6" markerWidth="12" markerHeight="12" markerUnits="userSpaceOnUse" orient="auto"><path d="M3 1l7 5-7 5" /></marker></defs>
              {servers.map((server, row) => <path key={`way ${server.key}`} className={`map-way ${KINDS[server.state]}`} data-dim={!isFound(server) || undefined} d={wayArc(row, servers.length).path} />)}
              {links.map((link, i) => <path key={linkKey(link)} className="map-link" data-open={open === linkKey(link) || undefined} data-waits={link.access.level === "none" || undefined} data-dim={(!isFound(byId.get(link.from)!) && !isFound(byId.get(link.to)!)) || undefined} d={arcs[i]!.path} markerEnd="url(#map-arrow)" />)}
              {drag && <path className="map-link" data-open d={`M${CARD.x + CARD.width} ${middle(drag.from)}L${drag.x} ${drag.y}`} markerEnd="url(#map-arrow)" />}
            </svg>
            <div className="map-app" style={{ left: APP.x, top: appAt - APP.height / 2, width: APP.width, height: APP.height }}><Icon name="sessions" />This app</div>
            {servers.map((server, row) => {
              const { label } = wayArc(row, servers.length);
              const ms = waits.get(server.key)?.ms;
              return <span key={`state ${server.key}`} className={`map-label way ${KINDS[server.state]}`} data-dim={!isFound(server) || undefined} style={{ left: label.x, top: label.y }}>{server.state !== "ready" ? STATES[server.state].words : server.key === "" ? "On this computer" : ms === undefined ? "Connected" : `${viaTailscale(usedAddress(server)) ? "Tailscale, " : ""}${Math.max(1, Math.round(ms))} ms`}</span>;
            })}
            <ul className="map-cards" aria-label="Servers">
              {servers.map((server, row) => (
                <ServerCard key={server.key} server={server} row={row} sessions={sessions} out={links.filter(({ from, access }) => from === server.id && access.level !== "none").length} dim={!isFound(server)} over={drag?.over === row} now={now}>
                  <button type="button" className="map-plus" data-testid="map-plus" data-name={server.name} disabled={servers.length < 2} aria-label={`Add a link from ${serverName(server)}`} title={`Let agents on ${serverName(server)} use another server`} {...handlers(row)}><Icon name="plus" size={14} /></button>
                </ServerCard>
              ))}
            </ul>
            {links.map((link, i) => (
              <button
                key={linkKey(link)} type="button" className="map-label link" data-testid="map-link" data-link={sentence(link, byId)} aria-current={open === linkKey(link) || undefined} data-waits={link.wants !== undefined || undefined}
                data-dim={(!isFound(byId.get(link.from)!) && !isFound(byId.get(link.to)!)) || undefined} style={{ left: arcs[i]!.label.x, top: arcs[i]!.label.y }} aria-label={`${sentence(link, byId)}: ${linkWords(link)}`} onClick={() => pick(link)}
              >
                {link.wants && link.access.level !== "none" && <Icon name="alert" size={12} />}{linkWords(link)}
              </button>
            ))}
          </div>
        </div>
      </div>
      <footer className="map-foot">
        <ul aria-label="What the lines mean"><li className="ready">Connected</li><li className="lost">Reconnecting</li><li className="link">{servers.length < 2 ? "Link. It needs a second server" : "Link. Drag from + to add one"}</li></ul>
        {servers.length < 2 && <button type="button" className="secondary" onClick={() => openAdd("choose")}>Add server</button>}
        <div role="group" aria-label="Size">
          <button type="button" className="icon-button" aria-label="Smaller" data-testid="map-smaller" disabled={scale <= ZOOMS[0]! + 0.01} onClick={() => step(-1)}><Icon name="minus" size={14} /></button>
          <button type="button" className="quiet-button" aria-label="Real size" data-testid="map-scale" onClick={() => setScale(1)}>{Math.round(scale * 100)}%</button>
          <button type="button" className="icon-button" aria-label="Larger" data-testid="map-larger" disabled={scale >= ZOOMS.at(-1)! - 0.01} onClick={() => step(1)}><Icon name="plus" size={14} /></button>
          <button type="button" className="quiet-button" data-testid="map-fit" onClick={fit}>Fit</button>
        </div>
      </footer>
    </>
  );
}

function ServerCard({ server, row, sessions, out, dim, over, now, children }: { server: Server; row: number; sessions: Session[]; out: number; dim: boolean; over: boolean; now: number; children: ReactNode }) {
  const agents = useSyncExternalStore(client.subscribeAgents, () => client.server(server.key)?.agents());
  const count = sessions.filter(({ id, settled }) => !settled && serverOf(id) === server.key).length;
  const about = server.state === "offline" ? seenWords(server.lastSeen, now) : `${count === 0 ? "No sessions" : count === 1 ? "1 session" : `${count} sessions`}, ${out === 0 ? "no links out" : `${countLinks(out)} out`}`;
  return (
    <li className="map-card" data-testid="map-card" data-name={server.name} data-state={server.state} data-dim={dim || undefined} data-over={over || undefined} style={{ left: CARD.x, top: CARD.top + row * CARD.pitch, width: CARD.width, height: CARD.height }}>
      <button type="button" className="map-server" style={{ "--agents": Math.min(3, agents?.length ?? 0) } as CSSProperties} onClick={() => openServers({ server: server.key })}>
        <span className="map-icon"><Icon name={server.key === "" ? "laptop" : "server"} /><i className={KINDS[server.state]} aria-hidden /></span>
        <span className="map-name">{serverName(server)}<small>{about}</small></span>
      </button>
      <span className="map-agents">{agents?.slice(0, 3).map(({ id, name, icon }) => <AgentIcon key={id} name={shown(name)} icon={icon} />)}</span>
      {children}
    </li>
  );
}
