import { createElement, type ComponentType } from "react";
import { installBench } from "./bench.ts";
import { NotLetIn, serverOf } from "@ade/client";
import { client, entry, forgetSession, list, showSession, updateList } from "./core.ts";
import { changeServer, forgetChoices, newSession } from "./drafts.ts";
import { uploadAgain } from "./attachments.ts";
import { leavePage } from "./shown-pages.ts";
import type { App } from "./apps.ts";
import type { Item, View } from "./issue-lists.ts";
import { commandFor } from "./keys.ts";
import { measureText, setMetrics } from "./metrics.ts";
import { pageLinks } from "./page-address.ts";
import { places } from "./page-places.ts";
import type { OwnRow } from "./back-dialog.tsx";
import { watchForNotices } from "./news.ts";
import { nextWaiting } from "./session-list.ts";
import { foldHelpers } from "./helper-words.ts";
import type { PageId } from "./settings-pages.ts";
import { getSetup, runsHere, saveStep } from "./role.ts";
import { openFormOf } from "./setups.ts";
import { startKnowing } from "./cut-offs.ts";
import { startSync } from "./synced.ts";
import { showTextSize } from "./text-size.ts";
import { CommandMenu } from "./command-menu.tsx";
import { EditFrom } from "./edit-from.tsx";
import { WatchItem, WatchStrip } from "./watch.tsx";
import { ToolLogo } from "./tool-logo.tsx";
import { forgetTools, rememberTool, toolOf, type Tool } from "./tools.ts";

// The desktop app: its screens, and when they open.

entry.endpoint = () => window.ade!.connection();
entry.other = async (machine) => {
  const found = await window.ade!.server(machine);
  if ("refused" in found) throw new NotLetIn();
  return found;
};
entry.signIn = (agent, sessionId) => openSignIn(agent, { sessionId });
entry.openFile = (sessionId, path, line) => openFile(sessionId, path, line);
entry.openSession = (sessionId) => openSession(sessionId);
entry.saveSetup = (sessionId) => void saveSetup(sessionId);
entry.openRequest = (request) => openRequest(request);
entry.editFrom = (view, row) => createElement(EditFrom, { view, row });
entry.watchItem = (sessionId, close) => createElement(WatchItem, { sessionId, close });
entry.watchStrip = (sessionId) => createElement(WatchStrip, { key: `watch-${sessionId}`, sessionId });
entry.commands = (sessionId) => createElement(CommandMenu, { key: sessionId, sessionId });
entry.openSchedule = (server, id) => showSchedules({ view: "all", open: { server, id } });
entry.addAgent = () => openMarket("agents");
entry.toolLogo = (sessionId, account, name) => createElement(ToolLogo, { server: serverOf(sessionId), account, name });
entry.seeChanges = () => withPanels(() => showTool("changes"));

/** A sign-in dialog. The session is the one that waits for it, if there is one. */
export type SignInScreen = { agent: string; sessionId: string | undefined; /** By its key. */ server: string };
/** A page of Servers: all of them, what they share, their variables, the map, a link on it, or one server by its key. */
export type ServersPage = "all" | "map" | "shared" | "environment" | { server: string; /** Shows its separate copies. Another number for each time the user asks. */ copies?: number } | { link: string };
/** A page of Marketplace: all apps, all agents, an app that ADE has itself, a connected one on a server, by its key, one of the registry, or the apps of a category. */
export type MarketPage = "apps" | "agents" | App["id"] | { server: string; app: string } | { entry: string } | { category: string };
/** A list of Issues and reviews, and the item that is open in it. */
export type IssuesPage = { view: View; open: Item | undefined };
/** Without a server, all of them together. `year`: that year in review, and always of all servers. */
export type UsagePage = { server: string | undefined; year: number | undefined; days: 1 | 7 | 30 | 90 };
/** A list of Schedules, and the one that is open in it, with the key of its server. */
export type SchedulesPage = { view: "all" | "needs_you" | "paused" | { server: string }; open: { server: string; id: string } | undefined };
/** The dialog that makes a pull request of a session. `proposal`: the row with the words of the agent. */
export type RequestScreen = { sessionId: string; proposal?: string };
/** The commands of a project, by one of its folders or sessions. `server`: its key. */
export type CommandsScreen = { server: string; of: { folder: string } | { session: string } };
/** The message that the user goes back to. */
export type BackScreen = { sessionId: string; row: OwnRow };
export type Screen = {
  signIn: SignInScreen | undefined;
  /** The agent of the last sign-in from the form that succeeded. */
  signedIn: { agent: string; server: string } | undefined;
  sessionId: string | undefined;
  creating: boolean;
  /** The list of sessions is on screen. */
  list: boolean;
  /** What is open beside the chat of this session. */
  tool: Tool | undefined;
  /** How often the user asked to find text in this session, or 0 when the bar is closed. */
  find: number;
  /** What the bar looks for first, and in which row. */
  findFor: FindFor | undefined;
  /** The open page of Settings, which stands in front of everything else. */
  settings: PageId | undefined;
  /** The setting that the user looked for. Another object for each time. */
  setting: { id: string } | undefined;
  /** The open page of Servers, in the same place. Never together with Settings. */
  servers: ServersPage | undefined;
  /** The open page of Marketplace, in the same place. Never together with the two above. */
  market: MarketPage | undefined;
  /** Whose agents the page of the agents shows first. */
  marketServer: string | undefined;
  /** The open page of Issues and reviews, in the same place. Never together with the three above. */
  issues: IssuesPage | undefined;
  /** The open page of Schedules, in the same place. Never together with the four above. */
  schedules: SchedulesPage | undefined;
  /** The open page of Usage, in the same place. Never together with the five above. */
  usage: UsagePage | undefined;
  request: RequestScreen | undefined;
  /** The session for which ADE should watch a request. */
  watch: string | undefined;
  /** The dialog before an earlier message is edited. */
  back: BackScreen | undefined;
  /** The sessions with the same task that stand side by side, by the id of their group. Never together with a page. */
  compare: string | undefined;
  /** The session for which the dialog asks until when it is out of the way. */
  snooze: string | undefined;
  /** The field for everything is open. */
  everything: boolean;
  /** The dialog with the commands of a project. */
  commands: CommandsScreen | undefined;
  /** The dialog that adds a server, and where it begins. It stays when the page under it changes. */
  adding: AddStep | undefined;
  /** The file that is open in the files of each session. */
  files: Record<string, OpenFile>;
  /** Another number for each link that opens in the browser beside the chat. */
  pageTurn: number;
  /** Of all sessions and servers. Those that are not in front are hidden and keep running. */
  terminals: Shell[];
  /** The terminal in front, by what it belongs to. */
  front: Record<string, number>;
};
export type FindFor = { text: string; row: number };
export type AddStep = "choose" | "install" | "join";
export type OpenFile = { path: string; /** Where to start reading. */ line: number | undefined };
/** `sessionId` is the session that it belongs to, or a server as `ownerOf()` says it. */
export type Shell = { id: number; sessionId: string; flood: boolean; /** The button that it was opened for. */ command?: string };
/** For each session, and for the connection. */
const MAX_TERMINALS = { session: 4, all: 16 };
const LAST_SESSION = "ade:last-session";

// Which screens are open. Changes wait for the next frame, like everything else.

/** No page stands in front of the session. */
const NO_PAGE = { settings: undefined, setting: undefined, servers: undefined, market: undefined, issues: undefined, schedules: undefined, usage: undefined, compare: undefined } as const;

let screen: Screen = { signIn: undefined, signedIn: undefined, sessionId: undefined, creating: false, list: true, tool: undefined, find: 0, findFor: undefined, settings: undefined, setting: undefined, servers: undefined, market: undefined, marketServer: undefined, issues: undefined, schedules: undefined, usage: undefined, request: undefined, watch: undefined, back: undefined, compare: undefined, snooze: undefined, everything: false, commands: undefined, adding: undefined, files: {}, pageTurn: 0, terminals: [], front: {} };
let nextScreen = screen;
const screenListeners = new Set<() => void>();
export const getScreen = (): Screen => screen;
export const subscribeScreen = (listener: () => void) => {
  screenListeners.add(listener);
  return () => void screenListeners.delete(listener);
};
function change(part: Partial<Screen>): void {
  nextScreen = { ...nextScreen, ...part };
  client.requestFrame();
}

/** What stands in the place of the app: what this computer does, its first task, or that no computer runs agents. */
export type FirstScreen = "role" | "ready" | "none";
export function firstScreen(): FirstScreen | undefined {
  const { role, step } = getSetup();
  if (role === null || step === "role") return "role";
  if (role === "server") return step === "start" ? "ready" : undefined;
  return client.servers().length === 0 ? "none" : undefined;
}

export function openSession(sessionId: string): void {
  showSession(sessionId);
  localStorage.setItem(LAST_SESSION, sessionId);
  const tool = isNarrow() && nextScreen.list ? undefined : toolOf(sessionId);
  change({ sessionId, creating: false, ...NO_PAGE, tool, ...(nextScreen.sessionId === sessionId ? {} : { find: 0 }) });
  // Nothing waits for the panel. It appears when it is here.
  if (tool === "files") withPart("Files", () => change({}));
  else if (tool) withPanels(() => change({}));
}

export const nextThatWaits = (): string | undefined => nextWaiting(foldHelpers(client.sessions(), client.servers()).sessions, nextScreen.creating ? undefined : nextScreen.sessionId);

/** The program's keys. They do nothing while a dialog is open. */
function keyDown(event: KeyboardEvent): void {
  if (event.isComposing || event.repeat || document.querySelector("dialog[open]") || firstScreen()) return;
  const on = (places: string) => (event.target as Element | null)?.closest?.(places) != null;
  const shell = on(".pty");
  const command = commandFor(event, isMac, shell || on("input, textarea, select, [contenteditable]"), shell);
  if (!command) return;
  event.preventDefault();
  if (command === "new") return newSessionForm();
  if (command === "find") return openFind();
  if (command === "everything") return openEverything();
  if (command === "next") {
    const next = nextThatWaits();
    if (next !== undefined) openSession(next);
    return;
  }
  toggleTool(command);
}

export const isMac = navigator.userAgent.includes("Mac");
export const computer = isMac ? "This Mac" : "This computer";

let askedCopies = 0;
/** The page of a server, with its separate copies. */
export const openCopies = (server: string): void => openServers({ server, copies: ++askedCopies });
export const openServers = (page: ServersPage): void => withPart("Servers", () => change({ ...NO_PAGE, servers: page }));
export const closeServers = (): void => change({ servers: undefined });
export const toggleServers = (): void => (nextScreen.servers ? closeServers() : openServers("all"));

/** `server`: whose agents the page shows first. */
export const openMarket = (page: MarketPage, server?: string): void => withPart("Market", () => change({ ...NO_PAGE, market: page, marketServer: server }));
export const closeMarket = (): void => change({ market: undefined });
export const toggleMarket = (): void => (nextScreen.market ? closeMarket() : openMarket("apps"));

/** The list and the item that were open the last time. */
let lastIssues: IssuesPage = { view: "assigned", open: undefined };
export const showIssues = (page: IssuesPage): void => withPart("Issues", () => {
  lastIssues = page;
  change({ ...NO_PAGE, issues: page });
});
export const closeIssues = (): void => change({ issues: undefined });
export const toggleIssues = (): void => (nextScreen.issues ? closeIssues() : showIssues(lastIssues));

let lastSchedules: SchedulesPage = { view: "all", open: undefined };
export const showSchedules = (page: SchedulesPage): void => withPart("Schedules", () => {
  lastSchedules = page;
  change({ ...NO_PAGE, schedules: page });
});
export const closeSchedules = (): void => change({ schedules: undefined });
export const toggleSchedules = (): void => (nextScreen.schedules ? closeSchedules() : showSchedules(lastSchedules));

let lastUsage: UsagePage = { server: undefined, year: undefined, days: 30 };
export const showUsage = (page: UsagePage): void => withPart("Usage", () => {
  lastUsage = page;
  change({ ...NO_PAGE, usage: page });
});
export const closeUsage = (): void => change({ usage: undefined });
export const toggleUsage = (): void => (nextScreen.usage ? closeUsage() : showUsage(lastUsage));

/** Shows what would be pushed and made. Nothing of it happens before a click in there. */
export const openRequest = (request: RequestScreen): void => withPart("Request", () => change({ request }));
export const openCommands = (commands: CommandsScreen): void => withPart("Commands", () => change({ commands }));
export const closeCommands = (): void => change({ commands: undefined });
export const closeRequest = (): void => change({ request: undefined });
export const openWatch = (watch: string): void => withPart("Watch", () => change({ watch }));
export const openBack = (back: BackScreen): void => withPart("Back", () => change({ back }));
export const closeBack = (): void => change({ back: undefined });
export const closeWatch = (): void => change({ watch: undefined });

export const openCompare = (compare: string): void => withPart("Compare", () => change({ ...NO_PAGE, creating: false, compare }));
/** The chat of this session, with its changes beside it. */
export function openChanges(sessionId: string): void {
  openSession(sessionId);
  withPanels(() => showTool("changes"));
}

export const openSnooze = (snooze: string): void => change({ snooze });
export const closeSnooze = (): void => change({ snooze: undefined });
export const openEverything = (): void => withPart("Everything", () => change({ everything: true }));
export const closeEverything = (): void => change({ everything: false });

export const openAdd = (step: AddStep): void => withPart("AddServer", () => change({ adding: step }));
export const closeAdd = (): void => change({ adding: undefined });

/** A small window has no room for the list, the chat and a tool together. */
const isNarrow = () => innerWidth < 1_000;
/** The list went away for a tool, so it comes back after it. */
let madeRoom = false;

/** From Settings and the form, this goes back to what was there before. */
export function toggleList(): void {
  if (nextScreen.settings || nextScreen.servers || nextScreen.market || nextScreen.issues || nextScreen.schedules || nextScreen.usage) change({ ...NO_PAGE, list: true, tool: isNarrow() ? undefined : nextScreen.tool });
  else if (nextScreen.creating && nextScreen.sessionId !== undefined) change({ creating: false, list: true });
  else if (nextScreen.list) change({ list: false });
  else change({ list: true, tool: isNarrow() ? undefined : nextScreen.tool });
  madeRoom = false;
}

export const newSessionForm = (): void => change({ ...NO_PAGE, creating: true });
async function saveSetup(sessionId: string): Promise<void> {
  const session = client.sessions().find(({ id }) => id === sessionId);
  const server = client.server(serverOf(sessionId)) && client.servers().find(({ key }) => key === serverOf(sessionId));
  if (!session || !server) return;
  await openFormOf(session, server);
  newSessionForm();
}
export function newSessionOn(server: string, folder?: string): void {
  if (newSession.server !== server) {
    changeServer(server);
    uploadAgain();
  }
  if (folder !== undefined) newSession.folder = folder;
  newSessionForm();
}
let example = "";
/** With an example of an app. What the user has typed stays. */
export function newSessionWith(server: string, text: string): void {
  const typed = newSession.text.trim();
  newSession.text = typed === "" || typed === example ? text : `${typed}\n\n${text}`;
  example = text;
  newSessionOn(server);
}
export const closeNewSession = (): void => change({ creating: false });

/**
 * Panels are not needed for the first screen, so they load when the page has nothing to do.
 * React's lazy() is no help: it holds a panel back for 300 ms when it appears for the first time.
 */
export const panels: { SideChat?: ComponentType<{ sessionId: string }>; Browser?: ComponentType<{ sessionId: string }>; Agents?: ComponentType<{ sessionId: string }>; Diff?: ComponentType<{ sessionId: string }>; Terminals?: ComponentType<{ sessionId: string | undefined; shown: boolean }>; SignIn?: ComponentType<SignInScreen>; Files?: ComponentType<{ sessionId: string }>; Settings?: ComponentType<{ page: PageId; setting: Screen["setting"] }>; Servers?: ComponentType<{ page: ServersPage }>; Market?: ComponentType<{ page: MarketPage }>; Issues?: ComponentType<{ page: IssuesPage }>; Schedules?: ComponentType<{ page: SchedulesPage }>; Usage?: ComponentType<{ page: UsagePage }>; Request?: ComponentType<RequestScreen & { close: () => void }>; Watch?: ComponentType<{ sessionId: string; close: () => void }>; Compare?: ComponentType<{ group: string }>; Back?: ComponentType<BackScreen & { close: () => void }>; Commands?: ComponentType<CommandsScreen & { close: () => void }>; FindBar?: ComponentType<{ sessionId: string; asked: number; first: FindFor | undefined }>; Everything?: ComponentType; FirstRun?: ComponentType<{ screen: FirstScreen }>; AddServer?: ComponentType<{ first: AddStep; close: () => void }> } = {};
let loading: Promise<void> | undefined;
export function loadPanels(): Promise<void> {
  loading ??= Promise.all([import("./agents.tsx"), import("./diff.tsx"), import("./terminals.tsx"), import("./sign-in.tsx"), import("./side-chat.tsx")]).then(([agents, diff, terminals, signIn, sideChat]) => {
    panels.Agents = agents.default;
    panels.Diff = diff.default;
    panels.Terminals = terminals.default;
    panels.SignIn = signIn.default;
    panels.SideChat = sideChat.default;
  });
  return loading;
}
/** Runs `open` at once when the panels are here, and otherwise as soon as they are. */
function withPanels(open: () => void): void {
  if (panels.Diff) open();
  else void loadPanels().then(open);
}

/** These load only when they are opened. */
const parts = {
  Back: async () => { panels.Back = (await import("./back-dialog.tsx")).default; },
  Compare: async () => { panels.Compare = (await import("./several-page.tsx")).default; },
  AddServer: async () => { panels.AddServer = (await import("./add-server.tsx")).AddServer; },
  Commands: async () => { panels.Commands = (await import("./commands-dialog.tsx")).default; },
  Everything: async () => { panels.Everything = (await import("./everything.tsx")).default; },
  FirstRun: async () => { panels.FirstRun = (await import("./first-run.tsx")).default; },
  Browser: async () => { panels.Browser = (await import("./browser.tsx")).default; },
  Files: async () => { panels.Files = (await import("./files.tsx")).default; },
  FindBar: async () => { panels.FindBar = (await import("./find-bar.tsx")).FindBar; },
  Issues: async () => { panels.Issues = (await import("./issues.tsx")).default; },
  Request: async () => { panels.Request = (await import("./request-dialog.tsx")).default; },
  Market: async () => { panels.Market = (await import("./market.tsx")).default; },
  Schedules: async () => { panels.Schedules = (await import("./schedules.tsx")).default; },
  Servers: async () => { panels.Servers = (await import("./servers.tsx")).default; },
  Settings: async () => { panels.Settings = (await import("./settings.tsx")).default; },
  Usage: async () => { panels.Usage = (await import("./usage.tsx")).default; },
  Watch: async () => { panels.Watch = (await import("./watch-dialog.tsx")).default; },
};
/** What should be there at once when somebody asks for it. */
export const loadAhead = (): Promise<unknown> => loadPanels().then(parts.Everything);
function withPart(name: keyof typeof parts, open: () => void): void {
  if (panels[name]) open();
  else void parts[name]().then(open);
}

/** The session is not on screen, so its tools are not either. */
export const isCovered = () => nextScreen.creating || nextScreen.compare !== undefined || nextScreen.settings !== undefined || nextScreen.servers !== undefined || nextScreen.market !== undefined || nextScreen.issues !== undefined || nextScreen.schedules !== undefined || nextScreen.usage !== undefined || firstScreen() !== undefined;

function showTool(tool: Tool | undefined): void {
  const { sessionId } = nextScreen;
  if (sessionId === undefined || isCovered()) return;
  rememberTool(sessionId, tool);
  if (tool && nextScreen.list && isNarrow()) madeRoom = true;
  else if (!tool && madeRoom) madeRoom = false;
  else return change({ tool });
  change({ tool, list: !madeRoom });
}
/** A click on the open tool closes it. An empty terminal panel would be no use, so it starts with a shell. */
export function toggleTool(tool: Tool): void {
  if (tool === "files") withPart("Files", () => flipTool(tool));
  else if (tool === "browser") withPart("Browser", () => flipTool(tool));
  else withPanels(() => flipTool(tool));
}
function flipTool(tool: Tool): void {
  if (isCovered()) return;
  const open = nextScreen.tool !== tool;
  showTool(open ? tool : undefined);
  if (open && tool === "terminal" && !nextScreen.terminals.some((t) => t.sessionId === nextScreen.sessionId)) addTerminal(false);
}

export const openFind = (findFor?: FindFor): void => withPart("FindBar", () => {
  if (!isCovered() && nextScreen.sessionId !== undefined) change({ find: nextScreen.find + 1, findFor });
});
/** Shows something that was said there. */
export function openSaid(sessionId: string, said: FindFor): void {
  openSession(sessionId);
  openFind(said);
}
export const closeFind = (): void => change({ find: 0 });

/** Shows a file of this session beside its chat. The path is relative to its folder. */
export const openFile = (from: string, path: string, line?: number): void => withPart("Files", () => {
  // A side chat works in the folder of its session, which is the one on screen.
  const chat = client.session(from);
  const sessionId = (chat?.side && chat.asker) || from;
  if (nextScreen.sessionId !== sessionId) return;
  change({ files: { ...nextScreen.files, [sessionId]: { path, line } } });
  showTool("files");
});
/** Shows a page that runs on the server of the session on screen, beside its chat. */
pageLinks.open = (address) => withPart("Browser", () => {
  const { sessionId, pageTurn } = nextScreen;
  if (sessionId === undefined || isCovered()) return;
  places.set(sessionId, address);
  change({ pageTurn: pageTurn + 1 });
  showTool("browser");
});
/** False when none was open. The screen can still show one then, until the next frame. */
export function closeFile(sessionId: string): boolean {
  const { [sessionId]: file, ...files } = nextScreen.files;
  if (file) change({ files });
  return file !== undefined;
}

/** `setting`: the id of a row on that page. */
export const openSettings = (page: PageId, setting?: string): void => withPart("Settings", () => change({ ...NO_PAGE, settings: page, setting: setting === undefined ? undefined : { id: setting } }));
export const closeSettings = (): void => change({ settings: undefined });
export const toggleSettings = (): void => (nextScreen.settings ? closeSettings() : openSettings("computer"));

/** For the speed test: a terminal that prints without end. */
export const openFlood = (): void => withPanels(() => {
  showTool("terminal");
  addTerminal(true);
});
export const isFull = ({ terminals }: Screen, sessionId: string | undefined): boolean =>
  terminals.length >= MAX_TERMINALS.all || terminals.filter((t) => t.sessionId === sessionId).length >= MAX_TERMINALS.session;

/** Runs a button of the project in a new tab. */
export const runCommand = (sessionId: string, command: string): void => withPanels(() => {
  if (sessionId !== nextScreen.sessionId) return;
  addTerminal(false, sessionId, command);
  showTool("terminal");
});
export function addTerminal(flood: boolean, sessionId = nextScreen.sessionId, command?: string): void {
  const { terminals, front } = nextScreen;
  if (sessionId === undefined || isFull(nextScreen, sessionId)) return;
  const id = client.of(sessionId).terminals.nextId();
  change({ terminals: [...terminals, { id, sessionId, flood, ...(command === undefined ? {} : { command }) }], front: { ...front, [sessionId]: id } });
}
export const pickTerminal = (sessionId: string, id: number): void => change({ front: { ...nextScreen.front, [sessionId]: id } });
export function closeTerminal({ id, sessionId }: Shell): void {
  const terminals = nextScreen.terminals.filter((t) => t.id !== id);
  const left = terminals.filter((t) => t.sessionId === sessionId);
  const { [sessionId]: front, ...others } = nextScreen.front;
  if (left.length === 0) {
    change({ terminals, front: others });
    // The one of a server is beside its page for as long as there is one.
    if (sessionId === nextScreen.sessionId) showTool(undefined);
  } else change({ terminals, front: front === id ? { ...others, [sessionId]: left.at(-1)!.id } : nextScreen.front });
}

/** What the terminals of a server itself belong to. `serverOf()` reads it like the id of a session, and no session has it. */
export const ownerOf = (server: string): string => (server === "" ? "" : `${server}~`);
/** A shell in the home folder there. It is beside the page of the server, and goes on when that page closes. */
export const openServerTerminal = (server: string): void => withPanels(() => {
  const owner = ownerOf(server);
  const id = nextScreen.front[owner];
  if (id === undefined) addTerminal(false, owner);
  else requestAnimationFrame(() => document.querySelector<HTMLElement>(`[data-testid="terminal-${id}"] textarea`)?.focus());
});

export { agentName } from "./core.ts";

/** Only for a click of the user: this starts the agent on the server. */
export const openSignIn = (agent: string, { sessionId, server = serverOf(sessionId ?? "") }: { sessionId?: string; server?: string } = {}): void => withPanels(() => {
  if (nextScreen.signIn) return;
  client.server(server)?.signIns.open(agent);
  change({ signIn: { agent, sessionId, server }, signedIn: undefined });
});
export function closeSignIn(): void {
  const { signIn } = nextScreen;
  if (signIn) client.server(signIn.server)?.signIns.close(signIn.agent);
  change({ signIn: undefined });
}
/** The agent can be used. The session where the user asked for it can go on. */
export function finishSignIn(): void {
  const { signIn } = nextScreen;
  if (!signIn) return;
  if (signIn.sessionId === undefined) change({ signedIn: { agent: signIn.agent, server: signIn.server } });
  else if (client.retry(signIn.sessionId)) list.scrollToEnd();
  closeSignIn();
}

/** What belongs to a server that is not in the app any more. */
function leaveGone(): void {
  const { sessionId, terminals, servers, signIn, request, watch, back, compare, snooze } = nextScreen;
  const gone = (key: string) => client.server(key) === undefined;
  if (terminals.some((t) => !client.knows(t.sessionId))) change({ terminals: terminals.filter((t) => client.knows(t.sessionId)), front: Object.fromEntries(Object.entries(nextScreen.front).filter(([owner]) => client.knows(owner))) });
  if (request && !client.knows(request.sessionId)) change({ request: undefined });
  if (watch !== undefined && !client.knows(watch)) change({ watch: undefined });
  if (back && !client.knows(back.sessionId)) change({ back: undefined });
  if (compare !== undefined && !client.sessions().some(({ several }) => several?.id === compare)) change({ compare: undefined });
  if (snooze !== undefined && !client.knows(snooze)) change({ snooze: undefined });
  if (signIn && gone(signIn.server)) change({ signIn: undefined });
  if (typeof servers === "object" && "server" in servers && gone(servers.server)) change({ servers: "all" });
  const other = client.has(newSession.server) ? newSession.server : (client.servers()[0]?.key ?? "");
  if (other !== newSession.server) {
    changeServer(other);
    uploadAgain();
  }
  if (sessionId === undefined || client.knows(sessionId)) return;
  forgetSession();
  localStorage.removeItem(LAST_SESSION);
  change({ sessionId: undefined, tool: undefined, find: 0 });
}

client.onFrame((changed) => {
  leaveGone();
  const first = client.sessions()[0];
  if (!nextScreen.sessionId && !isCovered()) {
    if (first) openSession(first.id);
    else if (client.connected) newSessionForm();
  }
  if (screen !== nextScreen) {
    screen = nextScreen;
    for (const listener of screenListeners) listener();
  }
  updateList(changed);
});

/** A scroll bar beside the chat takes part of the space at its right, so that the chat and the composer stay in line. */
function measureScrollBar(): void {
  const box = document.createElement("div");
  box.style.cssText = "position:absolute;visibility:hidden;width:100px;overflow-y:scroll";
  document.body.append(box);
  const bar = box.offsetWidth - box.clientWidth;
  box.remove();
  document.documentElement.style.setProperty("--bar", `${bar}px`);
  setMetrics({ gutter: 48 - bar, textWidth: measureText() });
}

/** A computer that only controls others has its first one. Its page says what is missing, when it doesn't let this app in. */
let hadServers = false;
function firstServer(): void {
  const [first] = client.servers();
  const isNew = first !== undefined && !hadServers;
  hadServers = first !== undefined;
  if (!isNew || runsHere()) return;
  if (getSetup().step === "start") void saveStep("done");
  openServers({ server: first.key });
}

export function start(): void {
  if (firstScreen()) withPart("FirstRun", () => change({}));
  hadServers = client.servers().length > 0;
  showTextSize();
  measureScrollBar();
  // Another text size makes the scroll bar another part of the page.
  let ratio = devicePixelRatio;
  window.addEventListener("resize", () => {
    if (ratio === devicePixelRatio) return;
    ratio = devicePixelRatio;
    measureScrollBar();
  });
  watchForNotices(client, window.ade!);
  window.ade!.onOpenSession((id) => {
    if (client.sessions().some((session) => session.id === id)) openSession(id);
  });
  window.ade!.onPageEscape(leavePage);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") client.wake();
    else void client.save();
  });
  window.addEventListener("keydown", keyDown);
  window.addEventListener("pagehide", () => void client.save());
  window.addEventListener("online", () => client.wake());
  client.subscribeServers(() => {
    firstServer();
    if (firstScreen()) withPart("FirstRun", () => change({}));
    forgetChoices((server) => client.server(server) !== undefined);
    forgetTools(client.knows);
  });
  const last = localStorage.getItem(LAST_SESSION);
  if (last && client.knows(last)) openSession(last);
  startSync();
  startKnowing();
  client.start();
  installBench(client, list);
}
