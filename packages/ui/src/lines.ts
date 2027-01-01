import { useEffect, useRef, useState, type RefObject } from "react";
import { client } from "./core.ts";

/** The height of a line of code. */
export const LINE = 20;
/** Lines are drawn in steps, so that most scroll events change nothing. */
const STEP = 20;

/**
 * Which lines of a long list to draw, when all of them have the same height. The scroller also gets its
 * own width as --wide, for what must stay in view when it scrolls to the side.
 */
export function useVisible(scroller: RefObject<HTMLElement | null>, count: number, height: number, onScroll?: (element: HTMLElement) => void): { start: number; end: number } {
  const [range, setRange] = useState({ start: 0, end: 80 });
  const scrolled = useRef(onScroll);
  useEffect(() => void (scrolled.current = onScroll));
  useEffect(() => {
    const element = scroller.current!;
    let moved = true;
    const look = () => {
      moved = true;
      client.requestFrame();
    };
    const scroll = () => {
      scrolled.current?.(element);
      look();
    };
    // Drawn together with the rest of the frame.
    const stop = client.onFrame(() => {
      if (!moved) return;
      moved = false;
      element.style.setProperty("--wide", `${element.clientWidth}px`);
      const first = Math.floor(element.scrollTop / height / STEP) * STEP;
      const shown = Math.ceil(element.clientHeight / height / STEP) * STEP;
      const start = Math.max(0, first - STEP);
      const end = first + shown + STEP * 2;
      setRange((old) => (old.start === start && old.end === end ? old : { start, end }));
    });
    const observer = new ResizeObserver(look);
    observer.observe(element);
    element.addEventListener("scroll", scroll, { passive: true });
    look();
    return () => {
      stop();
      observer.disconnect();
      element.removeEventListener("scroll", scroll);
    };
  }, [count, height]);
  // A shorter list can come before the scroll position follows.
  const end = Math.min(range.end, count);
  return { start: Math.min(range.start, end), end };
}
