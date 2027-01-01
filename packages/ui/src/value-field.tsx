import { useLayoutEffect, useRef, useState, type ClipboardEvent, type KeyboardEvent, type RefObject } from "react";

/** Nothing may remember, check or fill in what is typed here. */
export const PRIVATE = { autoComplete: "off", autoCapitalize: "off", spellCheck: false, "data-1p-ignore": "true", "data-lpignore": "true", "data-bwignore": "true", "data-form-type": "other" } as const;

export type Field = HTMLInputElement | HTMLTextAreaElement;
type Props = {
  /** The value is only in this element. Read it there, and never put it in a state. */
  field: RefObject<Field | null>;
  secret: boolean;
  testId: string;
  /** Only for a value that isn't secret. */
  start?: string;
  off?: boolean;
  changed?: () => void;
  enter: (event: KeyboardEvent) => void;
};

/**
 * The field for a value. The browser owns what is in it, and it is emptied when the field goes away.
 * One line is a password field, which drops new lines without a word. So a paste with several lines changes it into
 * a larger field that hides its text too.
 */
export function ValueField({ field, secret, testId, start = "", off = false, changed, enter }: Props) {
  const [lines, setLines] = useState(() => start.includes("\n"));
  /** On its way from one field to the other, for one drawing. */
  const moved = useRef<string>(undefined);
  useLayoutEffect(() => {
    const element = field.current!;
    if (moved.current !== undefined) {
      element.value = moved.current;
      moved.current = undefined;
      element.focus();
    }
    return () => void (element.value = "");
  }, [lines]);

  const paste = (event: ClipboardEvent) => {
    const text = event.clipboardData.getData("text/plain");
    if (lines || off || !/[\r\n]/.test(text)) return;
    event.preventDefault();
    const { value, selectionStart, selectionEnd } = field.current!;
    moved.current = value.slice(0, selectionStart ?? value.length) + text + value.slice(selectionEnd ?? value.length);
    setLines(true);
    changed?.();
  };
  const keyDown = (event: KeyboardEvent) => {
    if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229 || (lines && !secret)) return;
    // Nobody would see a new line in a hidden value.
    event.preventDefault();
    enter(event);
  };
  const common = { ...PRIVATE, className: "value-field", "data-testid": testId, "aria-label": "Value", defaultValue: start, readOnly: off, onInput: changed, onPaste: paste, onKeyDown: keyDown };
  return lines
    ? <textarea {...common} key="lines" ref={field as RefObject<HTMLTextAreaElement | null>} rows={3} data-secret={secret || undefined} />
    : <input {...common} key="line" ref={field as RefObject<HTMLInputElement | null>} type={secret ? "password" : "text"} />;
}
