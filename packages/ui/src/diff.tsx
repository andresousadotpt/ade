import type { Changes } from "@ade/client";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import { markPainted, probe } from "./bench.ts";
import { useSession } from "./chat-header.tsx";
import { client } from "./core.ts";
import { LONGEST_LINE, lineOf, parseDiff, placeAt, type DiffDoc, type DiffLine, type FileSummary, type Place } from "./diff-lines.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { shortPath } from "./links.ts";
import { counts } from "./session-list.ts";

const LINE = 20;
/** Lines are drawn in steps, so that most scroll events change nothing. */
const STEP = 20;

/** Where the reader was, by session. */
const places = new Map<string, Place>();

type State = { rev: number | undefined; doc: DiffDoc } | "no-git" | "failed" | undefined;

async function load(sessionId: string): Promise<State> {
  const live = client.sessions().find((s) => s.id === sessionId)?.live === true;
  // A made-up session has no folder. The speed test gives it a made-up change.
  if (probe && !live) return { rev: undefined, doc: parseDiff(await client.diff()) };
  const changes: Changes = await client.changes(sessionId);
  return changes.git ? { rev: changes.rev, doc: parseDiff(changes.files, changes.more) } : "no-git";
}

export default function Diff({ sessionId }: { sessionId: string }) {
  const session = useSession(sessionId);
  const connected = useSyncExternalStore(client.subscribeConnected, client.isConnected);
  const [state, setState] = useState<State>();
  const [attempt, setAttempt] = useState(0);
  const rev = session?.changes?.rev;
  const shownRev = useRef<number>(undefined);
  useEffect(() => {
    if (shownRev.current !== undefined && shownRev.current === rev) return;
    let on = true;
    load(sessionId).then((next) => {
      if (!on) return;
      shownRev.current = typeof next === "object" ? next.rev : undefined;
      setState(next);
      // What is on screen stays when asking again fails.
    }, () => on && setState((old) => (typeof old === "object" ? old : "failed")));
    return () => void (on = false);
  }, [sessionId, rev, attempt, connected]);

  const doc = typeof state === "object" ? state.doc : undefined;
  const count = (doc?.files.length ?? 0) + (session?.changes ? Math.max(0, session.changes.files - (doc?.files.length ?? 0)) : 0);
  return (
    <section className="diff" data-testid="diff" aria-label="Changes">
      <header className="panel-header">
        <h2>Changes</h2>
        {doc && doc.files.length > 0 && <p>{count} {count === 1 ? "file" : "files"}</p>}
      </header>
      {doc && doc.files.length > 0 ? <Lines doc={doc} sessionId={sessionId} />
        : doc ? <p className="note">There are no changes.</p>
        : state === "no-git" ? <p className="note">This folder doesn't use Git, so ADE can't show its changes.</p>
        : state === "failed" ? <p className="note">The changes could not be loaded. <button type="button" className="quiet-button" onClick={() => { setState(undefined); setAttempt(attempt + 1); }}>Try again</button></p>
        : <p className="note">Loading</p>}
      {doc && session && session.live && (
        <p className="diff-since">Since this session started, in <span className="code-order">{session.folder ? shortPath(session.folder) : showHidden(session.project).text}</span></p>
      )}
    </section>
  );
}

function Lines({ doc, sessionId }: { doc: DiffDoc; sessionId: string }) {
  const scroller = useRef<HTMLDivElement>(null);
  const [range, setRange] = useState({ start: 0, end: 80 });
  useLayoutEffect(() => {
    const place = places.get(sessionId);
    if (place) scroller.current!.scrollTo({ top: lineOf(doc, place) * LINE, left: place.left });
  }, [doc]);
  useEffect(() => markPainted("ade:diff-painted"), [doc]);
  useEffect(() => {
    const element = scroller.current!;
    let moved = true;
    const look = () => {
      moved = true;
      client.requestFrame();
    };
    const scrolled = () => {
      const place = placeAt(doc, element.scrollTop / LINE, element.scrollLeft);
      if (place) places.set(sessionId, place);
      look();
    };
    // Drawn together with the rest of the frame.
    const stop = client.onFrame(() => {
      if (!moved) return;
      moved = false;
      element.style.setProperty("--wide", `${element.clientWidth}px`);
      const first = Math.floor(element.scrollTop / LINE / STEP) * STEP;
      const count = Math.ceil(element.clientHeight / LINE / STEP) * STEP;
      const start = Math.max(0, first - STEP);
      const end = Math.min(doc.lines.length, first + count + STEP * 2);
      setRange((old) => (old.start === start && old.end === end ? old : { start, end }));
    });
    const observer = new ResizeObserver(look);
    observer.observe(element);
    element.addEventListener("scroll", scrolled, { passive: true });
    return () => {
      stop();
      observer.disconnect();
      element.removeEventListener("scroll", scrolled);
    };
  }, [doc]);

  const files = new Map(doc.files.map((file) => [file.line, file]));
  const lines = [];
  for (let i = range.start; i < Math.min(range.end, doc.lines.length); i++) lines.push(<Line key={i} line={doc.lines[i]!} file={files.get(i)} />);
  return (
    <>
      <Files files={doc.files} scroller={scroller} />
      <div ref={scroller} className="lines" tabIndex={0} role="group" aria-label="Changed lines" style={{ "--digits": doc.digits } as React.CSSProperties}>
        <div style={{ height: doc.lines.length * LINE, minWidth: `calc(${doc.longest}ch + 90px)` }}>
          <div style={{ transform: `translateY(${range.start * LINE}px)` }}>{lines}</div>
        </div>
      </div>
    </>
  );
}

function Files({ files, scroller }: { files: FileSummary[]; scroller: RefObject<HTMLDivElement | null> }) {
  return (
    <ul className="files">
      {files.map((file) => {
        const cut = file.path.lastIndexOf("/") + 1;
        return (
          <li key={file.path}>
            <button type="button" title={showHidden(file.path).text} onClick={() => scroller.current!.scrollTo({ top: file.line * LINE })}>
              <Icon name="file" />
              {cut > 0 && <span className="folder code-order">{showHidden(file.path.slice(0, cut - 1)).text}</span>}
              <span className="path code-order">{showHidden(file.path.slice(cut)).text}</span>
              <span className="counts">{summary(file)}</span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

function summary({ status, binary, added, removed }: FileSummary): string {
  const word = status === "deleted" ? "Deleted" : status === "renamed" ? "Renamed" : binary ? "Not text" : "";
  return [word, counts({ added, removed })].filter(Boolean).join(" ");
}

const SIGN: Partial<Record<DiffLine["kind"], string>> = { add: "+", del: "-" };

function Line({ line, file }: { line: DiffLine; file: FileSummary | undefined }) {
  if (line.kind === "file") {
    return (
      <div className="line file">
        <div>
          <span className="cut code-order">{showHidden(line.text).text}</span>
          {file && file.added > 0 && <span className="added">+{file.added}</span>}
          {file && file.removed > 0 && <span className="removed">-{file.removed}</span>}
        </div>
      </div>
    );
  }
  if (line.kind === "space") return <div className="line" />;
  if (line.kind === "hunk" || line.kind === "note") return <div className={`line ${line.kind}`}>{line.kind === "hunk" ? "⋯ " : ""}{showHidden(line.text).text}</div>;
  return (
    <div className={`line ${line.kind}`}>
      <span className="number">{line.after ?? line.before}</span>
      <span className="sign">{SIGN[line.kind]}</span>
      <span className="code-order">{codeText(line)}</span>
    </div>
  );
}

function codeText({ kind, text }: DiffLine): string {
  const cut = text.length > LONGEST_LINE ? `${text.slice(0, LONGEST_LINE)} … ${text.length - LONGEST_LINE} more characters` : text;
  // The end of a Windows line is news only where a line changed.
  return showHidden(cut.endsWith("\r") ? `${cut.slice(0, -1)}${kind === "same" ? "" : "␍"}` : cut).text;
}
