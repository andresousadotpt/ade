import { useLayoutEffect, useRef, type RefObject } from "react";
import { ClickGuard, SETTLE } from "./click-guard.ts";
import { list } from "./core.ts";

/**
 * Watches a box whose buttons answer an agent. A click counts only when the box stood still for a while.
 * It starts again when `again` changes, because only then is there something new to decide on.
 */
export function useClickGuard(box: RefObject<HTMLElement | null>, buttons: string, again: unknown): (event: { timeStamp: number }) => boolean {
  const guard = useRef<ClickGuard>(undefined);
  useLayoutEffect(() => {
    const element = box.current!;
    guard.current = new ClickGuard(performance.now());
    let timer: ReturnType<typeof setTimeout> | undefined;
    // Not a state: this changes while scrolling, and React has nothing to draw for it.
    const dim = (on: boolean) => {
      for (const button of element.querySelectorAll(buttons)) button.ariaDisabled = on ? "true" : null;
    };
    const look = () => {
      const { top, right, bottom, left } = element.getBoundingClientRect();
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
  }, [again]);
  return ({ timeStamp }) => guard.current?.allows(timeStamp) === true;
}
