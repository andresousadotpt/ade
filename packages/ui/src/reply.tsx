import { useEffect, useRef, useState } from "react";
import { asQuote } from "./beside.ts";
import { addText, hasField } from "./composer-text.ts";
import { Icon } from "./icons.tsx";

/** What is in a row with an answer, and is no part of it. */
const NOT_SAID = ".fold-line, .result";
/** What the button needs, in pixels. */
const ROOM = { width: 132, height: 32 };

/** What a selection covers of an element, as text. */
function within(selected: Range, element: Element): string {
  if (!selected.intersectsNode(element)) return "";
  const part = document.createRange();
  part.selectNodeContents(element);
  if (selected.compareBoundaryPoints(Range.START_TO_START, part) > 0) part.setStart(selected.startContainer, selected.startOffset);
  if (selected.compareBoundaryPoints(Range.END_TO_END, part) < 0) part.setEnd(selected.endContainer, selected.endOffset);
  return part.toString().trim();
}

type Place = { field: string; text: string; left: number; top: number };
/** The selected part of one answer, and where its button goes. */
function look(): Place | undefined {
  const selection = getSelection();
  if (!selection || selection.isCollapsed || selection.rangeCount === 0) return undefined;
  const range = selection.getRangeAt(0);
  const from = range.startContainer;
  const chat = (from instanceof Element ? from : from.parentElement)?.closest<HTMLElement>("[data-replies]");
  const field = chat?.dataset.replies;
  if (!chat || !field || !hasField(field)) return undefined;
  // After three clicks, a selection ends at the start of what comes next. So what counts is where it has text.
  const rows = [...chat.querySelectorAll(".row")].filter((row) => within(range, row) !== "");
  if (rows.length !== 1 || !rows[0]!.matches(".text") || [...rows[0]!.querySelectorAll(NOT_SAID)].some((part) => within(range, part) !== "")) return undefined;
  const text = selection.toString().trim();
  const rects = [...range.getClientRects()].filter(({ width }) => width > 0);
  if (text === "" || rects.length === 0) return undefined;
  const box = chat.getBoundingClientRect();
  const top = Math.min(...rects.map((rect) => rect.top));
  const bottom = Math.max(...rects.map((rect) => rect.bottom));
  if (bottom < box.top || top > box.bottom) return undefined;
  const above = top - ROOM.height - 6;
  return {
    field, text,
    left: Math.max(box.left + 8, Math.min(rects[0]!.left, box.right - ROOM.width - 8)),
    top: above >= box.top ? above : Math.max(box.top + 8, Math.min(bottom + 6, box.bottom - ROOM.height - 8)),
  };
}

/** Stands beside the selected part of an answer. docs/chat.md is the contract. */
export function ReplyToThis() {
  const [place, setPlace] = useState<Place>();
  const button = useRef<HTMLButtonElement>(null);
  const shown = useRef<Place>(undefined);
  /** React would also draw again for a place that is the same. */
  const show = (next: Place | undefined) => {
    const now = shown.current;
    if (now === next || (now && next && now.field === next.field && now.text === next.text && now.left === next.left && now.top === next.top)) return;
    shown.current = next;
    setPlace(next);
  };
  useEffect(() => {
    let selects = false;
    let frame = 0;
    const again = () => {
      // The chat scrolls with each new line, and most of the time nothing is selected.
      if (!shown.current && (getSelection()?.isCollapsed ?? true)) return;
      frame ||= requestAnimationFrame(() => {
        frame = 0;
        show(selects ? undefined : look());
      });
    };
    const down = (event: PointerEvent) => {
      if (button.current?.contains(event.target as Node)) return;
      selects = true;
      again();
    };
    const up = () => {
      selects = false;
      again();
    };
    const all = { capture: true, passive: true };
    document.addEventListener("selectionchange", again);
    document.addEventListener("pointerdown", down, all);
    for (const name of ["pointerup", "pointercancel"]) document.addEventListener(name, up, all);
    // The chat can move while the agent writes.
    document.addEventListener("scroll", again, all);
    window.addEventListener("resize", again);
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener("selectionchange", again);
      document.removeEventListener("pointerdown", down, all);
      for (const name of ["pointerup", "pointercancel"]) document.removeEventListener(name, up, all);
      document.removeEventListener("scroll", again, all);
      window.removeEventListener("resize", again);
    };
  }, []);
  if (!place) return null;
  const reply = () => {
    getSelection()?.removeAllRanges();
    show(undefined);
    addText(place.field, `${asQuote(place.text)}\n\n`);
  };
  return (
    <button ref={button} type="button" className="reply-to" data-testid="reply-to" style={{ left: place.left, top: place.top }} onPointerDown={(event) => event.preventDefault()} onClick={reply}>
      <Icon name="comment" size={14} />Reply to this
    </button>
  );
}
