import type { QuestionRow, Row, SessionView } from "@ade/client";
import { memo, useCallback, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { answerWords } from "./answers.ts";
import { Ask } from "./ask.tsx";
import { probe } from "./bench.ts";
import { getNow, subscribeNow } from "./clock.ts";
import { client, entry, list } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon, type IconName } from "./icons.tsx";
import { outputs } from "./kept.ts";
import { Markdown } from "./markdown.tsx";
import { age } from "./session-list.ts";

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
        : row.type === "question" ? <Asked row={row} />
        : <Notice view={view} row={row} />}
    </div>
  );
});

/** A question in the chat. The card above the composer is where it is answered. */
function Asked({ row }: { row: QuestionRow }) {
  const since = useSyncExternalStore(subscribeNow, () => (row.state === "open" ? age(row.ts, getNow()) : ""));
  if (row.state === "open") {
    return <div className="waiting"><Icon name="alert" /><span>Waiting for your answer</span><span className="since">{since}</span></div>;
  }
  return (
    <div className="asked" data-state={row.state}>
      <p>{row.message && showHidden(row.message).text}</p>
      {row.state === "answered" ? (
        <dl>
          {row.fields.map((field) => (
            <div key={field.key}>
              <dt>{showHidden(field.title || field.key).text}</dt>
              <dd>{showHidden(answerWords(field, row.content?.[field.key])).text}</dd>
            </div>
          ))}
        </dl>
      ) : <p className="since">{row.state === "declined" ? "You let the agent decide" : "The question was cancelled"}</p>}
    </div>
  );
}

type NoticeRow = Extract<Row, { type: "notice" }>;

function Notice({ view, row }: { view: SessionView; row: NoticeRow }) {
  return (
    <div className={`status with-icon ${row.level}`}>
      {row.level === "error" && <Icon name="alert" />}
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
  const { signIn } = entry;
  if (!signIn) return <span data-testid="notice-sign-in">Sign in on the computer</span>;
  return <button type="button" className="secondary" data-testid="notice-sign-in" disabled={!connected} onClick={() => signIn(agent, view.id)}>Sign in</button>;
}

/** By the server's own words for what a tool does. */
const TOOLS: Record<string, IconName> = { Read: "file", Edit: "edit", Delete: "remove", Move: "move", Search: "search", Run: "terminal", Think: "think", Fetch: "web" };

type ToolRow = Extract<Row, { type: "tool" }>;
const LONGEST_OUTPUT = 200_000;

function Tool({ sessionId, row }: { sessionId: string; row: ToolRow }) {
  const key = `${sessionId}:${row.id}`;
  const [open, setOpen] = useState(() => outputs.has(key));
  const [output, setOutput] = useState(() => outputs.get(key));
  const toggle = () => {
    if (open) {
      outputs.delete(key);
      setOutput(undefined);
      setOpen(false);
      return;
    }
    outputs.set(key, undefined);
    setOpen(true);
    if (row.state === "running") return;
    client.output(sessionId, row.id).then((text) => {
      if (!outputs.has(key)) return;
      const shown = text.length > LONGEST_OUTPUT ? `${text.slice(0, LONGEST_OUTPUT)}\n[${text.length - LONGEST_OUTPUT} more characters]` : text;
      outputs.set(key, shown);
      setOutput(shown);
    }, () => setOutput(`${row.preview}\n[The full output could not be loaded]`));
  };
  const result = row.state === "running" ? "Running" : row.result;
  return (
    <>
      <button type="button" className="tool-line" aria-expanded={open} onClick={toggle}>
        <Icon name={TOOLS[row.verb] ?? "tool"} />
        <span className="verb">{row.verb}</span>
        <span className="target code-order">{showHidden(row.target).text}</span>
        <span className={`result ${row.state}`}>{result}</span>
      </button>
      {open && <pre className="output">{output ?? row.preview}</pre>}
    </>
  );
}
