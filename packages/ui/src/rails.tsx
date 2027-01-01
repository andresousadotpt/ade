import { useSyncExternalStore } from "react";
import { getScreen, isFull, isMac, openFlood, openPhones, subscribeScreen, toggleList, toggleTool } from "./app.ts";
import { probe } from "./bench.ts";
import { Icon, type IconName } from "./icons.tsx";

type Item = { testId: string; name: string; icon: IconName; on?: boolean; keys?: [shown: string, aria: string]; click: () => void;
  /** A name from before there was a rail. */
  older?: string;
};

/** The name is for screen readers, and in a tooltip with its keys for everyone else. */
function RailButton({ testId, name, icon, on, keys, click, older }: Item) {
  return (
    <button
      type="button" data-testid={testId} aria-label={name} aria-pressed={on} aria-keyshortcuts={keys?.[1]}
      data-tip={keys ? `${name}  ${keys[0]}` : name} onClick={click}
    >
      <span data-testid={older}><Icon name={icon} /></span>
    </button>
  );
}

export function LeftRail() {
  const { list, creating } = useSyncExternalStore(subscribeScreen, getScreen);
  return (
    <nav className="rail left" aria-label="Places">
      <RailButton testId="rail-sessions" name="Sessions" icon="sessions" on={list || creating} click={toggleList} />
      <span className="rail-space" />
      <RailButton testId="rail-phones" older="open-phones" name="Phones" icon="phone" click={openPhones} />
    </nav>
  );
}

const option = (letter: string): [string, string] => [isMac ? `⌥${letter}` : `Alt+${letter}`, `Alt+${letter}`];

/** Tools for the session that is open. */
export function RightRail() {
  const screen = useSyncExternalStore(subscribeScreen, getScreen);
  const { tool, sessionId, creating } = screen;
  if (creating || sessionId === undefined) return null;
  return (
    <nav className="rail right" aria-label="Tools for this session">
      <RailButton testId="open-diff" name="Changes" icon="changes" on={tool === "changes"} keys={option("D")} click={() => toggleTool("changes")} />
      <RailButton testId="open-terminal" name="Terminal" icon="terminal" on={tool === "terminal"} keys={option("T")} click={() => toggleTool("terminal")} />
      {probe && <button type="button" data-testid="open-flood" aria-label="Terminal that prints without end" data-tip="Flood" disabled={isFull(screen)} onClick={openFlood}>F</button>}
    </nav>
  );
}
