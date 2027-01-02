import type { Finds } from "@ade/client";
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { closeFind, type FindFor } from "./app.ts";
import { client, list } from "./core.ts";
import { FindMarks } from "./find-marks.ts";
import { Places } from "./find-steps.ts";
import { Icon } from "./icons.tsx";

/** The same as in the server. */
const LONGEST = 200;

type Result = { query: string; places: Places; more: boolean; /** The session had come this far. */ seq: number; at: number };
type State = { result: Result | undefined; problem: string };

/** Finds text in the whole session. `asked` grows each time that the user asks for the bar, and `first` is what it then looks for. */
export function FindBar({ sessionId, asked, first }: { sessionId: string; asked: number; first: FindFor | undefined }) {
  const field = useRef<HTMLInputElement>(null);
  const before = useRef<Element | null>(null);
  const marks = useRef<FindMarks>(undefined);
  const running = useRef<AbortController>(undefined);
  /** The row that the user was at, so that more letters don't lead away from it. */
  const origin = useRef<number>(undefined);
  const [{ result, problem }, setState] = useState<State>({ result: undefined, problem: "" });
  const [missing, setMissing] = useState(false);

  useLayoutEffect(() => {
    before.current ??= document.activeElement;
    field.current!.focus();
    field.current!.select();
  }, [asked]);
  useEffect(() => {
    const made = (marks.current = new FindMarks(document.querySelector<HTMLElement>(".transcript .rows")!, (row, place) => list.showPart(row, place), setMissing));
    list.makeRoom(true);
    return () => {
      list.makeRoom(false);
      running.current?.abort();
      made.dispose();
    };
  }, []);

  const seqNow = () => client.sessions().find((session) => session.id === sessionId)?.lastSeq ?? 0;
  const show = (next: Result) => {
    const spot = next.places.total > 0 ? next.places.at(next.at) : undefined;
    if (spot) {
      origin.current = spot.row;
      list.reveal(spot.row);
    }
    marks.current!.set(next.query, spot, true);
    setState({ result: next, problem: "" });
  };
  const search = async (query: string, pick: (places: Places) => number) => {
    running.current?.abort();
    const request = (running.current = new AbortController());
    const seq = seqNow();
    try {
      const { finds, more }: Finds = query.trim() === "" ? { finds: [], more: false } : await client.searchText(sessionId, query, request.signal);
      if (request.signal.aborted) return;
      const places = new Places(finds);
      show({ query, places, more, seq, at: pick(places) });
    } catch (error) {
      if (request.signal.aborted) return;
      marks.current!.set("", undefined, false);
      setState({ result: undefined, problem: error instanceof TypeError ? "The server did not answer" : (error as Error).message });
    }
  };
  const typed = (query: string) => void search(query, (places) => places.near((origin.current ??= list.lastRow())));
  const step = (by: 1 | -1) => {
    const query = field.current!.value;
    // The answer for these words is still on its way, or never came.
    if (!result || result.query !== query) return typed(query);
    const next = (places: Places, at: number) => (places.total === 0 ? 0 : (at + by + places.total) % places.total);
    if (result.seq === seqNow()) return result.places.total > 0 ? show({ ...result, at: next(result.places, result.at) }) : undefined;
    const spot = result.places.total > 0 ? result.places.at(result.at) : undefined;
    void search(query, (places) => {
      const again = spot && places.again(spot);
      return again === undefined ? places.near(origin.current ?? list.lastRow()) : next(places, again);
    });
  };
  useEffect(() => {
    if (!first) return;
    field.current!.value = first.text;
    origin.current = first.row;
    typed(first.text);
  }, [asked]);
  const close = () => {
    closeFind();
    (before.current as HTMLElement | null)?.focus?.();
  };
  const keyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Escape") close();
    else if (event.key === "Enter" && event.target === field.current) step(event.shiftKey ? -1 : 1);
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  const total = result?.places.total ?? 0;
  const count = result && result.query.trim() !== "" ? (total === 0 ? "Nothing found" : `${(result.at + 1).toLocaleString("en")} of ${total.toLocaleString("en")}${result.more ? "+" : ""}`) : "";
  return (
    <div className="find-bar" role="search" aria-label="Find in this session" data-testid="find-bar" onKeyDown={keyDown}>
      <Icon name="search" />
      <input ref={field} type="text" placeholder="Find in this session" aria-label="Find in this session" data-testid="find-text" maxLength={LONGEST} spellCheck={false} autoComplete="off" onInput={(event) => typed(event.currentTarget.value)} />
      <span className="find-count" role="status" data-testid="find-count" title={missing ? "This place is in a part that is not shown" : undefined}>{problem || (missing ? `${count}, not shown` : count)}</span>
      <button type="button" className="icon-button" data-testid="find-previous" aria-label="Previous" title="Previous  Shift+Enter" disabled={total === 0} onClick={() => step(-1)}><Icon name="above" /></button>
      <button type="button" className="icon-button" data-testid="find-next" aria-label="Next" title="Next  Enter" disabled={total === 0} onClick={() => step(1)}><Icon name="down" /></button>
      <button type="button" className="icon-button" data-testid="find-close" aria-label="Close" title="Close  Esc" onClick={close}><Icon name="close" /></button>
    </div>
  );
}
