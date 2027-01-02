import { serverOf, type Processes } from "@ade/client";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type FormEvent, type KeyboardEvent } from "react";
import { getScreen, subscribeScreen } from "./app.ts";
import { useConnected, useServer } from "./core.ts";
import { placesIn } from "./beside.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { OpenPage } from "./open-page.tsx";
import { readPageAddress, shortAddress } from "./page-address.ts";
import { places } from "./page-places.ts";
import { serverName } from "./server-words.ts";
import { whereText } from "./tool-words.ts";
import { useClickGuard } from "./use-click-guard.ts";
import { useProcesses } from "./use-processes.ts";

/** What Electron adds to the element. */
type View = HTMLElement & { reload: () => void };
type Gone = Event & { errorCode: number; isMainFrame: boolean; validatedURL: string };
type Went = Event & { url: string; isMainFrame?: boolean };
/** The page went somewhere else before this one was there, or the app itself said no. */
const NO_FAULT = [-3, -20];

/** `about:blank` and the like are no place. The app brings the page back from there. */
const isHere = (address: string) => "here" in (readPageAddress(address) ?? {});

/** A page that runs on the server of the session. From the mockup 12. */
export default function Browser({ sessionId }: { sessionId: string }) {
  // A link in the chat begins again, also when it leads to the same page.
  const turn = useSyncExternalStore(subscribeScreen, () => getScreen().pageTurn);
  return <Page key={turn} sessionId={sessionId} />;
}

function Page({ sessionId }: { sessionId: string }) {
  const server = useServer(sessionId);
  const connected = useConnected(sessionId);
  const where = server ? whereText(server) : "the server";
  const own = serverOf(sessionId) === "";
  const [asked, setAsked] = useState(() => ({ address: places.get(sessionId), turn: 0 }));
  /** Where the page is now. */
  const [at, setAt] = useState(asked.address);
  const [typed, setTyped] = useState<string>();
  const [state, setState] = useState<"loads" | "here" | "failed">("loads");
  const [outside, setOutside] = useState<string>();
  const [wrong, setWrong] = useState(false);
  const [part, setPart] = useState<string>();
  const view = useRef<View>(null);
  const field = useRef<HTMLInputElement>(null);

  useLayoutEffect(() => { if (asked.address === undefined) field.current!.focus(); }, []);
  useEffect(() => {
    let on = true;
    window.ade!.pagePart(sessionId).then((part) => on && setPart(part), () => on && setState("failed"));
    return () => { on = false; };
  }, [sessionId]);
  useEffect(() => part === undefined ? undefined : window.ade!.onPageLeaves((from, address) => {
    if (from === part) setOutside(address);
  }), [part]);

  useEffect(() => {
    const page = view.current;
    if (!page) return;
    setState("loads");
    const went = ({ url, isMainFrame }: Went) => {
      if (isMainFrame === false || !isHere(url)) return;
      setAt(url);
      places.set(sessionId, url);
      setOutside(undefined);
    };
    const on: Record<string, (event: never) => void> = {
      "did-start-loading": () => setState("loads"),
      "did-stop-loading": () => setState((state) => (state === "failed" ? state : "here")),
      "did-navigate": went,
      "did-navigate-in-page": went,
      "did-fail-load": ({ errorCode, isMainFrame, validatedURL }: Gone) => {
        if (!isMainFrame || NO_FAULT.includes(errorCode) || (validatedURL && !isHere(validatedURL))) return;
        if (validatedURL) setAt(validatedURL);
        setState("failed");
      },
      "render-process-gone": () => setState("failed"),
    };
    for (const [name, listener] of Object.entries(on)) page.addEventListener(name, listener as EventListener);
    return () => {
      for (const [name, listener] of Object.entries(on)) page.removeEventListener(name, listener as EventListener);
    };
  }, [part, asked]);

  const open = (address: string) => {
    places.set(sessionId, address);
    setAt(address);
    setOutside(undefined);
    setAsked(({ turn }) => ({ address, turn: turn + 1 }));
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const address = readPageAddress(typed ?? at ?? "");
    setWrong(address === undefined);
    if (!address) return;
    if ("outside" in address) return setOutside(address.outside);
    setTyped(undefined);
    open(address.here);
    field.current!.blur();
  };
  const keyDown = (event: KeyboardEvent) => {
    if (event.key !== "Escape") return;
    setTyped(undefined);
    setWrong(false);
    field.current!.blur();
  };
  const again = () => (state === "failed" && at !== undefined ? open(at) : view.current?.reload());
  const shows = asked.address !== undefined;
  return (
    <section className="browser" data-testid="browser" aria-label="Browser">
      <form className="panel-header" onSubmit={submit}>
        <button type="button" className="icon-button" data-testid="page-again" aria-label="Load again" title="Load again" disabled={!shows || !connected} onClick={again}><Icon name={shows && state === "loads" ? "running" : "sync"} size={16} /></button>
        <input
          ref={field} data-testid="page-address" aria-label="Address" aria-invalid={wrong || undefined} placeholder="localhost:3000" spellCheck={false} autoComplete="off"
          value={typed ?? (at === undefined ? "" : shortAddress(at))} onChange={(event) => { setTyped(event.target.value); setWrong(false); }} onFocus={(event) => event.target.select()} onBlur={() => { setTyped(undefined); setWrong(false); }} onKeyDown={keyDown}
        />
        {own && shows && at !== undefined && <Outside address={at} />}
      </form>
      {wrong && <p className="page-note" role="alert" data-testid="page-wrong">This is no address. Write one such as 3000 or localhost:3000/orders.</p>}
      {outside !== undefined && <Leaves address={outside} server={where} close={() => setOutside(undefined)} />}
      {!shows && server && <Programs server={server} sessionId={sessionId} open={open} />}
      {shows && part !== undefined && <webview key={asked.turn} ref={view as never} className="page" data-testid="page" partition={part} src={asked.address} hidden={state === "failed"} />}
      {shows && state === "failed" && (
        <div className="page-gone" role="alert" data-testid="page-gone">
          <p>{connected ? `${shortAddress(at!)} did not answer. Look if the program still runs on ${where}.` : `${serverName(server)} can't be reached now.`}</p>
          <button type="button" className="secondary" disabled={!connected} onClick={again}>Try again</button>
        </div>
      )}
    </section>
  );
}

/** The same page in the user's own browser, which reaches only programs on this computer. */
function Outside({ address }: { address: string }) {
  const [failed, setFailed] = useState(false);
  const name = failed ? "The page could not be opened" : "Open in your browser";
  return <button type="button" className={failed ? "icon-button error" : "icon-button"} data-testid="page-outside" aria-label={name} title={name} onClick={() => void window.ade!.openPage(address).then((opened) => setFailed(!opened), () => setFailed(true))}><Icon name="outside" size={16} /></button>;
}

/** A page can ask for this at any moment, so a click that was meant for the page doesn't count here. */
function Leaves({ address, server, close }: { address: string; server: string; close: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const counts = useClickGuard(box, "button", address, true);
  const safe = URL.parse(address)?.protocol === "https:";
  return (
    <div ref={box} className="page-leaves" role="status" data-testid="page-leaves" onClickCapture={(event) => { if (!counts(event)) { event.preventDefault(); event.stopPropagation(); } }}>
      <p>This address is not on {server}, so it doesn't open here.</p>
      <code>{address}</code>
      <div>
        {safe && <OpenPage address={address} testId="page-leave">Open in your browser</OpenPage>}
        <button type="button" className="quiet-button" data-testid="page-stay" onClick={close}>Close</button>
      </div>
    </div>
  );
}

/** Where programs listen on the server of the session. */
function Programs({ server, sessionId, open }: { server: NonNullable<ReturnType<typeof useServer>>; sessionId: string; open: (address: string) => void }) {
  const { processes, problem } = useProcesses(server);
  const where = whereText(server);
  const { own, others } = placesIn(processes?.ports ?? [], sessionId);
  const groups = [{ name: "Programs of this session", ports: own }, { name: `Others on ${where}`, ports: others }].filter(({ ports }) => ports.length > 0);
  const line = ({ port, program }: Processes["ports"][number]) => (
    <li key={port}><button type="button" data-testid="page-port" onClick={() => open(`http://localhost:${port}/`)}><Icon name="web" size={16} /><span>localhost:{port}</span><small>{showHidden(program || "a program").text}</small></button></li>
  );
  return (
    <div className="page-places" data-testid="page-places">
      <p>{groups.length > 0 ? `Choose a program, or write an address of ${where}.` : problem || (processes ? `No program listens on ${where} now. When one starts, it is here.` : "")}</p>
      {groups.map(({ name, ports }) => <section key={name} aria-label={name}><h3>{name}</h3><ul>{ports.map(line)}</ul></section>)}
    </div>
  );
}
