import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";

const SPACE = 8;
const ITEMS = '[role^="menuitem"]:not([disabled])';

type Props = {
  button: ReactNode;
  /** For a button without words. */
  label?: string;
  testId: string;
  className?: string;
  disabled?: boolean;
  /** It holds more than a list of choices. */
  panel?: boolean;
  /** To the right of the button, and not above or below it. */
  beside?: boolean;
  /** Its right side is where the right side of the button is. */
  end?: boolean;
  tip?: string;
  children: (close: () => void) => ReactNode;
};

/** A button with a small window of choices. Escape, a click elsewhere and leaving with Tab close it. */
export function Menu({ button, label, testId, className = "pill", disabled = false, panel = false, beside = false, end = false, tip, children }: Props) {
  const [open, setOpen] = useState(false);
  const anchor = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => {
    setOpen(false);
    anchor.current?.focus();
  }, []);
  return (
    <>
      <button
        ref={anchor} type="button" className={className} data-testid={testId} aria-label={label} title={tip === undefined ? label : undefined} data-tip={tip} aria-haspopup={panel ? "dialog" : "menu"} aria-expanded={open}
        disabled={disabled} onClick={() => setOpen(!open)}
      >
        {button}
      </button>
      {open && !disabled && <Popover anchor={anchor} beside={beside} end={end} close={close} leave={() => setOpen(false)}>{children(close)}</Popover>}
    </>
  );
}

function Popover({ anchor, beside, end, close, leave, children }: { anchor: React.RefObject<HTMLButtonElement | null>; beside: boolean; end: boolean; close: () => void; leave: () => void; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = box.current!;
    // In the top layer, so that no panel can cut it off.
    element.showPopover();
    const place = () => {
      const from = anchor.current!.getBoundingClientRect();
      const { width, height } = element.getBoundingClientRect();
      const below = from.bottom + 6;
      const top = beside ? Math.min(from.bottom, innerHeight - SPACE) - height : below + height <= innerHeight - SPACE ? below : from.top - 6 - height;
      element.style.top = `${Math.max(SPACE, top)}px`;
      element.style.left = `${Math.max(SPACE, Math.min(beside ? from.right + SPACE : end ? from.right - width : from.left, innerWidth - width - SPACE))}px`;
    };
    place();
    (element.querySelector<HTMLElement>('input, [aria-checked="true"]') ?? element.querySelector<HTMLElement>(ITEMS) ?? element).focus();
    // A search makes it smaller.
    const observer = new ResizeObserver(place);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    const outside = ({ target }: Event) => {
      // It can be gone already, when what it did moved the focus.
      if (!box.current || !anchor.current) return;
      if (!box.current.contains(target as Node) && !anchor.current.contains(target as Node)) leave();
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("focusin", outside);
    window.addEventListener("resize", leave);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("focusin", outside);
      window.removeEventListener("resize", leave);
    };
  }, []);

  const keyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
      return;
    }
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step === undefined) return;
    event.preventDefault();
    const items = [...box.current!.querySelectorAll<HTMLElement>(ITEMS)];
    const at = items.indexOf(document.activeElement as HTMLElement);
    items[at < 0 ? (step > 0 ? 0 : items.length - 1) : (at + step + items.length) % items.length]?.focus();
  };
  return <div ref={box} popover="manual" className="popover" tabIndex={-1} onKeyDown={keyDown}>{children}</div>;
}
