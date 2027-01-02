import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { getScreen, isFull, isMac, openFlood, subscribeScreen, toggleIssues, toggleList, toggleMarket, toggleSchedules, toggleServers, toggleSettings, toggleTool, toggleUsage, openCopies, type Screen } from "./app.ts";
import { agentsDot, familyOf, type Dot } from "./beside.ts";
import { probe } from "./bench.ts";
import { client, useServers } from "./core.ts";
import { Icon, type IconName } from "./icons.tsx";
import { newsWords, useInstalled } from "./installed.ts";
import { Menu } from "./menu.tsx";
import { ProblemCards } from "./problem-card.tsx";
import { signWords } from "./problems.ts";
import { useProblems } from "./use-problems.ts";

type Item = { testId: string; name: string; icon: IconName; on?: boolean; keys?: [shown: string, aria: string]; /** Only while it is closed. */ dot?: Dot; click: () => void };

/** The name is for screen readers, and in a tooltip with its keys for everyone else. */
function RailButton({ testId, name, icon, on, keys, dot, click }: Item) {
  return (
    <button
      type="button" data-testid={testId} aria-label={dot && !on ? `${name}, ${dot.words}` : name} aria-pressed={on} aria-keyshortcuts={keys?.[1]}
      data-tip={keys ? `${name}  ${keys[0]}` : name} onClick={click}
    >
      <Icon name={icon} />
      {dot && !on && <i className={`rail-dot ${dot.tone}`} data-testid={`${testId}-dot`} />}
    </button>
  );
}

export function LeftRail() {
  const { list, creating, settings, servers, market, issues, schedules, usage } = useSyncExternalStore(subscribeScreen, getScreen);
  const news = newsWords(useInstalled());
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
      <RailButton testId="rail-settings" name="Settings" icon="settings" on={settings !== undefined} dot={news ? { tone: "info", words: news } : undefined} click={toggleSettings} />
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
  const { tool, sessionId, creating, compare, settings, servers, market, issues, schedules, usage } = screen;
  if (creating || compare !== undefined || settings || servers || market || issues || schedules || usage || sessionId === undefined) return null;
  return <Tools sessionId={sessionId} tool={tool} screen={screen} />;
}

function Tools({ sessionId, tool, screen }: { sessionId: string; tool: Screen["tool"]; screen: Screen }) {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const known = useServers();
  const agents = useMemo(() => agentsDot(sessionId, familyOf(sessionId, sessions, known)), [sessionId, sessions, known]);
  const runs = useSyncExternalStore(client.onFrame, () => screen.terminals.some((shell) => shell.sessionId === sessionId && client.of(sessionId).terminals.command(shell.id) !== null));
  const answers = useSyncExternalStore(client.subscribeSessions, () => client.side(sessionId)?.status === "running");
  const names = useNamesShown();
  return (
    <nav className="rail right" aria-label="Tools for this session" data-names={names || undefined}>
      <RailButton testId="open-diff" name="Changes" icon="changes" on={tool === "changes"} keys={option("D")} click={() => toggleTool("changes")} />
      <RailButton testId="open-terminal" name="Terminal" icon="terminal" on={tool === "terminal"} keys={option("T")} dot={runs ? { tone: "info", words: "a program runs" } : undefined} click={() => toggleTool("terminal")} />
      <RailButton testId="open-files" name="Files" icon="file" on={tool === "files"} keys={option("F")} click={() => toggleTool("files")} />
      <RailButton testId="open-browser" name="Browser" icon="web" on={tool === "browser"} keys={option("B")} click={() => toggleTool("browser")} />
      <RailButton testId="open-agents" name="Agents" icon="bot" on={tool === "agents"} keys={option("A")} dot={agents} click={() => toggleTool("agents")} />
      <RailButton testId="open-side" name="Side chat" icon="sessions" on={tool === "side"} keys={option("S")} dot={answers ? { tone: "info", words: "it answers" } : undefined} click={() => toggleTool("side")} />
      {probe && <button type="button" data-testid="open-flood" aria-label="Terminal that prints without end" data-tip="Flood" disabled={isFull(screen, screen.sessionId)} onClick={openFlood}>F</button>}
    </nav>
  );
}

const HELD = 400;
/** True while somebody holds Option and presses nothing else. */
function useNamesShown(): boolean {
  const [held, setHeld] = useState(false);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const away = () => {
      clearTimeout(timer);
      setHeld(false);
    };
    const down = (event: KeyboardEvent) => {
      if (event.key === "Alt" && event.repeat) return;
      away();
      if (event.key === "Alt" && !event.metaKey && !event.ctrlKey && !event.shiftKey) timer = setTimeout(() => setHeld(true), HELD);
    };
    window.addEventListener("keydown", down, true);
    for (const name of ["keyup", "blur", "pointerdown"]) window.addEventListener(name, away, true);
    return () => {
      clearTimeout(timer);
      window.removeEventListener("keydown", down, true);
      for (const name of ["keyup", "blur", "pointerdown"]) window.removeEventListener(name, away, true);
    };
  }, []);
  return held;
}
