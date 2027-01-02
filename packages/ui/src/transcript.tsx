import { mentionsIn, type Image, type ImageComment, type Named, type Outside, type QuestionRow, type Row, type SessionView } from "@ade/client";
import { Fragment, memo, useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type ComponentType, type MouseEvent } from "react";
import { answerWords } from "./answers.ts";
import { Ask } from "./ask.tsx";
import { probe } from "./bench.ts";
import { getNow, subscribeNow } from "./clock.ts";
import { CompactionLine, type CompactionRow } from "./compaction.tsx";
import { client, entry, list, useConnected } from "./core.ts";
import { filePath } from "./file-path.ts";
import { splitPath } from "./file-tree.ts";
import { seconds, type Fold } from "./folds.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon, type IconName } from "./icons.tsx";
import { outputs } from "./kept.ts";
import { Markdown } from "./markdown.tsx";
import { outsideWords } from "./outside-text.ts";
import { AgentPage, LargerPage } from "./agent-page.tsx";
import { ImageGroup, SmallImages } from "./picture.tsx";
import { NamedIcon } from "./named-icon.tsx";
import { PlanList } from "./plan.tsx";
import { age } from "./session-list.ts";
import { ThoughtLine } from "./thought.tsx";
import { shorten } from "./tool-output.ts";
import { Chosen, FoldLine, Result } from "./turn-parts.tsx";
import { CommandLine, FromAde, FromAsker, ProposalLine, SecretLine } from "./variable-lines.tsx";
import { closeViewer, getShown, subscribeViewer, type Shown } from "./viewer-store.ts";

export const Transcript = memo(function Transcript() {
  const { view, start, end, folds, result } = useSyncExternalStore(list.subscribe, list.getRange);
  const scroller = useRef<HTMLDivElement>(null);
  const sizer = useRef<HTMLDivElement>(null);
  const block = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => list.attach(scroller.current!, sizer.current!, block.current!), []);

  const rows = [];
  if (view) {
    for (const [from, to] of folds.visible(start, end)) {
      for (let i = from; i < to; i++) rows.push(<RowView key={`${view.id}:${i}`} view={view} index={i} fold={folds.lines.get(i)} bare={folds.bare.has(i)} result={i === result} />);
    }
  }
  return (
    <>
      <div ref={scroller} className="transcript" data-testid="transcript" data-replies={view?.id} role="log" aria-live="off" aria-label="Conversation" tabIndex={0}>
        <div ref={sizer} className="sizer">
          <div ref={block} className="rows">{rows}</div>
        </div>
      </div>
      <ViewerPlace />
      <LargerPage sessionId={view?.id} />
    </>
  );
});

/** Listens to its own row only, so text that is added to one row leaves the others alone. */
const RowView = memo(function RowView({ view, index, fold, bare, result }: { view: SessionView; index: number; fold: Fold | undefined; bare: boolean; result: boolean }) {
  const subscribe = useCallback((listener: () => void) => view.subscribeRow(index, listener), [view, index]);
  const row = useSyncExternalStore(subscribe, () => view.state.row(index));
  const element = useCallback((node: HTMLDivElement | null) => (node ? list.addRow(node, index) : undefined), [index]);

  const drawn = useRef<{ row: Row | undefined }>(null);
  if (probe) {
    if (drawn.current) probe.redrawn(drawn.current.row, row);
    drawn.current = { row };
  }

  const line = fold && <FoldLine fold={fold} />;
  // The row itself is folded away with the rest of its turn. Only the line of the turn is here.
  if (bare) return <div ref={element} className="row folded">{line}</div>;
  if (!row) {
    return (
      <div ref={element} className="row" data-testid="row" data-index={index} aria-busy>
        {line}
        <div style={{ height: list.heightOf(index) }}><div className="placeholder" /></div>
      </div>
    );
  }
  const content = (
    <>
      <RowContent view={view} row={row} />
      {result && <Result view={view} />}
    </>
  );
  return (
    <div ref={element} className={`row ${row.type === "user" && row.from === "ade" ? "from-ade" : row.type}`} data-testid="row" data-index={index}>
      {line ? <>{line}<div className="under">{content}</div></> : content}
    </div>
  );
});

/** What a row says, without its place in the chat. */
export function RowContent({ view, row }: { view: SessionView; row: Row }) {
  return row.type === "user" ? row.from === "ade" ? <><FromAde sessionId={view.id} row={row} />{row.outside && <FromOutside rowKey={`${view.id}:${row.id}`} outside={row.outside} />}</> : row.from ? <FromAsker sessionId={view.id} row={row} /> : <UserMessage view={view} row={row} />
    : row.type === "text" ? <Markdown text={row.text} />
    : row.type === "images" ? <ImageGroup sessionId={view.id} row={row.index} images={row.images} />
    : row.type === "page" ? <AgentPage sessionId={view.id} row={row} />
    : row.type === "plan" ? <section className="plan-box" aria-label="Plan"><h2>Plan</h2><PlanList entries={row.entries} /></section>
    : row.type === "tool" && row.compaction ? <CompactionLine key={row.id} sessionId={view.id} row={row as CompactionRow} />
    : row.type === "tool" && row.thought ? <ThoughtLine key={row.id} sessionId={view.id} row={row} />
    : row.type === "tool" ? <Tool sessionId={view.id} row={row} />
    // The key keeps a click for one approval from ever reaching another.
    : row.type === "ask" ? entry.phone && row.state === "open" ? <Waits since={row.ts} words="Waiting for you" /> : <Ask key={row.id} sessionId={view.id} row={row} />
    : row.type === "question" ? <Asked row={row} />
    : row.type === "secret" ? <SecretLine row={row} />
    : row.type === "proposal" ? <ProposalLine row={row} />
    : row.type === "command" ? <CommandLine key={row.id} sessionId={view.id} row={row} />
    : <Notice view={view} row={row} />;
}

function UserMessage({ view, row }: { view: SessionView; row: Extract<Row, { type: "user" }> }) {
  const sessionId = view.id;
  return (
    <>
      {row.images && <SmallImages sessionId={sessionId} row={row.index} images={row.images} />}
      {row.comments && <SaidComments comments={row.comments} images={row.images ?? []} />}
      {(row.text !== "" || !row.images) && <div className="bubble">{row.files || row.named ? <WithChips sessionId={sessionId} text={row.text} files={row.files} named={row.named} /> : row.text}{entry.editFrom?.(view, row)}</div>}
      {row.text === "" && row.images && entry.editFrom?.(view, row)}
      {row.outside && <FromOutside rowKey={`${sessionId}:${row.id}`} outside={row.outside} />}
    </>
  );
}

/** What other people wrote and the agent got with this message. Folded, because it is no text of the user. */
function FromOutside({ rowKey, outside }: { rowKey: string; outside: Outside }) {
  const [open, setOpen] = useState(() => outputs.has(rowKey));
  const toggle = () => {
    if (open) outputs.delete(rowKey);
    else outputs.set(rowKey, undefined);
    setOpen(!open);
  };
  return (
    <div className="from-outside">
      <button type="button" className="tool-line variable-line" data-testid="from-outside" aria-expanded={open} onClick={toggle}><Icon name="shield" /><span className="cut">With text of other people: {showHidden(outsideWords(outside)).text}</span></button>
      {open && <ol className="outside-parts">{outside.parts.map(({ title, text }, i) => <li key={i}><h3>{showHidden(title).text}</h3><pre className="code-order">{showHidden(text).text}</pre></li>)}</ol>}
    </div>
  );
}

/** The comments of a message, with the numbers that the agent got. */
function SaidComments({ comments, images }: { comments: ImageComment[]; images: Image[] }) {
  const on = images.map((image) => ({ image, comments: comments.filter((comment) => comment.image === image.id) })).filter(({ comments }) => comments.length > 0);
  return (
    <div className="said-comments" data-testid="said-comments">
      {on.map(({ image, comments }, i) => (
        <section key={i}>
          <h4 className="cut">{showHidden(image.name || "Image").text}</h4>
          <ol>{comments.map(({ text }, i) => <li key={i}><span className="number" aria-hidden data-number={i + 1} /><p>{text}</p></li>)}</ol>
        </section>
      ))}
    </div>
  );
}

/** What the user chose stands in the text as chips. */
function WithChips({ sessionId, text, files = [], named = [] }: { sessionId: string; text: string; files: string[] | undefined; named: Named[] | undefined }) {
  const mentions = mentionsIn(text, files, named.map(({ text }) => text));
  const chip = (path: string, key: string, isName = false) => {
    const one = isName ? named.find(({ text }) => text === path) : undefined;
    if (one) {
      const words = showHidden(path).text;
      return <span key={key} className="chip" data-testid="chip" data-kind={one.agent === undefined ? "server" : "agent"} title={words}><NamedIcon sessionId={sessionId} target={one} name={path} size={14} /><span className="cut">{words}</span></span>;
    }
    const content = <><Icon name="file" size={13} /><span className="cut">{showHidden(splitPath(path).name).text}</span></>;
    const title = showHidden(path).text;
    return entry.openFile
      ? <button key={key} type="button" className="chip" data-testid="chip" title={title} onClick={() => entry.openFile!(sessionId, path)}>{content}</button>
      : <span key={key} className="chip" data-testid="chip" title={title}>{content}</span>;
  };
  return (
    <>
      {mentions.map(({ start, end, path, isName }, i) => <Fragment key={start}>{text.slice(mentions[i - 1]?.end ?? 0, start)}{chip(path, `${end}`, isName)}</Fragment>)}
      {text.slice(mentions.at(-1)?.end ?? 0)}
      {files.filter((file) => !mentions.some(({ path, isName }) => !isName && path === file)).map((path) => <Fragment key={path}> {chip(path, path)}</Fragment>)}
    </>
  );
}

/** The viewer loads when the user opens the first image. */
function ViewerPlace() {
  const shown = useSyncExternalStore(subscribeViewer, getShown);
  const [Viewer, setViewer] = useState<ComponentType<{ first: Shown }>>();
  useEffect(() => {
    if (shown && !Viewer) import("./viewer.tsx").then((module) => setViewer(() => module.default), () => closeViewer(shown));
  }, [shown, Viewer]);
  return shown && Viewer ? <Viewer key={`${shown.sessionId}:${shown.row}:${shown.nth}:${shown.id}`} first={shown} /> : null;
}

/** A question in the chat. The card above the composer is where it is answered. */
function Asked({ row }: { row: QuestionRow }) {
  const folded = useSyncExternalStore(list.subscribe, () => list.getRange().folds.isKept(row.index));
  if (folded && row.state !== "open") return <Chosen row={row} />;
  if (row.state === "open") return <Waits since={row.ts} words="Waiting for your answer" />;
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

/** The card for it is above the composer. */
function Waits({ since, words }: { since: number; words: string }) {
  const time = useSyncExternalStore(subscribeNow, () => age(since, getNow()));
  return <div className="waiting"><Icon name="alert" /><span>{words}</span><span className="since">{time}</span></div>;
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
  const connected = useConnected(view.id);
  const agent = client.session(view.id)?.agent;
  if (!last || agent === undefined) return null;
  const { signIn } = entry;
  if (!signIn) return <span data-testid="notice-sign-in">Sign in on the computer</span>;
  return <button type="button" className="secondary" data-testid="notice-sign-in" disabled={!connected} onClick={() => signIn(agent, view.id)}>Sign in</button>;
}

/** By the server's own words for what a tool does. */
const TOOLS: Record<string, IconName> = { Read: "file", Edit: "edit", Write: "edit", Delete: "remove", Move: "move", Search: "search", Run: "terminal", Think: "think", Fetch: "web", Prepare: "terminal", "Clean up": "terminal" };

/** What these work on is one file. */
const FILES = new Set(["Read", "Edit", "Write"]);
/** What a step did, when it is over. */
const DID: Record<string, string> = { Edit: "Edited", Write: "Wrote", Delete: "Deleted", Move: "Moved", Search: "Searched", Run: "Ran", Think: "Thought", Fetch: "Fetched", Use: "Used", Prepare: "Prepared", "Clean up": "Cleaned up" };
/** How long these took is worth a word. */
const TIMED = new Set(["Run", "Fetch", "Use", "Prepare", "Clean up"]);
/** An approval stands close below the tool that waits for it. */
const NEAR = 20;

/** Whether the user has to answer before this tool goes on. */
function waitsForYes({ id, index }: ToolRow): boolean {
  const { view } = list.getRange();
  for (let i = index + 1; i <= index + NEAR; i++) {
    const row = view?.state.row(i);
    if (row?.type === "ask" && row.tool === id) return row.state === "open";
  }
  return false;
}

type ToolRow = Extract<Row, { type: "tool" }>;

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
      const shown = shorten(text);
      outputs.set(key, shown);
      setOutput(shown);
    }, () => setOutput(`${row.preview}\n[The full output could not be loaded]`));
  };
  const runs = row.state === "running";
  const waits = useSyncExternalStore(client.onFrame, () => runs && waitsForYes(row));
  const result = runs ? (waits ? "Waiting for you" : "Running") : [row.result, TIMED.has(row.verb) && row.ms !== undefined && row.ms >= 100 && seconds(row.ms)].filter(Boolean).join(", ");
  const did = row.state === "ok" || row.verb === "Run" ? DID[row.verb] : undefined;
  const { openFile } = entry;
  const folder = useSyncExternalStore(client.subscribeSessions, () => client.session(sessionId)?.folder);
  const file = openFile && FILES.has(row.verb) ? filePath(folder, row.target) : undefined;
  const show = () => openFile!(sessionId, file!.path, file!.line);
  const click = (event: MouseEvent) => (file && (event.target as Element).closest(".path") ? show() : toggle());
  return (
    <>
      <button type="button" className="tool-line" aria-expanded={open} onClick={click}>
        {(row.app && entry.toolLogo?.(sessionId, row.app.account, row.app.name)) ?? <Icon name={TOOLS[row.verb] ?? "tool"} />}
        <span className="verb code-order">{row.app ? showHidden(row.app.name).text : (!runs && did) || row.verb}</span>
        <span className="target code-order">{row.app ? showHidden(row.app.tool).text : file ? <span className="path">{showHidden(row.target).text}</span> : showHidden(row.target).text}</span>
        <span className={`result ${waits ? "waits" : row.state}`}>{result}</span>
      </button>
      {row.images && <SmallImages sessionId={sessionId} row={row.index} images={row.images} />}
      {open && <pre className="output">{output ?? row.preview}</pre>}
      {open && file && <button type="button" className="quiet-button open-file" onClick={show}>Open the file</button>}
    </>
  );
}
