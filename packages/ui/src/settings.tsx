import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent, type ReactNode } from "react";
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
import { closeSettings, computer as thisComputer, isMac, openServers, openSettings, openSignIn } from "./app.ts";
import { getNow } from "./clock.ts";
import { copiesSection, copiesSpace, RemoveCopy, useCopies, type Copies } from "./copies.tsx";
import { copyText } from "./copy.ts";
import { client, useServers } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon, type IconName } from "./icons.tsx";
import { shortPath } from "./links.ts";
import { notificationsOn, setNotifications } from "./news.ts";
import { moveFocus, PageView, SectionView, shown, type Row, type Section } from "./page.tsx";
import Phones from "./phones.tsx";
import { AGAIN, RoleSwitch } from "./role-dialog.tsx";
import { FindAgents, ServerAgents } from "./server-agents.tsx";
import { runsHere, useSetup, type Setup } from "./role.ts";
import "./settings.css";
import { foundWords, searchSettings, space, type PageId } from "./settings-pages.ts";
import { savedTextSize, setTextSize, TEXT_SIZES, type TextSize } from "./text-size.ts";

export type Page = {
  id: PageId; name: string; about: string; icon: IconName; sections: Section[];
  /** What the search looks at. */
  rows: Row[];
  body?: ReactNode;
};

const GROUPS: { title: string; pages: PageId[] }[] = [
  { title: isMac ? "On this Mac" : "On this computer", pages: ["computer", "appearance", "shortcuts", "notifications"] },
  { title: "Agents and devices", pages: ["agents", "phones"] },
  { title: "", pages: ["about"] },
];
/** A computer that only controls others has no agents, and no port for phones. */
const OF_A_SERVER: ReadonlySet<PageId> = new Set<PageId>(["agents", "phones"]);

export default function Settings({ page }: { page: PageId }) {
  const [query, setQuery] = useState("");
  const field = useRef<HTMLInputElement>(null);
  const nav = useRef<HTMLElement>(null);
  const [licence, setLicence] = useState<{ name: string; text: string }>();
  const copies = useCopies("");
  const setup = useSetup();
  const isShown = (id: PageId) => runsHere(setup) || !OF_A_SERVER.has(id);
  const clear = () => {
    setQuery("");
    field.current!.value = "";
  };
  const go = (id: PageId) => {
    clear();
    openSettings(id);
  };
  const pages: Page[] = [computerPage(copies, setup), appearancePage(useTextSize()), shortcutsPage(), notificationsPage(useNotifications()), agentsPage(useAgents()), phonesPage(go), aboutPage(setLicence)].filter(({ id }) => isShown(id));
  const searching = query.trim() !== "";
  const found = searchSettings<Row, Page>(pages, query);
  const open = pages.find(({ id }) => id === page) ?? pages[0]!;

  useLayoutEffect(() => nav.current!.querySelector<HTMLElement>("[aria-current]")?.focus(), []);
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
        {GROUPS.map((group) => ({ ...group, pages: group.pages.filter(isShown) })).filter(({ pages }) => pages.length > 0).map((group) => (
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

/** It is not on this page, but this is where people look for it first. */
const ENVIRONMENT: Row = {
  id: "environment", name: "Environment variables", about: "In Servers, because each server has its own", words: "secret secrets key token password api .env env", icon: <Icon name="key" />, found: true,
  control: <button type="button" className="secondary" aria-label="Open Environment" onClick={() => openServers("environment")}>Open</button>,
};

const roleSection = (setup: Setup): Section => ({
  title: "What it does",
  rows: setup.fixed ? [] : [{
    id: "role", name: "Run agents here", words: "server client role control other computers", icon: <Icon name="bot" />,
    about: runsHere(setup) ? "Agents work on this computer while ADE is open" : `This computer only controls other computers. When it runs agents: ${AGAIN[0]!.toLowerCase()}${AGAIN.slice(1)}`, control: <RoleSwitch />,
  }],
});

function computerPage(own: Copies, setup: Setup): Page {
  const { answer, problem, tryLoad } = own;
  const about = `These settings change only ${isMac ? thisComputer : "this computer"}.`;
  const note = problem ? <p className="settings-note">{problem} <button type="button" className="quiet-button" onClick={tryLoad}>Try again</button></p>
    : !answer ? <p className="settings-note">Counting, this can take a moment</p> : undefined;
  if (!answer) return page("computer", "This computer", about, "laptop", [roleSection(setup), { title: "What is kept here", rows: [ENVIRONMENT], note }]);
  const { copies, data, dataBytes, worktrees } = answer;
  const copiesBytes = copiesSpace(copies);
  return page("computer", "This computer", about, "laptop", [
    roleSection(setup),
    {
      title: "What is kept here", note,
      rows: [
        ENVIRONMENT,
        { id: "data", name: "Sessions and history", about: shortPath(data), icon: <Icon name="sessions" />, state: { words: space(dataBytes), tone: "info" }, control: <CopyPath path={data} what="sessions" /> },
        { id: "worktrees", name: "Folder for separate copies", about: shortPath(worktrees), icon: <Icon name="folder" />, state: { words: space(copiesBytes), tone: "info" }, control: <CopyPath path={worktrees} what="separate copies" /> },
      ],
    },
    copiesSection(own),
  ]);
}

function CopyPath({ path, what }: { path: string; what: string }) {
  const [copied, setCopied] = useState(false);
  return <button type="button" className="secondary" aria-label={`Copy the path of the ${what}`} onClick={() => setCopied(copyText(path))}>{copied ? "Copied" : "Copy path"}</button>;
}

// Appearance

function useTextSize(): [TextSize, (size: TextSize) => void] {
  const [size, setSize] = useState(savedTextSize);
  return [size, (next) => { setTextSize(next); setSize(next); }];
}
const SIZES: Record<TextSize, string> = { small: "Small", normal: "Normal", large: "Large" };

const appearancePage = ([size, set]: ReturnType<typeof useTextSize>): Page => page("appearance", "Appearance", "How ADE looks in this window.", "monitor", [{
  title: "Text",
  rows: [{
    id: "text-size", name: "Text size", about: "Everything in the window gets larger or smaller with it", icon: <Icon name="monitor" />,
    control: (
      <div className="segments" role="radiogroup" aria-label="Text size">
        {TEXT_SIZES.map((one) => (
          <label key={one}><input type="radio" name="text-size" data-testid={`text-size-${one}`} checked={one === size} onChange={() => set(one)} />{SIZES[one]}</label>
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

function useNotifications(): [boolean, (on: boolean) => void] {
  const [on, setOn] = useState(notificationsOn);
  return [on, (next) => { setNotifications(next); setOn(next); }];
}
const notificationsPage = ([on, set]: ReturnType<typeof useNotifications>): Page => page("notifications", "Notifications", "What ADE tells you while you do something else.", "bell", [{
  title: "When you are not looking",
  rows: [{
    id: "notifications", name: "When a session needs you or is done", about: "Only when no window of ADE is in front. It shows the title and the state, never a command", icon: <Icon name="bell" />,
    state: on ? { words: "On", tone: "allowed" } : { words: "Off", tone: "info" },
    control: <button type="button" className="secondary" data-testid="notifications-toggle" aria-label={on ? "Turn notifications off" : "Turn notifications on"} onClick={() => set(!on)}>{on ? "Turn off" : "Turn on"}</button>,
  }],
}]);

// Agents

/** The search of the settings finds them by their names. */
const useAgents = () => useSyncExternalStore(client.subscribeAgents, client.agents);
const agentsPage = (agents: ReturnType<typeof useAgents>): Page => page("agents", "Agents", "The agents that this server can start.", "bot", [{
  title: "Agents",
  rows: (agents ?? []).map((agent): Row => {
    const { id, name, icon } = agent;
    const { state, about } = lastWords(agent, getNow());
    return {
      id: `agent-${id}`, name, found: true, about, icon: <AgentIcon name={name} icon={icon} />, ...(state ? { state } : {}), words: "sign in account",
      control: <button type="button" className="secondary" data-testid="agent-sign-in" data-value={id} aria-label={`Sign in to ${shown(name)}`} onClick={() => openSignIn(id)}>Sign in</button>,
    };
  }),
}], <OwnAgents />);
function OwnAgents() {
  const server = useServers().find(({ key }) => key === "");
  return server && (
    <section>
      <ServerAgents server={server} again testId="setting" none={<p className="settings-note">This server has no agents yet.</p>} />
      <div className="dialog-actions find-agents"><FindAgents server="" /></div>
    </section>
  );
}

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
const aboutPage = (read: (licence: { name: string; text: string }) => void): Page => page("about", "About", "ADE runs coding agents on your own computers.", "download", [
  { title: "This app", rows: [{ id: "version", name: "Version", about: "", icon: <Icon name="download" />, state: { words: window.ade!.version || "Unknown", tone: "info" } }] },
  {
    title: "Licences",
    rows: LICENCES.map(([name, about, text]) => ({
      id: `licence-${name}`, name, about, icon: <Icon name="file" />,
      control: <button type="button" className="secondary" aria-label={`Read the licence of ${name}`} onClick={() => read({ name, text })}>Read</button>,
    })),
    note: <p className="settings-note">ADE also uses Electron, which brings Chromium. Their licences are in Electron's own folder, in LICENSE and LICENSES.chromium.html.</p>,
  },
]);
