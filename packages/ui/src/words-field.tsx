import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { PRIVATE } from "./value-field.tsx";

/** Where the user types the 24 words. They are only in this element, which is emptied when it goes away. */
export function WordsField({ field, off, changed }: { field: RefObject<HTMLTextAreaElement | null>; off: boolean; changed: () => void }) {
  const first = useRef(off);
  useEffect(() => { if (!first.current) field.current!.focus(); }, [field]);
  useLayoutEffect(() => {
    const element = field.current!;
    return () => void (element.value = "");
  }, [field]);
  return <label>The 24 words, in their order<textarea {...PRIVATE} ref={field} className="value-field" data-testid="words" rows={4} readOnly={off} onInput={changed} /></label>;
}
