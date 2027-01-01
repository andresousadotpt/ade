import { useEffect, useRef, useState } from "react";
import { client } from "./core.ts";
import { markPainted } from "./bench.ts";
import { parseDiff, type DiffDoc, type DiffLine } from "./diff-lines.ts";

const LINE = 20;
/** Lines are drawn in steps, so that most scroll events change nothing. */
const STEP = 20;

export default function Diff() {
  const [doc, setDoc] = useState<DiffDoc>();
  const [error, setError] = useState(false);
  useEffect(() => {
    let on = true;
    client.diff().then((files) => on && setDoc(parseDiff(files)), () => on && setError(true));
    return () => void (on = false);
  }, []);
  return (
    <section className="diff" data-testid="diff" aria-label="Changes">
      {doc ? <Lines doc={doc} /> : <p className="note">{error ? "The changes could not be loaded." : "Loading"}</p>}
    </section>
  );
}

function Lines({ doc }: { doc: DiffDoc }) {
  const scroller = useRef<HTMLDivElement>(null);
  const [range, setRange] = useState({ start: 0, end: 80 });
  useEffect(() => markPainted("ade:diff-painted"), [doc]);
  useEffect(() => {
    const element = scroller.current!;
    let moved = true;
    const look = () => {
      moved = true;
      client.requestFrame();
    };
    // Drawn together with the rest of the frame.
    const stop = client.onFrame(() => {
      if (!moved) return;
      moved = false;
      const first = Math.floor(element.scrollTop / LINE / STEP) * STEP;
      const count = Math.ceil(element.clientHeight / LINE / STEP) * STEP;
      const start = Math.max(0, first - STEP);
      const end = Math.min(doc.lines.length, first + count + STEP * 2);
      setRange((old) => (old.start === start && old.end === end ? old : { start, end }));
    });
    const observer = new ResizeObserver(look);
    observer.observe(element);
    element.addEventListener("scroll", look, { passive: true });
    return () => {
      stop();
      observer.disconnect();
      element.removeEventListener("scroll", look);
    };
  }, [doc]);

  const lines = [];
  for (let i = range.start; i < Math.min(range.end, doc.lines.length); i++) lines.push(<Line key={i} line={doc.lines[i]!} />);
  return (
    <>
      <header className="panel-header">Changes <span>{doc.files.length} files</span></header>
      <ul className="files">
        {doc.files.map((file) => (
          <li key={file.path}>
            <button type="button" onClick={() => scroller.current!.scrollTo({ top: file.line * LINE })}>
              <span className="path">{file.path}</span>
              <span className="added">+{file.added}</span> <span className="removed">-{file.removed}</span>
            </button>
          </li>
        ))}
      </ul>
      <div ref={scroller} className="lines" tabIndex={0}>
        <div style={{ height: doc.lines.length * LINE, minWidth: `calc(${doc.longest}ch + 130px)` }}>
          <div style={{ transform: `translateY(${range.start * LINE}px)` }}>{lines}</div>
        </div>
      </div>
    </>
  );
}

const SIGN: Record<DiffLine["kind"], string> = { file: "", hunk: "", add: "+", del: "-", same: " " };

function Line({ line }: { line: DiffLine }) {
  return (
    <div className={`line ${line.kind}`}>
      <span className="number">{line.before}</span>
      <span className="number">{line.after}</span>
      <span className="sign">{SIGN[line.kind]}</span>
      <span>{line.text}</span>
    </div>
  );
}
