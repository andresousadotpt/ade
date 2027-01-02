import { memo, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent, type ReactNode } from "react";
import adeLicence from "../../../LICENSE?raw";
import gitleaksLicence from "../LICENSE-gitleaks?raw";
import lucideLicence from "../LICENSE-lucide?raw";
import scureLicence from "../node_modules/@scure/bip39/LICENSE?raw";
import ageLicence from "../node_modules/age-encryption/LICENSE?raw";
import xtermLicence from "../node_modules/@xterm/xterm/LICENSE?raw";
import markedLicence from "../node_modules/marked/LICENSE?raw";
import reactLicence from "../node_modules/react/LICENSE?raw";
import { AgentIcon } from "./agent-icon.tsx";
import { lastWords } from "./agent-words.ts";
import { serverOf } from "@ade/client";
import { closeSettings, computer as thisComputer, isMac, openServers, openSettings, openSignIn } from "./app.ts";
import { CleanUp } from "./cleanup.tsx";
import { getNow } from "./clock.ts";
import { copiesSection, copiesSpace, RemoveCopy, useCopies, type Copies } from "./copies.tsx";
import { copyText } from "./copy.ts";
import { client, useServers } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon, type IconName } from "./icons.tsx";
import { useInstalled, type Installed } from "./installed.ts";
import { appSection, startRows } from "./installed-rows.tsx";
import { shortPath } from "./links.ts";
import { notifications } from "./news.ts";
import { moveFocus, PageView, SectionView, shown, type Row, type Section } from "./page.tsx";
import Phones from "./phones.tsx";
import { useAgentRules, useLimits, useProjects } from "./shared-settings.tsx";
import { AGAIN, RoleSwitch } from "./role-dialog.tsx";
import { FindAgents, ServerAgents } from "./server-agents.tsx";
import { runsHere, useSetup, type Setup } from "./role.ts";
import "./settings.css";
import { foundWords, searchSettings, space, type PageId } from "./settings-pages.ts";
import { serverName, STATES } from "./server-words.ts";
import { SyncChoice, syncWords } from "./sync-choice.tsx";
import { useSyncedNames } from "./synced.ts";
import { setTextSize, TEXT_SIZES, textSize, type TextSize } from "./text-size.ts";
import { THOUGHTS, thoughts } from "./thoughts.ts";

export type Page = {
  id: PageId; name: string; about: string; icon: IconName; sections: Section[];
  /** What the search looks at. */
  rows: Row[];
  body?: ReactNode;
};

const GROUPS: { title: string; pages: PageId[] }[] = [
  { title: isMac ? "On this Mac" : "On this computer", pages: ["computer", "appearance", "shortcuts", "notifications", "phones"] },
  { title: "Shared by all servers", pages: ["agents", "projects", "limits"] },
  { title: "", pages: ["about"] },
];
/** A computer that only controls others has no port for phones. */
const OF_A_SERVER: ReadonlySet<PageId> = new Set<PageId>(["phones"]);

/** All pages, with what is on them now. */
function usePages(copies: Copies, cleaned: string, setCleaned: (said: string) => void, go: (id: PageId) => void, setLicence: (licence: { name: string; text: string }) => void): Page[] {
  const setup = useSetup();
  const installed = useInstalled();
  return [
    computerPage(copies, setup, installed, useSyncedNames(), useSettled(), cleaned, setCleaned), appearancePage(useSyncExternalStore(textSize.subscribe, textSize.get), useSyncExternalStore(thoughts.subscribe, thoughts.get)), shortcutsPage(), notificationsPage(useSyncExternalStore(notifications.subscribe, notifications.get)), phonesPage(go),
    agentsPage(useAgentRules(), useAgents(), runsHere(setup)), projectsPage(useProjects()), limitsPage(useLimits()),
    aboutPage(installed, setLicence),
  ].filter(({ id }) => runsHere(setup) || !OF_A_SERVER.has(id));
}
/** Nothing is counted for a search from outside. */
const NOT_COUNTED: Copies = { server: "", answer: undefined, problem: "", load: () => Promise.reject(new Error("not counted")), tryLoad: () => {}, sessions: [], removing: undefined, setRemoving: () => {}, removed: "", setRemoved: () => {} };
/** Gives the pages to somebody else who searches them, and shows nothing. */
export const TellPages = memo(function TellPages({ tell }: { tell: (pages: Page[]) => void }) {
  const pages = usePages(NOT_COUNTED, "", () => {}, openSettings, () => {});
  useEffect(() => tell(pages));
  return null;
});

export default function Settings({ page, setting }: { page: PageId; setting: { id: string } | undefined }) {
  const [query, setQuery] = useState("");
  const field = useRef<HTMLInputElement>(null);
  const nav = useRef<HTMLElement>(null);
  const [licence, setLicence] = useState<{ name: string; text: string }>();
  const copies = useCopies("");
  const clear = () => {
    setQuery("");
    field.current!.value = "";
  };
  const go = (id: PageId) => {
    clear();
    openSettings(id);
  };
  const [cleaned, setCleaned] = useState("");
  const pages = usePages(copies, cleaned, setCleaned, go, setLicence);
  const searching = query.trim() !== "";
  const servers = useServersFound();
  const found = searchSettings<Row, { id: string; name: string; rows: Row[] }>([...pages, servers], query);
  const open = pages.find(({ id }) => id === page) ?? pages[0]!;

  useLayoutEffect(() => nav.current!.querySelector<HTMLElement>("[aria-current]")?.focus(), []);
  useEffect(() => {
    const row = setting && document.querySelector<HTMLElement>(`.settings-page [data-setting="${CSS.escape(setting.id)}"]`);
    if (!row) return;
    row.scrollIntoView({ block: "center" });
    row.querySelector<HTMLElement>("button, input:checked, select")?.focus({ preventScroll: true });
    row.animate([{ backgroundColor: "#363636" }, { backgroundColor: "transparent" }], { duration: 1_500, easing: "ease-in" });
  }, [setting]);
  useEffect(() => {
    const keyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing || event.defaultPrevented || document.querySelector("dialog[open]")) return;
      event.preventDefault();
      if (searching) return clear();
      closeSettings();
      document.querySelector<HTMLElement>('[data-testid="rail-settings"]')?.focus();
    };
    window.addEventListener("keydown", keyDown);
    return () => window.removeEventListener("keydown", keyDown);
  }, [searching]);
  const move = (event: KeyboardEvent) => moveFocus(event, [field.current!, ...nav.current!.querySelectorAll<HTMLElement>("button")]);

  return (
    <div className="settings" data-testid="settings">
      <nav ref={nav} aria-label="Settings" onKeyDown={move}>
        <h1>Settings</h1>
        <label>
          <Icon name="search" />
          <input ref={field} type="text" placeholder="Search settings" aria-label="Search settings" data-testid="settings-search" spellCheck={false} autoComplete="off" onInput={(event) => setQuery(event.currentTarget.value)} />
        </label>
        {GROUPS.map((group) => ({ ...group, pages: group.pages.filter((id) => pages.some((page) => page.id === id)) })).filter(({ pages }) => pages.length > 0).map((group) => (
          <div key={group.title} className="settings-group">
            {group.title && <h2>{group.title}</h2>}
            {group.pages.map((id) => {
              const { name, icon } = pages.find((p) => p.id === id)!;
              const count = found.find((f) => f.page.id === id)?.rows.length;
              return (
                <button key={id} type="button" data-testid={`settings-${id}`} aria-current={(id === open.id && !searching) || undefined} onClick={() => go(id)}>
                  <Icon name={icon} />
                  {/* The tests know the way to the phones by this name. */}
                  <span data-testid={id === "phones" ? "open-phones" : undefined}>{name}</span>
                  {count !== undefined && <small>{count} found</small>}
                </button>
              );
            })}
          </div>
        ))}
      </nav>
      {searching ? (
        <PageView name={`Results for "${shown(query.trim())}"`} about={foundWords(found)} live>
          {found.map(({ page: { id, name }, rows }) => <SectionView key={id} section={{ title: name, rows }} />)}
        </PageView>
      ) : (
        <PageView key={open.id} name={open.name} about={open.about}>
          {open.sections.map((section) => <SectionView key={section.title} section={{ ...section, rows: section.rows.filter((row) => !row.found) }} />)}
          {open.body}
        </PageView>
      )}
      {copies.removing && <RemoveCopy copies={copies} path={copies.removing} />}
      {licence && <Dialog name="licence" wide title={licence.name} about="Licence" close={() => setLicence(undefined)}><pre className="licence">{licence.text}</pre></Dialog>}
    </div>
  );
}

const page = (id: PageId, name: string, about: string, icon: IconName, sections: Section[], body?: ReactNode): Page =>
  ({ id, name, about, icon, sections, rows: sections.flatMap((section) => section.rows), body });

// This computer

const roleSection = (setup: Setup, installed: Installed | null): Section => ({
  title: "What this computer does",
  rows: setup.fixed ? [] : [{
    id: "role", name: "Run agents here", words: "server client role control other computers", icon: <Icon name="bot" />, state: runsHere(setup) ? { words: "On", tone: "allowed" } : { words: "Off", tone: "info" },
    about: runsHere(setup) ? "Server and client. Turn this off to make it a client only" : `This computer only controls other computers. When it runs agents: ${AGAIN[0]!.toLowerCase()}${AGAIN.slice(1)}`, control: <RoleSwitch />,
  }, ...(runsHere(setup) ? startRows(installed) : [])],
});

/** How many sessions of this computer are settled, without the helpers of an agent. */
const useSettled = (): number => useSyncExternalStore(client.subscribeSessions, () => client.sessions().filter(({ id, settled, asker }) => settled && !asker && serverOf(id) === "").length);

function computerPage(own: Copies, setup: Setup, installed: Installed | null, synced: readonly string[], settled: number, cleaned: string, setCleaned: (said: string) => void): Page {
  const { answer, problem, tryLoad } = own;
  const about = `These settings change only ${isMac ? thisComputer : "this computer"}.`;
  const note = problem ? <p className="settings-note">{problem} <button type="button" className="quiet-button" onClick={tryLoad}>Try again</button></p>
    : !answer ? <p className="settings-note">Counting, this can take a moment</p> : undefined;
  const { copies, data, dataBytes, worktrees } = answer ?? {};
  const count = `${settled} settled ${settled === 1 ? "session" : "sessions"}`;
  return page("computer", "This computer", about, "laptop", [
    roleSection(setup, installed),
    {
      title: isMac ? "On this Mac" : "On this computer",
      rows: [
        { id: "sync", name: "Sync personal settings", about: "Appearance, notifications and others that you choose", words: "shared settings", icon: <Icon name="sync" />, state: { words: syncWords(synced), tone: "info" }, control: <SyncChoice>Choose</SyncChoice> },
        {
          id: "data", name: "Sessions and history", about: data === undefined ? count : `${count}, all in ${shortPath(data)}`, words: "delete clean up", icon: <Icon name="sessions" />, ...(dataBytes === undefined ? {} : { state: { words: space(dataBytes), tone: "info" as const } }),
          control: <CleanUp server="" disabled={!answer} done={(said) => { setCleaned(said); if (said) tryLoad(); }} />,
        },
        ...(copies && worktrees !== undefined ? [{ id: "worktrees", name: "Folder for separate copies", about: shortPath(worktrees), icon: <Icon name="folder" />, state: { words: space(copiesSpace(copies)), tone: "info" as const }, control: <CopyPath path={worktrees} what="separate copies" /> }] : []),
      ],
      note: <>{note}<p className="settings-note" role="status" data-testid="cleaned">{cleaned}</p></>,
    },
    ...(answer ? [copiesSection(own)] : []),
  ]);
}

// Servers. They have a place of their own, and the search finds them too.

function useServersFound(): { id: string; name: string; rows: Row[] } {
  const servers = useServers();
  const open = (id: string, name: string, about: string, words: string, icon: IconName, to: () => void, state?: Row["state"]): Row => ({
    id, name, about, words, icon: <Icon name={icon} />, ...(state ? { state } : {}), control: <button type="button" className="secondary" data-testid="found-open" aria-label={`Open ${shown(name)}`} onClick={to}>Open</button>,
  });
  return {
    id: "servers", name: "Servers",
    rows: [
      ...servers.map(({ key, name, state }) => open(`server-${key}`, serverName({ name }), key === "" ? "This computer" : "Its agents, sessions, ports and settings", "server machine computer", key === "" ? "laptop" : "server", () => openServers({ server: key }), STATES[state])),
      open("links", "Links between servers", "What agents of one server may do on another one", "map permission access", "link", () => openServers("map")),
      open("shared", "Shared settings", "The copies on your computers, and the backup", "backup restore recovery kit sync", "sync", () => openServers("shared")),
      open("environment", "Environment variables", "Each server has its own", "secret secrets key token password api .env env", "key", () => openServers("environment")),
    ],
  };
}

function CopyPath({ path, what }: { path: string; what: string }) {
  const [copied, setCopied] = useState(false);
  return <button type="button" className="secondary" aria-label={`Copy the path of the ${what}`} onClick={() => setCopied(copyText(path))}>{copied ? "Copied" : "Copy path"}</button>;
}

// Appearance

const SIZES: Record<TextSize, string> = { small: "Small", normal: "Normal", large: "Large" };

const appearancePage = (size: TextSize, how: (typeof THOUGHTS)[number]): Page => page("appearance", "Appearance", "How ADE looks in this window.", "monitor", [{
  title: "Text",
  rows: [{
    id: "text-size", name: "Text size", about: "Everything in the window gets larger or smaller with it", icon: <Icon name="monitor" />,
    control: (
      <div className="segments" role="radiogroup" aria-label="Text size">
        {TEXT_SIZES.map((one) => (
          <label key={one}><input type="radio" name="text-size" data-testid={`text-size-${one}`} checked={one === size} onChange={() => setTextSize(one)} />{SIZES[one]}</label>
        ))}
      </div>
    ),
  }],
}, {
  title: "Chat",
  rows: [{
    id: "thoughts", name: "What the agent thinks", about: "Some agents say it while they work. Each line opens and closes with a click", words: "thinking reasoning thoughts", icon: <Icon name="think" />,
    control: (
      <div className="segments" role="radiogroup" aria-label="What the agent thinks">
        {THOUGHTS.map((one) => (
          <label key={one}><input type="radio" name="thoughts" data-testid={`thoughts-${one}`} checked={one === how} onChange={() => thoughts.set(one)} />{one === "open" ? "Open" : "Closed"}</label>
        ))}
      </div>
    ),
  }],
}]);

// Shortcuts

type Shortcut = [id: string, name: string, about: string, mac: string, other: string];
const SHORTCUTS: Record<string, Shortcut[]> = {
  "Anywhere": [
    ["new", "New session", "Opens the form", "⌘N", "Ctrl+N"],
    ["everything", "One field for everything", "Finds sessions, what was said in them, pages, settings and commands. In a terminal, Ctrl+K belongs to the shell", "⌘K", "Ctrl+K"],
    ["next", "Next session that needs you", "An approval, a question, a value or a command", "⌘⇧A", "Ctrl+Shift+A"],
    ["find", "Find in session", "Searches all of the open session. In a terminal, Ctrl+F belongs to the shell", "⌘F", "Ctrl+F"],
    ["close", "Close", "A dialog, a menu, a search, an open file, or Settings", "Esc", "Esc"],
  ],
  "Beside the chat, when you are not typing": [
    ["changes", "Changes", "Opens or closes the panel", "⌥D", "Alt+D"],
    ["terminal", "Terminal", "Opens or closes the panel", "⌥T", "Alt+T"],
    ["files", "Files", "Opens or closes the panel", "⌥F", "Alt+F"],
  ],
  "In a message": [
    ["send", "Send", "While the agent works, the button says when the agent reads it", "↩", "Enter"],
    ["send-other", "Send the other way", "While the agent works: after this turn, or stop the agent and send", "⌘↩", "Ctrl+Enter"],
    ["line", "New line", "", "⇧↩", "Shift+Enter"],
    ["aside", "Put aside", "Puts away what is in the message box. In an empty one, it brings that back", "⌘S", "Ctrl+S"],
    ["earlier", "Earlier messages", "In an empty message box: what you wrote before in this session", "↑ ↓", "↑ ↓"],
  ],
  "In an open image": [
    ["image-next", "Next or previous image", "", "← →", "← →"],
    ["image-size", "Fit, or real size", "", "0 1", "0 1"],
    ["image-zoom", "Larger or smaller", "", "+ −", "+ −"],
    ["image-move", "Move the image", "", "⇧ and arrows", "Shift and arrows"],
    ["image-comment", "Comment on the image", "The arrows then move a cross, and Enter writes", "C", "C"],
    ["image-compare", "Compare it with another one", "", "D", "D"],
    ["image-copy", "Copy or save the image", "", "⌘C ⌘S", "Ctrl+C Ctrl+S"],
  ],
};
const shortcutsPage = (): Page => page("shortcuts", "Shortcuts", "These keys can't be changed yet.", "terminal", Object.entries(SHORTCUTS).map(([title, keys]) => ({
  title,
  rows: keys.map(([id, name, about, mac, other]) => ({ id: `key-${id}`, name, about, words: title, icon: <Icon name="terminal" />, control: <kbd>{isMac ? mac : other}</kbd> })),
})));

// Notifications

const notificationsPage = (on: boolean): Page => page("notifications", "Notifications", "What ADE tells you while you do something else.", "bell", [{
  title: "When you are not looking",
  rows: [{
    id: "notifications", name: "When a session needs you or is done", about: "Only when no window of ADE is in front. It shows the title and the state, never a command", icon: <Icon name="bell" />,
    state: on ? { words: "On", tone: "allowed" } : { words: "Off", tone: "info" },
    control: <button type="button" className="secondary" data-testid="notifications-toggle" aria-label={on ? "Turn notifications off" : "Turn notifications on"} onClick={() => notifications.set(!on)}>{on ? "Turn off" : "Turn on"}</button>,
  }],
}]);

// Agents

/** The search of the settings finds them by their names. */
const useAgents = () => useSyncExternalStore(client.subscribeAgents, client.agents);
const agentsPage = (rules: Section[], agents: ReturnType<typeof useAgents>, runs: boolean): Page => page("agents", "Agents and approvals", "These settings count for all your computers.", "bot", [...rules, {
  title: `Agents of ${isMac ? thisComputer : "this computer"}`,
  rows: !runs ? [] : (agents ?? []).map((agent): Row => {
    const { id, name, icon } = agent;
    const { state, about } = lastWords(agent, getNow());
    return {
      id: `agent-${id}`, name, found: true, about, icon: <AgentIcon name={name} icon={icon} />, ...(state ? { state } : {}), words: "sign in account",
      control: <button type="button" className="secondary" data-testid="agent-sign-in" data-value={id} aria-label={`Sign in to ${shown(name)}`} onClick={() => openSignIn(id)}>Sign in</button>,
    };
  }),
}], runs && <OwnAgents />);
function OwnAgents() {
  const server = useServers().find(({ key }) => key === "");
  return server && (
    <section>
      <h2>Agents of {isMac ? thisComputer : "this computer"}</h2>
      <ServerAgents server={server} again testId="setting" none={<p className="settings-note">This server has no agents yet.</p>} />
      <div className="dialog-actions find-agents"><FindAgents server="" /></div>
    </section>
  );
}

const projectsPage = (sections: Section[]): Page => page("projects", "Projects", "These settings count for all your computers.", "project", sections);
const limitsPage = (sections: Section[]): Page => page("limits", "Usage limits", "How much agents may do on each server without you.", "chart", sections);

// Phones

const phonesPage = (go: (id: PageId) => void): Page => page("phones", "Phones", "A phone can read your sessions, answer approvals, send messages and stop agents.", "phone", [{
  title: "Phones",
  rows: [{
    id: "phones", name: "Phones", about: "Connect a phone with a code, see the phones, or remove one", icon: <Icon name="phone" />, found: true,
    control: <button type="button" className="secondary" aria-label="Open Phones" onClick={() => go("phones")}>Open</button>,
  }],
}], <Phones />);

// About

const LICENCES: [name: string, about: string, text: string][] = [
  ["ADE", "MIT licence", adeLicence],
  ["React", "MIT licence. Draws the app", reactLicence],
  ["xterm.js", "MIT licence. The terminal", xtermLicence],
  ["marked", "MIT licence. Reads the text of messages", markedLicence],
  ["age-encryption", "BSD licence. Locks variables and backups", ageLicence],
  ["noble and scure", "MIT licence. The encryption under it, and the 24 words", scureLicence],
  ["Lucide", "ISC licence. The icons", lucideLicence],
  ["gitleaks", "MIT licence. Rules that find keys in a message", gitleaksLicence],
];
const aboutPage = (installed: Installed | null, read: (licence: { name: string; text: string }) => void): Page => page("about", installed ? "About and updates" : "About", "ADE runs coding agents on your own computers.", "download", [
  appSection(installed, window.ade!.version),
  {
    title: "Licences",
    rows: LICENCES.map(([name, about, text]) => ({
      id: `licence-${name}`, name, about, icon: <Icon name="file" />,
      control: <button type="button" className="secondary" aria-label={`Read the licence of ${name}`} onClick={() => read({ name, text })}>Read</button>,
    })),
    note: <p className="settings-note">ADE also uses Electron, which brings Chromium. Their licences are in Electron's own folder, in LICENSE and LICENSES.chromium.html.</p>,
  },
]);
