import type { Row, SessionView } from "@ade/client";
import { memo, useCallback, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { client, list, openSignIn } from "./app.ts";
import { Ask } from "./ask.tsx";
import { probe } from "./bench.ts";
import { showHidden } from "./hidden-characters.ts";
import { Markdown } from "./markdown.tsx";

export const Transcript = memo(function Transcript() {
  const { view, start, end } = useSyncExternalStore(list.subscribe, list.getRange);
  const scroller = useRef<HTMLDivElement>(null);
  const sizer = useRef<HTMLDivElement>(null);
  const block = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => list.attach(scroller.current!, sizer.current!, block.current!), []);

  const rows = [];
  if (view) for (let i = start; i < end; i++) rows.push(<RowView key={`${view.id}:${i}`} view={view} index={i} />);
  return (
    <div ref={scroller} className="transcript" data-testid="transcript" role="log" aria-live="off" aria-label="Conversation" tabIndex={0}>
      <div ref={sizer} className="sizer">
        <div ref={block} className="rows">{rows}</div>
      </div>
    </div>
  );
});

/** Listens to its own row only, so text that is added to one row leaves the others alone. */
const RowView = memo(function RowView({ view, index }: { view: SessionView; index: number }) {
  const subscribe = useCallback((listener: () => void) => view.subscribeRow(index, listener), [view, index]);
  const row = useSyncExternalStore(subscribe, () => view.state.row(index));
  const element = useCallback((node: HTMLDivElement | null) => (node ? list.addRow(node, index) : undefined), [index]);

  const drawn = useRef<{ row: Row | undefined }>(null);
  if (probe) {
    if (drawn.current) probe.redrawn(drawn.current.row, row);
    drawn.current = { row };
  }

  if (!row) {
    return (
      <div ref={element} className="row" data-testid="row" data-index={index} aria-busy style={{ height: list.heightOf(index) }}>
        <div className="placeholder" />
      </div>
    );
  }
  return (
    <div ref={element} className={`row ${row.type}`} data-testid="row" data-index={index}>
      {row.type === "user" ? <div className="bubble">{row.text}</div>
        : row.type === "text" ? <Markdown text={row.text} />
        : row.type === "tool" ? <Tool sessionId={view.id} row={row} />
        // The key keeps a click for one approval from ever reaching another.
        : row.type === "ask" ? <Ask key={row.id} sessionId={view.id} row={row} />
        : <Notice view={view} row={row} />}
    </div>
  );
});

type NoticeRow = Extract<Row, { type: "notice" }>;

function Notice({ view, row }: { view: SessionView; row: NoticeRow }) {
  return (
    <div className={`status ${row.level}`}>
      <span>{row.text}</span>
      {row.action === "sign_in" && <SignInButton view={view} row={row} />}
    </div>
  );
}

/** Only for the last thing that happened. After that, the session has moved on. */
function SignInButton({ view, row }: { view: SessionView; row: NoticeRow }) {
  const last = useSyncExternalStore(client.onFrame, () => view.state.rowCount === row.index + 1);
  const connected = useSyncExternalStore(client.subscribeConnected, client.isConnected);
  const agent = client.sessions().find((session) => session.id === view.id)?.agent;
  if (!last || agent === undefined) return null;
  return <button type="button" className="secondary" data-testid="notice-sign-in" disabled={!connected} onClick={() => openSignIn(agent, view.id)}>Sign in</button>;
}

type ToolRow = Extract<Row, { type: "tool" }>;
const LONGEST_OUTPUT = 200_000;
/** Open tool rows and their output. Rows leave the page while you scroll, and this must not close them. */
const opened = new Map<string, string | undefined>();

function Tool({ sessionId, row }: { sessionId: string; row: ToolRow }) {
  const key = `${sessionId}:${row.id}`;
  const [open, setOpen] = useState(() => opened.has(key));
  const [output, setOutput] = useState(() => opened.get(key));
  const toggle = () => {
    if (open) {
      opened.delete(key);
      setOutput(undefined);
      setOpen(false);
      return;
    }
    opened.set(key, undefined);
    setOpen(true);
    if (row.state === "running") return;
    client.output(sessionId, row.id).then((text) => {
      if (!opened.has(key)) return;
      const shown = text.length > LONGEST_OUTPUT ? `${text.slice(0, LONGEST_OUTPUT)}\n[${text.length - LONGEST_OUTPUT} more characters]` : text;
      opened.set(key, shown);
      setOutput(shown);
    }, () => setOutput(`${row.preview}\n[The full output could not be loaded]`));
  };
  const result = row.state === "running" ? "Running" : row.result;
  return (
    <>
      <button type="button" className="tool-line" aria-expanded={open} onClick={toggle}>
        <span className="verb">{row.verb}</span>
        <span className="target code-order">{showHidden(row.target).text}</span>
        <span className={`result ${row.state}`}>{result}</span>
      </button>
      {open && <pre className="output">{output ?? row.preview}</pre>}
    </>
  );
}
