import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { markPainted } from "./bench.ts";
import { entry, useSession } from "./core.ts";
import { Line, summary } from "./diff-line.tsx";
import { lineOf, placeAt, type DiffDoc, type FileSummary, type Place } from "./diff-lines.ts";
import { requestWords, shortRequestWords } from "./proposal-words.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { LINE, useVisible } from "./lines.ts";
import { shortPath } from "./links.ts";
import { useDiff } from "./use-diff.ts";

/** Where the reader was, by session. */
const places = new Map<string, Place>();

export default function Diff({ sessionId }: { sessionId: string }) {
  const session = useSession(sessionId);
  const { state, again } = useDiff(sessionId, session);
  const doc = typeof state === "object" ? state.doc : undefined;
  const count = (doc?.files.length ?? 0) + (session?.changes ? Math.max(0, session.changes.files - (doc?.files.length ?? 0)) : 0);
  return (
    <section className="diff" data-testid="diff" aria-label="Changes">
      <header className="panel-header">
        <h2>Changes</h2>
        {doc && doc.files.length > 0 && <p>{count} {count === 1 ? "file" : "files"}</p>}
        {session?.live && session.changes && entry.openRequest && <button type="button" className="secondary request-button with-icon" data-testid="request-button" title={requestWords(session)} onClick={() => entry.openRequest!({ sessionId })}><Icon name="branch" />{shortRequestWords(session)}</button>}
      </header>
      {doc && doc.files.length > 0 ? <Lines doc={doc} sessionId={sessionId} />
        : doc ? <p className="note">There are no changes.</p>
        : state === "no-git" ? <p className="note">This folder doesn't use Git, so ADE can't show its changes.</p>
        : state === "failed" ? <p className="note">The changes could not be loaded. <button type="button" className="quiet-button" onClick={again}>Try again</button></p>
        : <p className="note">Loading</p>}
      {doc && session && session.live && (
        <p className="diff-since">Since this session started, in <span className="code-order">{session.folder ? shortPath(session.folder) : showHidden(session.project).text}</span></p>
      )}
    </section>
  );
}

function Lines({ doc, sessionId }: { doc: DiffDoc; sessionId: string }) {
  const scroller = useRef<HTMLDivElement>(null);
  const range = useVisible(scroller, doc.lines.length, LINE, ({ scrollTop, scrollLeft }) => {
    const place = placeAt(doc, scrollTop / LINE, scrollLeft);
    if (place) places.set(sessionId, place);
  });
  useLayoutEffect(() => {
    const place = places.get(sessionId);
    if (place) scroller.current!.scrollTo({ top: lineOf(doc, place) * LINE, left: place.left });
  }, [doc]);
  useEffect(() => markPainted("ade:diff-painted"), [doc]);

  const files = new Map(doc.files.map((file) => [file.line, file]));
  const lines = [];
  for (let i = range.start; i < range.end; i++) lines.push(<Line key={i} line={doc.lines[i]!} file={files.get(i)} />);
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
