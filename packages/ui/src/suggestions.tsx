import { memo, useEffect, useLayoutEffect, useRef, useSyncExternalStore, type RefObject } from "react";
import { splitPath } from "./file-tree.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import type { Item, Suggestions } from "./suggest.ts";

const LIST = "suggestions";
const words = (text: string) => showHidden(text).text;

type Props = {
  field: RefObject<HTMLTextAreaElement | null>;
  store: Suggestions;
  /** Shown for files that are not in a folder. */
  project: string;
  pick: (item: Item) => void;
};

/** The list above the composer. The text field keeps the focus and the keys. All names are untrusted. */
export const SuggestionList = memo(function SuggestionList({ field, store, project, pick }: Props) {
  const shown = useSyncExternalStore(store.subscribe, store.get);
  const box = useRef<HTMLDivElement>(null);
  const active = shown?.active;
  useEffect(() => {
    const element = field.current;
    if (!element || active === undefined) return;
    element.setAttribute("aria-controls", LIST);
    element.setAttribute("aria-activedescendant", `${LIST}-${active}`);
    return () => {
      element.removeAttribute("aria-controls");
      element.removeAttribute("aria-activedescendant");
    };
  }, [active, field]);
  useLayoutEffect(() => {
    if (active !== undefined) box.current?.children[active]?.scrollIntoView({ block: "nearest" });
  }, [active, shown?.items]);
  if (!shown) return null;
  return (
    <div className="suggest">
      {/* A press must not take the cursor out of the text. */}
      <div ref={box} id={LIST} role="listbox" aria-label={shown.trigger.kind === "file" ? "Files" : "Commands"} data-testid="suggestions" onPointerDown={(event) => event.preventDefault()} onMouseDown={(event) => event.preventDefault()}>
        {shown.items.map((item, i) => {
          const { name, more, title } = labels(item, project);
          return (
            <div
              key={item.kind === "file" ? item.path : item.command.name} id={`${LIST}-${i}`} role="option" aria-selected={i === active} className="suggestion" data-testid="suggestion"
              title={title} onPointerMove={() => store.point(i)} onClick={() => pick(item)}
            >
              <Icon name={item.kind === "file" ? "file" : "terminal"} />
              <span>{name}</span>
              <small className="cut">{more}</small>
            </div>
          );
        })}
      </div>
    </div>
  );
});

function labels(item: Item, project: string): { name: string; more: string; title: string } {
  if (item.kind === "command") {
    const { name, description, hint } = item.command;
    return { name: words(`/${name}`), more: words(description || (hint ?? "")), title: words([description, hint && `Add: ${hint}`].filter(Boolean).join("\n")) };
  }
  const { name, folder } = splitPath(item.path);
  return { name: words(name), more: words(folder || project), title: words(item.path) };
}
