import { useLayoutEffect, useRef, type RefObject } from "react";
import { ClickGuard, SETTLE } from "./click-guard.ts";
import { list } from "./core.ts";

/**
 * Watches a box whose buttons answer an agent. A click counts only when the box stood still for a while.
 * It starts again when `again` changes, because only then is there something new to decide on.
 * The chat says when it moves. Anywhere else, `alone` looks at the place before each frame.
 */
export function useClickGuard(box: RefObject<HTMLElement | null>, buttons: string, again: unknown, alone = false): (event: { timeStamp: number }) => boolean {
  const guard = useRef<ClickGuard>(undefined);
  const looks = useRef(() => {});
  useLayoutEffect(() => {
    const element = box.current!;
    guard.current = new ClickGuard(performance.now());
    let timer: ReturnType<typeof setTimeout> | undefined;
    // Not a state: this changes while scrolling, and React has nothing to draw for it.
    const dim = (on: boolean) => {
      for (const button of element.querySelectorAll(buttons)) button.ariaDisabled = on ? "true" : null;
    };
    const wait = () => {
      dim(true);
      clearTimeout(timer);
      timer = setTimeout(() => dim(false), SETTLE);
    };
    const look = () => {
      const { top, right, bottom, left } = element.getBoundingClientRect();
      if (guard.current!.at([top, right, bottom, left], performance.now())) wait();
    };
    look();
    looks.current = look;
    const stop = list.onMoved(look);
    // What scrolls inside of the box moves its buttons, and the box itself stands still.
    const scrolled = ({ target }: Event) => {
      if (!(target instanceof Element) || !element.contains(target) || ![...element.querySelectorAll(buttons)].some((button) => target.contains(button))) return;
      guard.current!.again(performance.now());
      wait();
    };
    document.addEventListener("scroll", scrolled, { capture: true, passive: true });
    let frame = 0;
    const next = () => {
      look();
      frame = requestAnimationFrame(next);
    };
    if (alone) frame = requestAnimationFrame(next);
    return () => {
      stop();
      document.removeEventListener("scroll", scrolled, { capture: true });
      cancelAnimationFrame(frame);
      clearTimeout(timer);
    };
  }, [again, alone]);
  return ({ timeStamp }) => {
    // It can have moved since the last look.
    looks.current();
    return guard.current?.allows(timeStamp) === true;
  };
}
