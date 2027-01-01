import { useEffect, useRef } from "react";
import { Icon } from "./icons.tsx";
import type { Doubt } from "./variables.ts";

/** What looks wrong with a value, one line each. */
export function Doubts({ doubts }: { doubts: Doubt[] }) {
  return (
    <ul className="facts" data-testid="variable-doubt">
      {doubts.map(({ id, about }) => <li key={id} className="warn"><Icon name="alert" /><span>{about}</span></li>)}
    </ul>
  );
}

/** The choice that changes nothing gets the focus, so that another Enter does no harm. */
export function Back({ words, back, testId }: { words: string; back: () => void; testId: string }) {
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => button.current!.focus(), []);
  return <button ref={button} type="button" className="primary" data-testid={testId} onClick={back}>{words}</button>;
}
