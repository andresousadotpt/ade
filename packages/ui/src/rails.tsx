import { useSyncExternalStore } from "react";
import { getScreen, isFull, isMac, openFlood, subscribeScreen, toggleIssues, toggleList, toggleMarket, toggleSchedules, toggleServers, toggleSettings, toggleTool, toggleUsage, openCopies } from "./app.ts";
import { probe } from "./bench.ts";
import { Icon, type IconName } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { ProblemCards } from "./problem-card.tsx";
import { signWords } from "./problems.ts";
import { useProblems } from "./use-problems.ts";

type Item = { testId: string; name: string; icon: IconName; on?: boolean; keys?: [shown: string, aria: string]; click: () => void };

/** The name is for screen readers, and in a tooltip with its keys for everyone else. */
function RailButton({ testId, name, icon, on, keys, click }: Item) {
  return (
    <button
      type="button" data-testid={testId} aria-label={name} aria-pressed={on} aria-keyshortcuts={keys?.[1]}
      data-tip={keys ? `${name}  ${keys[0]}` : name} onClick={click}
    >
      <Icon name={icon} />
    </button>
  );
}

export function LeftRail() {
  const { list, creating, settings, servers, market, issues, schedules, usage } = useSyncExternalStore(subscribeScreen, getScreen);
  return (
    <nav className="rail left" aria-label="Places">
      <RailButton testId="rail-sessions" name="Sessions" icon="sessions" on={(list || creating) && !settings && !servers && !market && !issues && !schedules && !usage} click={toggleList} />
      <RailButton testId="rail-issues" name="Issues and reviews" icon="issue" on={issues !== undefined} click={toggleIssues} />
      <RailButton testId="rail-schedules" name="Schedules" icon="clock" on={schedules !== undefined} click={toggleSchedules} />
      <RailButton testId="rail-servers" name="Servers" icon="server" on={servers !== undefined} click={toggleServers} />
      <span className="rail-space" />
      <Problems />
      <RailButton testId="rail-usage" name="Usage" icon="chart" on={usage !== undefined} click={toggleUsage} />
      <RailButton testId="rail-market" name="Marketplace" icon="market" on={market !== undefined} click={toggleMarket} />
      <RailButton testId="rail-settings" name="Settings" icon="settings" on={settings !== undefined} click={toggleSettings} />
    </nav>
  );
}

/** Only while a server has a problem that the user did not dismiss. */
function Problems() {
  const found = useProblems();
  if (found.length === 0) return null;
  const urgent = found[0]!.problem.level === "urgent";
  return (
    <Menu button={<Icon name="alert" />} label={signWords(found)} tip={signWords(found)} testId="rail-problems" className={urgent ? "problem-sign is-urgent" : "problem-sign"} panel beside>
      {(close) => <ProblemCards found={found} openCopies={(server) => { close(); openCopies(server); }} />}
    </Menu>
  );
}

const option = (letter: string): [string, string] => [isMac ? `⌥${letter}` : `Alt+${letter}`, `Alt+${letter}`];

/** Tools for the session that is open. */
export function RightRail() {
  const screen = useSyncExternalStore(subscribeScreen, getScreen);
  const { tool, sessionId, creating, settings, servers, market, issues, schedules, usage } = screen;
  if (creating || settings || servers || market || issues || schedules || usage || sessionId === undefined) return null;
  return (
    <nav className="rail right" aria-label="Tools for this session">
      <RailButton testId="open-diff" name="Changes" icon="changes" on={tool === "changes"} keys={option("D")} click={() => toggleTool("changes")} />
      <RailButton testId="open-terminal" name="Terminal" icon="terminal" on={tool === "terminal"} keys={option("T")} click={() => toggleTool("terminal")} />
      <RailButton testId="open-files" name="Files" icon="file" on={tool === "files"} keys={option("F")} click={() => toggleTool("files")} />
      {probe && <button type="button" data-testid="open-flood" aria-label="Terminal that prints without end" data-tip="Flood" disabled={isFull(screen, screen.sessionId)} onClick={openFlood}>F</button>}
    </nav>
  );
}
