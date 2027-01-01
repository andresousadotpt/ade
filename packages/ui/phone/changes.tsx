import type { Session } from "@ade/client";
import { useEffect, useRef, useState } from "react";
import { Dialog } from "../src/dialog.tsx";
import { Line, summary } from "../src/diff-line.tsx";
import type { DiffDoc } from "../src/diff-lines.ts";
import { showHidden } from "../src/hidden-characters.ts";
import { Icon } from "../src/icons.tsx";
import { changedFiles } from "../src/kept.ts";
import { useDiff } from "../src/use-diff.ts";
import { goBack } from "./app.ts";

/** So many lines are one box, and the browser draws only the boxes that can be seen. */
const BOX = 60;

const shown = (text: string) => showHidden(text).text;
const nameOf = (path: string) => shown(path.slice(path.lastIndexOf("/") + 1));
const folderOf = (path: string) => shown(path.slice(0, Math.max(0, path.lastIndexOf("/"))));

/** What a session changed, one file at a time and with wrapped lines. */
export function ChangesScreen({ session }: { session: Session }) {
  const { state, again } = useDiff(session.id, session);
  const doc = typeof state === "object" ? state.doc : undefined;
  const [path, setPath] = useState(() => changedFiles.get(session.id));
  const [choosing, setChoosing] = useState(false);
  const files = doc?.files ?? [];
  const at = Math.max(0, files.findIndex((file) => file.path === path));
  const file = files[at];
  const open = (index: number) => {
    changedFiles.set(session.id, files[index]!.path);
    setPath(files[index]!.path);
    setChoosing(false);
  };
  return (
    <section className="over changes" data-testid="changes" aria-label="Changes">
      <header>
        <button type="button" className="icon" aria-label="Back to the chat" data-testid="changes-back" autoFocus onClick={goBack}><Icon name="back" size={20} /></button>
        <div>
          <h1 className="code-order">{file ? nameOf(file.path) : "Changes"}</h1>
          <p>{file ? [folderOf(file.path), summary(file)].filter(Boolean).join(", ") : shown(session.title)}</p>
        </div>
      </header>
      {file ? <FileLines key={file.path} doc={doc!} at={at} />
        : doc ? <p className="empty">There are no changes.</p>
        : state === "no-git" ? <p className="empty">This folder doesn't use Git, so ADE can't show its changes.</p>
        : state === "failed" ? <p className="empty">The changes could not be loaded. <button type="button" className="quiet-button" onClick={again}>Try again</button></p>
        : <p className="empty">Loading</p>}
      {file && (
        <footer>
          <button type="button" className="quiet-button" data-testid="file-previous" disabled={at === 0} onClick={() => open(at - 1)}>Previous</button>
          <button type="button" className="quiet-button with-icon" data-testid="file-list" aria-haspopup="dialog" onClick={() => setChoosing(true)}>File {at + 1} of {files.length}<Icon name="above" size={16} /></button>
          <button type="button" className="quiet-button" data-testid="file-next" disabled={at === files.length - 1} onClick={() => open(at + 1)}>Next</button>
        </footer>
      )}
      {choosing && (
        <Dialog name="files" title="Changed files" about={`Since this session started, in ${shown(session.project)}`} close={() => setChoosing(false)}>
          <div className="picks">
            {files.map((one, index) => (
              <button key={one.path} type="button" data-testid="file-choice" aria-current={index === at || undefined} onClick={() => open(index)}>
                <span className="code-order">{nameOf(one.path)}<small>{folderOf(one.path)}</small></span>
                <span className="counts">{summary(one)}</span>
              </button>
            ))}
          </div>
        </Dialog>
      )}
    </section>
  );
}

function FileLines({ doc, at }: { doc: DiffDoc; at: number }) {
  const scroller = useRef<HTMLDivElement>(null);
  useEffect(() => scroller.current!.focus({ preventScroll: true }), []);
  // The name takes two lines, and is in the header here.
  const lines = doc.lines.slice(doc.files[at]!.line + 2, doc.files[at + 1]?.line);
  const boxes = [];
  for (let start = 0; start < lines.length; start += BOX) {
    const some = lines.slice(start, start + BOX);
    boxes.push(<div key={start} style={{ "--lines": some.length } as React.CSSProperties}>{some.map((line, i) => <Line key={i} line={line} file={undefined} />)}</div>);
  }
  return <div ref={scroller} className="wrapped" data-testid="file-lines" tabIndex={0} role="group" aria-label="Changed lines" style={{ "--digits": doc.digits } as React.CSSProperties}>{boxes}</div>;
}
