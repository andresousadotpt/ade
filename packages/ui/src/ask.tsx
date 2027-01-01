import type { Option } from "@ade/client";
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type MouseEvent } from "react";
import { changeParts, effect, hasAll, isAllow, isLong, outcome, shownDetail, size, type AskRow, type Loading, type Shown } from "./approval.ts";
import { chunks } from "./blocks.ts";
import { ClickGuard, SETTLE } from "./click-guard.ts";
import { client, entry, list } from "./core.ts";
import { showHidden } from "./hidden-characters.ts";
import { fullTexts } from "./kept.ts";
import { metrics, subscribeMetrics } from "./metrics.ts";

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

  const shown = shownDetail(row, full, loading);
  const visible = useMemo(() => showHidden(shown.text), [shown.text]);
  const title = showHidden(row.title).text;
  const end = open ? undefined : outcome(row);
  return (
    <div className="card" role="group" aria-label={title} data-state={row.state}>
      <div className="ask-head">
        <span className="ask-title code-order">{title}</span>
        <span className={`status ${end ? end.tone : "needs_you"}`}>{end ? end.words : "Needs approval"}</span>
      </div>
      <Detail text={visible.text} open={open} />
      <Size row={row} shown={shown} load={load} />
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

const Detail = memo(function Detail({ text, open }: { text: string; open: boolean }) {
  return (
    <pre className={open ? "ask-detail code-order open" : "ask-detail code-order"} data-testid="ask-detail" tabIndex={0} aria-label="Full text">
      {changeParts(text).map((part, i) =>
        part.sign === "same" ? chunks(part.text).map((piece, j) => <span key={`${i}:${j}`}>{piece}</span>)
          : <span key={i} className={part.sign}>{part.text}</span>)}
    </pre>
  );
});

/** Says whether all of it is there, and offers the rest when it is not. */
function Size({ row, shown, load }: { row: AskRow; shown: Shown; load: () => void }) {
  const open = row.state === "open";
  // After a phone is folded, the same text can need scrolling, and the user has to know.
  useSyncExternalStore(subscribeMetrics, () => metrics.perLine);
  if (shown.complete) {
    if (!isLong(shown.text, open)) return null;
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
  const guard = useRef<ClickGuard>(undefined);

  // Starts again when the full text arrives, because only then is there something to decide on.
  useLayoutEffect(() => {
    const box = element.current!;
    guard.current = new ClickGuard(performance.now());
    let timer: ReturnType<typeof setTimeout> | undefined;
    // Not a state: this changes while scrolling, and React has nothing to draw for it.
    const dim = (on: boolean) => {
      for (const button of box.querySelectorAll("button")) button.ariaDisabled = on ? "true" : null;
    };
    const look = () => {
      const { top, right, bottom, left } = box.getBoundingClientRect();
      if (!guard.current!.at([top, right, bottom, left], performance.now())) return;
      dim(true);
      clearTimeout(timer);
      timer = setTimeout(() => dim(false), SETTLE);
    };
    look();
    const stop = list.onMoved(look);
    return () => {
      stop();
      clearTimeout(timer);
    };
  }, [complete]);

  const answer = (event: MouseEvent, option: Option) => {
    if (guard.current?.allows(event.nativeEvent.timeStamp)) client.answer(sessionId, row.id, option.id);
  };
  const primary = row.options.find((o) => o.kind === "allow_once");
  // A thumb covers a button, so on a phone the refusals come last, apart from the rest.
  const options = entry.phone ? [...row.options].sort((a, b) => Number(!isAllow(a.kind)) - Number(!isAllow(b.kind))) : row.options;
  return (
    <div ref={element} className="ask-options">
      {options.map((option, i) => (
        <button
          key={i} type="button" className={option === primary ? "primary" : ""} data-testid="ask-option"
          data-option-id={option.id} data-option-kind={option.kind}
          disabled={!ready || picked !== undefined || (isAllow(option.kind) && !complete)}
          onClick={(event) => answer(event, option)}
        >
          <span className="code-order">{showHidden(option.name).text}</span>
          <span className="effect">{picked === option.id ? "Sending" : effect(option.kind)}</span>
        </button>
      ))}
      {row.options.length === 0 && <div className="ask-note warning">The agent gave no choices. Stop it to go on</div>}
    </div>
  );
}
