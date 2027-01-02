import type { ProjectFolder, Session } from "@ade/client";
import { serverOf } from "@ade/client";
import { useEffect, useMemo, useState, useSyncExternalStore, type ReactNode } from "react";
import {
  getScreen, isCovered, isFull, isMac, newSessionForm, newSessionOn, nextThatWaits, openAdd, openFind, openMarket, openRequest, openServers, openSession, openSettings, openSnooze, openWatch, showIssues, showSchedules, showUsage, subscribeScreen, toggleTool,
} from "./app.ts";
import { click, openOf } from "./command-menu.tsx";
import { copyText } from "./copy.ts";
import { client, entry, useServers } from "./core.ts";
import type { Thing } from "./everything-words.ts";
import { Icon, type IconName } from "./icons.tsx";
import { numberName } from "./issue-lists.ts";
import { shown } from "./page.tsx";
import { requestWords } from "./proposal-words.ts";
import { serverName, STATES } from "./server-words.ts";
import { badge, canSettle, canSnooze } from "./session-list.ts";
import type { Page } from "./settings.tsx";
import type { Tool } from "./tools.ts";
import { useCommands } from "./use-commands.ts";
import { canWatch, requestOf, watchOf } from "./watch-words.ts";
import { accountsFor, useWatches } from "./watches.ts";

// What the field for everything can find and do.

/** `keys`: what does the same without the field. `to`: where the cursor goes, if not back. */
export type Item = Thing & { icon: ReactNode; keys?: string; session?: Session; to?: "chat"; /** A computer reads `about`. */ code?: true; click: () => void };

export function Badge({ project }: { project: string }) {
  const { letters, colour } = badge(project);
  return <span className={`badge colour-${colour}`} aria-hidden>{letters}</span>;
}

/** `name` is the one of its server. */
export const sessionItem = (session: Session, name: string): Item => ({
  id: `session ${session.id}`, group: "sessions", name: session.title, about: [session.project, name, ...(session.several && session.model ? [session.model] : [])].join(", "), words: session.branch ?? "",
  icon: <Badge project={session.project} />, session, to: "chat", click: () => openSession(session.id),
});

const key = (mac: string, other: string) => (isMac ? mac : other);
type Command = [id: string, name: string, icon: IconName, click: () => void, more?: Partial<Item>];
const TOOLS: [Tool, string, IconName, letter: string][] = [["changes", "Changes", "changes", "D"], ["terminal", "Terminal", "terminal", "T"], ["files", "Files", "file", "F"], ["browser", "Browser", "web", "B"], ["agents", "Agents", "bot", "A"], ["side", "Side chat", "sessions", "S"]];

/** What the menus and the keys do now. */
export function useCommandItems(): Item[] {
  const screen = useSyncExternalStore(subscribeScreen, getScreen);
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const session = isCovered() ? undefined : sessions.find(({ id }) => id === screen.sessionId);
  const id = session?.id ?? "";
  const connected = useSyncExternalStore(client.subscribeConnected, () => client.isConnected(id));
  const waits = useSyncExternalStore(client.subscribeRequests, () => id !== "" && client.waiting(id).messages.length > 0);
  const ended = useSyncExternalStore(client.onFrame, () => id !== "" && client.turnEnded(id));
  const { watches, accounts } = useWatches();
  const hasCommands = session !== undefined && connected && session.live && session.folder !== null && !session.link;
  const { known } = useCommands(serverOf(id), hasCommands ? { session: id } : undefined);

  const commands: Command[] = [["new", "New session", "plus", newSessionForm, { keys: key("⌘N", "Ctrl+N") }]];
  const next = nextThatWaits();
  if (next !== undefined && next !== id) commands.push(["next", "Next session that needs you", "alert", () => openSession(next), { keys: key("⌘⇧A", "Ctrl+Shift+A"), to: "chat" }]);
  if (session) {
    const { title, folder, settled, live } = session;
    const of: Partial<Item> = { about: title };
    if (session.status !== "done" && live && connected) commands.push(["stop", "Stop this session", "stop", () => client.stopTurn(id), of]);
    for (const [tool, name, icon, letter] of TOOLS) if (screen.tool !== tool) commands.push([tool, name, icon, () => toggleTool(tool), { keys: key(`⌥${letter}`, `Alt+${letter}`) }]);
    commands.push(["find", "Find in session", "search", () => openFind(), { keys: key("⌘F", "Ctrl+F") }]);
    if (live && session.changes) commands.push(["request", requestWords(session), "request", () => openRequest({ sessionId: id }), of]);
    const request = canWatch(session) ? requestOf(session) : undefined;
    if (request && accountsFor(request, accounts).length > 0) {
      const watch = watchOf(watches, id, client.servers());
      if (!(watch?.ended === null && watch.item.number === request.number && watch.item.project === request.project)) commands.push(["watch", `Watch ${numberName(request)}`, "request", () => openWatch(id), of]);
    }
    if (connected && canSnooze(session)) commands.push(session.snoozed ? ["wake", "Wake this session", "clock", () => void client.snooze(id, null), of] : ["snooze", "Snooze this session", "clock", () => openSnooze(id), of]);
    if (connected && canSettle(session, waits, ended)) commands.push(["settle", settled ? "Move this session out of Settled" : "Settle this session", "check", () => void client.settle(id, !settled), of]);
    if (live && !session.link && !session.asker) commands.push(["setup", "Save as a setup", "bookmark", () => entry.saveSetup?.(id), of]);
    if (folder) commands.push(["copy", "Copy folder path", "copy", () => void copyText(folder), { about: folder, code: true }]);
    const full = isFull(screen, id);
    for (const command of known?.commands ?? []) {
      if (command.when !== "button" || (full && command.allowed)) continue;
      commands.push([`run ${command.id}`, command.name, "play", () => click(id, command), { about: command.allowed ? command.command : `Needs your yes: ${command.command}`, code: true, words: "run command" }]);
    }
    if (known) commands.push(["edit-commands", "Edit commands", "tool", () => openOf(id), { about: session.project, words: "buttons project run" }]);
  }
  commands.push(["add", "Add a server", "server", () => openAdd("choose"), { words: "computer machine" }]);
  return commands.map(([name, words, icon, click, more]): Item => ({ id: `command ${name}`, group: "commands", name: words, about: "", icon: <Icon name={icon} />, click, ...more }));
}

const PAGES: [name: string, about: string, icon: IconName, click: () => void][] = [
  ["Issues and reviews", "github gitlab pull requests", "issue", () => showIssues({ view: "assigned", open: undefined })],
  ["Schedules", "runs", "clock", () => showSchedules({ view: "all", open: undefined })],
  ["Servers", "computers machines", "server", () => openServers("all")],
  ["Links between servers", "map permissions access", "link", () => openServers("map")],
  ["Shared settings", "backup restore recovery kit sync", "sync", () => openServers("shared")],
  ["Environment variables", "secret secrets key token password .env", "key", () => openServers("environment")],
  ["Usage", "tokens cost limits", "chart", () => showUsage({ server: undefined, year: undefined, days: 30 })],
  ["Marketplace", "apps tools mcp", "market", () => openMarket("apps")],
  ["Agents of the Marketplace", "install", "bot", () => openMarket("agents")],
];
const pages = PAGES.map(([name, words, icon, click]): Item => ({ id: `page ${name}`, group: "pages", name, about: "", words, icon: <Icon name={icon} />, click }));

/** What each server said the last time, so that the field has it at once. */
let folders: Readonly<Record<string, ProjectFolder[]>> = {};
function useProjectItems(): Item[] {
  const servers = useServers();
  const [all, setAll] = useState(folders);
  const ready = servers.filter(({ state }) => state === "ready");
  const keys = ready.map(({ key }) => key).join(" ");
  useEffect(() => {
    let on = true;
    for (const key of keys.split(" ")) {
      client.server(key)?.projects().then((found) => {
        folders = { ...folders, [key]: found };
        if (on) setAll(folders);
      }, () => {});
    }
    return () => void (on = false);
  }, [keys]);
  return useMemo(() => ready.flatMap(({ key, name }) => (all[key] ?? []).map((project): Item => ({
    id: `project ${key} ${project.path}`, group: "projects", name: project.name, about: serverName({ name }), words: project.path, icon: <Badge project={project.name} />, click: () => newSessionOn(key, project.path),
  }))), [servers, all]);
}

/** Keys can't be changed yet, and the commands show them. */
const NOT_HERE: ReadonlySet<string> = new Set(["shortcuts"]);
export const settingItems = (all: readonly Page[]): Item[] => all.flatMap(({ id, name, about, icon, rows }): Item[] => [
  { id: `settings ${id}`, group: "pages", name, about: "Settings", words: about, icon: <Icon name={icon} />, click: () => openSettings(id) },
  ...(NOT_HERE.has(id) ? [] : rows.map((row): Item => ({ id: `setting ${id} ${row.id}`, group: "settings", name: row.name, about: name, words: `${row.about} ${row.words ?? ""}`, icon: row.icon, click: () => openSettings(id, row.id) }))),
]);

/** Everything that has a name, without the commands. */
export function useNamed(settings: readonly Item[]): Item[] {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const servers = useServers();
  const projects = useProjectItems();
  return useMemo(() => {
    const names = new Map(servers.map((server) => [server.key, serverName(server)]));
    return [
      ...[...sessions].sort((a, b) => b.statusAt - a.statusAt).map((session) => sessionItem(session, names.get(serverOf(session.id)) ?? "")),
      ...projects,
      ...servers.map(({ key, name, state }): Item => ({ id: `server ${key}`, group: "servers", name: shown(name), about: STATES[state].words, words: "server computer machine", icon: <Icon name={key === "" ? "laptop" : "server"} />, click: () => openServers({ server: key }) })),
      ...pages,
      ...settings,
    ];
  }, [sessions, servers, projects, settings]);
}
