import type { Option } from "@ade/client";
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type MouseEvent } from "react";
import { askTitle, changeParts, effect, hasAll, isAllow, isPlain, outcome, shownDetail, size, type AskRow, type Loading, type Shown } from "./approval.ts";
import { chunks } from "./blocks.ts";
import { getNow, subscribeNow } from "./clock.ts";
import { client, entry, useServer } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { fullTexts } from "./kept.ts";
import { shortPath } from "./links.ts";
import { age } from "./session-list.ts";
import { whereText } from "./tool-words.ts";
import { useClickGuard } from "./use-click-guard.ts";

const MAX_FULL_TEXTS = 8;

/**
 * One approval. This is a security control: everything in it comes from the agent, and the user
 * decides from what is on screen. So the whole text is shown before anything can be allowed, no
 * key answers, no button gets the focus, and a click only counts when the row stood still.
 */
export function Ask({ sessionId, row }: { sessionId: string; row: AskRow }) {
  const open = row.state === "open";
  const key = `${sessionId}:${row.id}`;
  const ready = useSyncExternalStore(client.subscribeRequests, () => client.canAnswer(sessionId));
  const [full, setFull] = useState(() => fullTexts.get(key));
  const [loading, setLoading] = useState<Loading>("no");
  const all = useMemo(() => hasAll(row), [row]);

  const load = useCallback(() => {
    setLoading("busy");
    client.fullText(sessionId, row.id).then((text) => {
      fullTexts.set(key, text);
      if (fullTexts.size > MAX_FULL_TEXTS) fullTexts.delete(fullTexts.keys().next().value!);
      setFull(text);
      setLoading("no");
    }, () => setLoading("failed"));
  }, [sessionId, row.id, key]);
  // An open approval needs all of it. An old one gets it when the user asks.
  const wanted = open && ready && !all && !full;
  useEffect(() => {
    if (wanted) load();
  }, [wanted, load]);

  const [scrolls, setScrolls] = useState(false);
  const shown = shownDetail(row, full, loading);
  const visible = useMemo(() => showHidden(shown.text), [shown.text]);
  const server = useServer(sessionId);
  const title = askTitle(showHidden(row.title).text, server && whereText(server), open);
  const since = useSyncExternalStore(subscribeNow, () => (open ? age(row.ts, getNow()) : ""));
  const end = open ? undefined : outcome(row);
  return (
    <div className="card" role="group" aria-label={title} data-state={row.state}>
      <div className="ask-head">
        <span className="ask-title code-order">{title}</span>
        {end ? <span className={`status ${end.tone}`}>{end.words}</span> : !entry.phone && <span className="status with-icon needs_you"><Icon name="alert" size={14} />{`Waiting for you ${since}`.trim()}</span>}
      </div>
      {open && <Folder sessionId={sessionId} />}
      <Detail text={visible.text} open={open} scrolls={setScrolls} />
      <Size row={row} shown={shown} scrolls={scrolls} load={load} />
      {visible.count > 0 && (
        <div className="ask-note warning">
          {visible.count === 1 ? "1 hidden character is" : `${visible.count} hidden characters are`} shown by code, such as {"<U+202E>"}
        </div>
      )}
      {open && <Options sessionId={sessionId} row={row} ready={ready} complete={shown.complete} />}
      {end?.option && <div className="ask-note">Your answer: {showHidden(end.option.name).text}</div>}
    </div>
  );
}

/** Where it would happen. The server says this, not the agent. */
function Folder({ sessionId }: { sessionId: string }) {
  const folder = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId)?.folder);
  return folder ? <div className="ask-folder">In <span className="code-order">{shortPath(folder)}</span></div> : null;
}

/** `scrolls` hears whether a part of the text is not in view. Lines break at words, so nothing but the box itself knows that. */
const Detail = memo(function Detail({ text, open, scrolls }: { text: string; open: boolean; scrolls: (on: boolean) => void }) {
  const box = useRef<HTMLPreElement>(null);
  useLayoutEffect(() => {
    const element = box.current!;
    const look = () => scrolls(element.scrollHeight - element.clientHeight > 2);
    look();
    // After a phone is folded, the same text can need scrolling.
    const observer = new ResizeObserver(look);
    observer.observe(element);
    return () => observer.disconnect();
  }, [text, open, scrolls]);
  return (
    <pre ref={box} className={open ? "ask-detail code-order open" : "ask-detail code-order"} data-testid="ask-detail" tabIndex={0} aria-label="Full text">
      {changeParts(text).map((part, i) =>
        part.sign === "same" ? chunks(part.text).map((piece, j) => <span key={`${i}:${j}`}>{piece}</span>)
          : <span key={i} className={part.sign}>{part.text}</span>)}
    </pre>
  );
});

/** Says whether all of it is there, and offers the rest when it is not. */
function Size({ row, shown, scrolls, load }: { row: AskRow; shown: Shown; scrolls: boolean; load: () => void }) {
  const open = row.state === "open";
  if (shown.complete) {
    if (!scrolls) return null;
    const lines = shown.text.split("\n").length;
    return (
      <div className="ask-note" data-testid="ask-size" data-complete>
        Complete: {lines === 1 ? "1 line" : `${lines} lines`}, {size(row.detailBytes)}. Scroll in the box to read all of it
      </div>
    );
  }
  const words = {
    loading: "This is only the start. Loading the rest",
    missing: "This is only the start",
    failed: "This is only the start. The rest could not be loaded",
    wrong_size: "The text does not have the size that was announced",
    too_long: "This is only the start. The rest is too long to show here",
  }[shown.state as Exclude<Shown["state"], "complete">];
  const hopeless = shown.state === "wrong_size" || shown.state === "too_long";
  return (
    <div className="ask-note warning" data-testid="ask-size">
      {words} ({size(row.detailBytes)}){open && hopeless ? ". You can only refuse it" : ""}
      {(shown.state === "missing" || shown.state === "failed") && (
        <button type="button" className="quiet" onClick={load}>{shown.state === "failed" ? "Try again" : "Show all"}</button>
      )}
    </div>
  );
}

function Options({ sessionId, row, ready, complete }: { sessionId: string; row: AskRow; ready: boolean; complete: boolean }) {
  const picked = useSyncExternalStore(client.subscribeRequests, () => client.picked(sessionId, row.id));
  const element = useRef<HTMLDivElement>(null);
  // The full text can arrive later, and the decision starts then.
  const counts = useClickGuard(element, "button", complete);

  const answer = (event: MouseEvent, option: Option) => {
    if (counts(event.nativeEvent)) client.answer(sessionId, row.id, option.id);
  };
  const primary = row.options.find((o) => o.kind === "allow_once");
  // An approval can be older than the text that other people wrote. The server takes no answer then that counts more than once.
  const guarded = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId)?.guarded === true);
  const offered = guarded ? row.options.filter(({ kind }) => kind !== "allow_always" && kind !== "allow_session") : row.options;
  // A thumb covers a button, so on a phone the refusals come last, apart from the rest.
  const options = entry.phone ? [...offered].sort((a, b) => Number(!isAllow(a.kind)) - Number(!isAllow(b.kind))) : offered;
  return (
    <div ref={element} className="ask-options">
      {options.map((option, i) => (
        <button
          key={i} type="button" className={option === primary ? "primary" : isAllow(option.kind) ? "secondary" : "refuse"} data-testid="ask-option"
          data-option-id={option.id} data-option-kind={option.kind}
          disabled={!ready || picked !== undefined || (isAllow(option.kind) && !complete)}
          onClick={(event) => answer(event, option)}
        >
          <span className="code-order">{showHidden(option.name).text}</span>
          {picked === option.id ? <span className="effect">Sending</span> : !isPlain(option) && <span className="effect">{effect(option.kind)}</span>}
        </button>
      ))}
      {row.options.length === 0 && <div className="ask-note warning">The agent gave no choices. Stop it to go on</div>}
    </div>
  );
}
