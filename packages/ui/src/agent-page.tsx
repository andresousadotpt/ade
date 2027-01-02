import type { Row } from "@ade/client";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { useConnected } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { currentLook, pageDocument } from "./page-frame.ts";
import { getLarger, isLarge, isWanted, knownPage, loadPage, showLarger, subscribeLarger, wantPage, type Larger } from "./shown-pages.ts";

export type PageRow = Extract<Row, { type: "page" }>;

/** A page that the agent shows. The server says how high it is, so nothing moves when it is there. docs/pages.md is the contract. */
export function AgentPage({ sessionId, row }: { sessionId: string; row: PageRow }) {
  const title = showHidden(row.title).text;
  return (
    <section className="agent-page" data-testid="agent-page" data-value={title} aria-label={`Page of the agent: ${title}`}>
      <header>
        <Icon name="page" />
        <h3 className="cut" title={title}>{title}</h3>
        <span className="from-agent">Page of the agent</span>
        <button type="button" data-testid="agent-page-larger" onClick={() => showLarger({ sessionId, rowId: row.id, title })} aria-label="Open larger"><Icon name="larger" size={14} /><span>Open larger</span></button>
      </header>
      <div style={{ height: row.height }}><Frame sessionId={sessionId} rowId={row.id} title={title} /></div>
    </section>
  );
}

/** The frame has no right at all. What is in it comes from the agent. */
function Frame({ sessionId, rowId, title }: Larger) {
  const [page, setPage] = useState(() => knownPage(sessionId, rowId));
  const [failed, setFailed] = useState(false);
  const [tries, setTries] = useState(0);
  const [wanted, setWanted] = useState(() => isWanted(sessionId, rowId));
  const connected = useConnected(sessionId);
  const frame = useRef<HTMLIFrameElement>(null);
  useEffect(() => {
    if (page !== undefined || !connected) return;
    let here = true;
    setFailed(false);
    loadPage(sessionId, rowId).then((found) => here && setPage(found), () => here && setFailed(true));
    return () => void (here = false);
  }, [page, sessionId, rowId, connected, tries]);
  // After a click in it, the keys go to the page, so that its text can be copied. They come back when the pointer leaves it:
  // while it is over the frame, nothing here hears of it.
  useEffect(() => {
    const moved = () => {
      if (frame.current && document.activeElement === frame.current) frame.current.blur();
    };
    addEventListener("pointermove", moved, { passive: true });
    return () => removeEventListener("pointermove", moved);
  }, []);
  const isReady = page && (!isLarge(page) || wanted);
  const whole = useMemo(() => (isReady ? pageDocument(page.body, currentLook()) : undefined), [page, isReady]);
  if (page === undefined) return failed ? <p>The page could not be loaded. <button type="button" className="text-button" data-testid="agent-page-again" onClick={() => setTries(tries + 1)}>Try again</button></p> : null;
  if (page && whole === undefined) return <p>This page has {page.parts.toLocaleString("en")} parts, and can take long to draw. <button type="button" className="text-button" data-testid="agent-page-want" onClick={() => { wantPage(sessionId, rowId); setWanted(true); }}>Show it</button></p>;
  if (whole === undefined) return <p>ADE doesn't show this page, because it has parts that a page can't have, or too many</p>;
  return <iframe ref={frame} title={title} data-testid="agent-page-frame" sandbox="" srcDoc={whole} />;
}

/** The same page in the whole window, as long as its session is the open one. */
export function LargerPage({ sessionId }: { sessionId: string | undefined }) {
  const shown = useSyncExternalStore(subscribeLarger, getLarger);
  useEffect(() => () => showLarger(undefined), [sessionId]);
  return shown && shown.sessionId === sessionId ? <LargerDialog key={`${shown.sessionId}:${shown.rowId}`} {...shown} /> : null;
}

function LargerDialog(shown: Larger) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const element = dialog.current!;
    const before = document.activeElement;
    element.showModal();
    element.focus();
    return () => {
      element.close();
      if (before instanceof HTMLElement && before.isConnected) before.focus({ preventScroll: true });
    };
  }, []);
  const close = () => showLarger(undefined);
  return createPortal(
    <dialog ref={dialog} className="viewer" data-testid="agent-page-viewer" aria-label={shown.title} tabIndex={-1} onCancel={(event) => { event.preventDefault(); close(); }} onClose={close}>
      <header>
        <h2>{shown.title}</h2>
        <p>Page of the agent</p>
        <button type="button" data-testid="agent-page-close" aria-label="Close" onClick={close}><Icon name="close" /></button>
      </header>
      <div className="agent-page-whole"><Frame {...shown} /></div>
    </dialog>,
    document.body,
  );
}
