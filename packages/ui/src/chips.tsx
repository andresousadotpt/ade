import type { Mention } from "@ade/client";
import { Fragment, memo, useLayoutEffect, useRef, useSyncExternalStore, type ReactNode } from "react";
import { GAP } from "./chosen.ts";
import { Icon } from "./icons.tsx";
import { chosenIn } from "./kept.ts";
import { NamedIcon } from "./named-icon.tsx";

type Drawn = { text: string; mentions: readonly Mention[]; right: number; top: number };
type Store = ReturnType<typeof chipStore>;

/** What the chips of a field stand on. Without chips, typing changes nothing here. */
export function chipStore() {
  const listeners = new Set<() => void>();
  let drawn: Drawn | undefined;
  const set = (next: Drawn | undefined) => {
    if (!next && !drawn) return;
    drawn = next;
    for (const listener of listeners) listener();
  };
  return {
    subscribe: (listener: () => void) => { listeners.add(listener); return () => void listeners.delete(listener); },
    get: () => drawn,
    // The field can have a scroll bar, which makes its lines shorter.
    draw: (field: HTMLTextAreaElement, mentions: readonly Mention[]) => set(mentions.length === 0 ? undefined : { text: field.value, mentions, right: field.offsetWidth - field.clientWidth, top: field.scrollTop }),
    scroll: (top: number) => { if (drawn) set({ ...drawn, top }); },
  };
}

/**
 * Draws the chips of a text field. Both layers have the same text in the same places. The one behind it shows only
 * backgrounds, and the one in front of it only an icon on each `@`. So the field stays a plain one, with its own cursor,
 * accents and undo.
 */
export const Chips = memo(function Chips({ store, sessionId }: { store: Store; sessionId: string }) {
  const drawn = useSyncExternalStore(store.subscribe, store.get);
  const behind = useRef<HTMLDivElement>(null);
  const front = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    for (const layer of [behind.current, front.current]) if (layer && drawn) layer.scrollTop = drawn.top;
  }, [drawn]);
  if (!drawn) return null;
  const { text, mentions, right } = drawn;
  const layer = (chip: (mention: Mention) => ReactNode) => (
    <>
      {mentions.map((mention, i) => <Fragment key={i}>{text.slice(mentions[i - 1]?.end ?? 0, mention.start)}{chip(mention)}</Fragment>)}
      {/* The last line counts also when it is empty. */}
      {`${text.slice(mentions.at(-1)!.end)}\u200b`}
    </>
  );
  const chosen = chosenIn(sessionId);
  const icon = (words: string) => {
    const one = chosen.get(words);
    return one && "target" in one ? <NamedIcon sessionId={sessionId} target={one.target} name={words.slice(GAP.length)} size={14} /> : <Icon name="file" size={14} />;
  };
  return (
    <>
      <div ref={behind} className="chips" style={{ paddingRight: right }} aria-hidden>{layer(({ start, end }) => <mark>{text.slice(start, end)}</mark>)}</div>
      <div ref={front} className="chips front" style={{ paddingRight: right }} aria-hidden>{layer(({ start, end, path }) => <><span className="chip-at">@<i>{icon(path)}</i></span>{text.slice(start + 1, end)}</>)}</div>
    </>
  );
});
