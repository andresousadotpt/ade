import type { SessionView } from "@ade/client";
import { useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent } from "react";
import { useAgent } from "./agent-icon.tsx";
import { noSideChat, quoteOf } from "./beside.ts";
import { addText, composerIs, sideOf } from "./composer-text.ts";
import { client, useConnected, useSession } from "./core.ts";
import { grow } from "./grow.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { drafts } from "./kept.ts";
import { checkKeys } from "./key-check.ts";
import { RowContent } from "./transcript.tsx";

/** A question about a session, without disturbing its agent. From the mockup 12. */
export default function SideChat({ sessionId }: { sessionId: string }) {
  const main = useSession(sessionId);
  const side = useSyncExternalStore(client.subscribeSessions, () => client.side(sessionId));
  const agent = useAgent(main?.agent ?? "", sessionId);
  const connected = useConnected(sessionId);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  if (!main) return null;
  const cannot = noSideChat(main, agent);
  const works = side !== undefined && side.status !== "done";
  const startOver = () => {
    setBusy(true);
    setProblem("");
    void client.endSide(sessionId).then((result) => {
      setBusy(false);
      if (!result.ok) setProblem(result.message);
    });
  };
  return (
    <section className="side-chat" data-testid="side-chat" aria-label="Side chat">
      <header className="panel-header">
        <h2>Side chat</h2>
        <p />
        {side && <button type="button" className="icon-button" data-testid="side-over" aria-label="Start over" title="Start over with an empty side chat" disabled={busy || !connected} onClick={startOver}><Icon name="sync" /></button>}
        {side && <AddToMain sessionId={sessionId} sideId={side.id} works={works} />}
      </header>
      {side ? <Said key={side.id} sessionId={sessionId} sideId={side.id} works={works} />
        : <div className="side-rows"><p className="note">{cannot ?? "Ask something about this session. The agent goes on with its work, and a second one answers here. It knows what was said in the chat. It can read the files, and ADE refuses everything that needs an approval."}</p></div>}
      {problem && <p className="form-note error" role="alert" data-testid="side-problem">{showHidden(problem).text}</p>}
      {cannot === undefined && <Field sessionId={sessionId} project={main.project} sideId={side?.id} works={works} connected={connected && !busy} say={setProblem} />}
    </section>
  );
}

/** An answer usually has a few rows, so they are all drawn. */
const MOST = 200;
const rowsOf = ({ state }: SessionView) => Array.from({ length: Math.min(MOST, state.rowCount) }, (_, i) => state.row(Math.max(0, state.rowCount - MOST) + i));

function Said({ sessionId, sideId, works }: { sessionId: string; sideId: string; works: boolean }) {
  useLayoutEffect(() => client.hold(sideId), [sideId]);
  const view = client.follow(sideId);
  const count = useSyncExternalStore(client.onFrame, () => {
    const { rowCount } = view.state;
    client.need(view, Math.max(0, rowCount - MOST), rowCount);
    return rowCount;
  });
  const problem = useSyncExternalStore(client.onFrame, () => client.problem(sideId));
  const first = Math.max(0, count - MOST);
  return (
    <div className="side-rows" data-testid="side-rows" data-replies={sideOf(sessionId)} role="log" aria-label="Side chat" aria-busy={works} tabIndex={0}>
      <div>
        {first > 0 && <p className="note">Only the last {MOST} steps are here.</p>}
        {Array.from({ length: count - first }, (_, i) => <One key={first + i} view={view} index={first + i} />)}
        {works && <p className="side-works" role="status"><Icon name="running" size={14} />Reading and answering</p>}
        {problem && <p className="form-note error" role="alert">{showHidden(problem).text}</p>}
      </div>
    </div>
  );
}

function One({ view, index }: { view: SessionView; index: number }) {
  const row = useSyncExternalStore(client.onFrame, () => view.state.row(index));
  return row ? <div className={`row ${row.type}`}><RowContent view={view} row={row} /></div> : null;
}

/** Puts the last question and its answer into the field for messages. The user sends it. */
function AddToMain({ sessionId, sideId, works }: { sessionId: string; sideId: string; works: boolean }) {
  const quote = useSyncExternalStore(client.onFrame, () => (works ? undefined : quoteOf(rowsOf(client.follow(sideId)))));
  return <button type="button" className="quiet-button" data-testid="side-add" title="Puts the last question and its answer into your next message" disabled={quote === undefined} onClick={() => addText(sessionId, `${quote}\n\n`)}>Add to main chat</button>;
}

function Field({ sessionId, project, sideId, works, connected, say }: { sessionId: string; project: string; sideId: string | undefined; works: boolean; connected: boolean; say: (problem: string) => void }) {
  const field = useRef<HTMLTextAreaElement>(null);
  /** What was typed and not sent stays here. */
  const draft = sideOf(sessionId);
  const [hasText, setHasText] = useState((drafts.get(draft) ?? "") !== "");
  const [sending, setSending] = useState(false);
  useLayoutEffect(() => {
    grow(field.current!);
    field.current!.focus();
    return composerIs({ sessionId: draft, element: field.current!, changed });
  }, []);
  const changed = () => {
    const { value } = field.current!;
    if (value === "") drafts.delete(draft);
    else drafts.set(draft, value);
    setHasText(value.trim() !== "");
    grow(field.current!);
  };
  const send = () => {
    const text = field.current!.value.trim();
    if (text === "" || works || sending || !connected) return;
    checkKeys([text], { session: sessionId }, project, (clean) => {
      setSending(true);
      say("");
      // The text stays until the server has it.
      void client.askSide(sessionId, clean(text)).then((result) => {
        setSending(false);
        if (!result.ok) return say(result.message);
        if ((drafts.get(draft) ?? "").trim() !== text) return;
        drafts.delete(draft);
        if (!field.current) return;
        field.current.value = "";
        changed();
      });
    });
  };
  const keyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229 || event.key !== "Enter" || event.shiftKey) return;
    event.preventDefault();
    send();
  };
  return (
    <div className="side-field">
      <textarea ref={field} data-testid="side-text" aria-label="Ask about this session" placeholder="Ask about this session" rows={1} defaultValue={drafts.get(draft)} onChange={changed} onKeyDown={keyDown} />
      {works && sideId !== undefined ? <button type="button" className="round stop" data-testid="side-stop" aria-label="Stop" title="Stop" disabled={!connected} onClick={() => client.stopTurn(sideId)}><Icon name="stop" size={18} /></button>
        : hasText && <button type="button" className="round primary" data-testid="side-send" aria-label="Ask" title="Ask" disabled={!connected || sending} onClick={send}><Icon name="up" size={18} /></button>}
    </div>
  );
}
