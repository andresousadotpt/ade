import type { Computer, Copy } from "@ade/client";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent, type ReactNode } from "react";
import adeLicence from "../../../LICENSE?raw";
import gitleaksLicence from "../LICENSE-gitleaks?raw";
import lucideLicence from "../LICENSE-lucide?raw";
import xtermLicence from "../node_modules/@xterm/xterm/LICENSE?raw";
import markedLicence from "../node_modules/marked/LICENSE?raw";
import reactLicence from "../node_modules/react/LICENSE?raw";
import { AgentIcon } from "./agent-icon.tsx";
import { closeSettings, computer as thisComputer, isMac, openSettings, openSignIn } from "./app.ts";
import { copyText } from "./copy.ts";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { environmentPage, useVariables, VariableDialogs } from "./environment.tsx";
import { showHidden } from "./hidden-characters.ts";
import { Icon, type IconName } from "./icons.tsx";
import { shortPath } from "./links.ts";
import { notificationsOn, setNotifications } from "./news.ts";
import Phones from "./phones.tsx";
import "./settings.css";
import { copyInUse, copyState, foundWords, removal, searchSettings, space, type PageId } from "./settings-pages.ts";
import { savedTextSize, setTextSize, TEXT_SIZES, type TextSize } from "./text-size.ts";

const shown = (text: string) => showHidden(text).text;
const words = (error: unknown) => (error instanceof TypeError ? "The server did not answer" : (error as Error).message);

/** One setting. The search finds its name and its description, and shows the same row. */
export type Row = {
  id: string;
  name: string;
  about: string;
  icon: ReactNode;
  state?: { words: string; tone: "allowed" | "info" | "needs_you" };
  control?: ReactNode;
  /** What else the search finds it by. */
  words?: string;
  /** Only the search shows it, because the page has more than rows. */
  found?: true;
  /** A filter of the page leaves it out. The search still finds it. */
  hidden?: boolean;
  testId?: string;
  dataName?: string;
};
type Section = { title: string; rows: Row[]; note?: ReactNode };
export type Page = {
  id: PageId; name: string; about: string; icon: IconName; sections: Section[];
  /** What the search looks at. */
  rows: Row[];
  body?: ReactNode;
  /** A button beside the title, and what stands above the first section. */
  action?: ReactNode;
  before?: ReactNode;
  testId?: string;
};

const GROUPS: { title: string; pages: PageId[] }[] = [
  { title: isMac ? "On this Mac" : "On this computer", pages: ["computer", "appearance", "shortcuts", "notifications"] },
  { title: "Agents and devices", pages: ["agents", "environment", "phones"] },
  { title: "", pages: ["about"] },
];

export default function Settings({ page }: { page: PageId }) {
  const [query, setQuery] = useState("");
  const field = useRef<HTMLInputElement>(null);
  const nav = useRef<HTMLElement>(null);
  const [licence, setLicence] = useState<{ name: string; text: string }>();
  const copies = useComputer();
  const variables = useVariables();
  const clear = () => {
    setQuery("");
    field.current!.value = "";
  };
  const go = (id: PageId) => {
    clear();
    openSettings(id);
  };
  const pages: Page[] = [computerPage(copies), appearancePage(useTextSize()), shortcutsPage(), notificationsPage(useNotifications()), agentsPage(useAgents()), environmentPage(variables, () => go("environment")), phonesPage(go), aboutPage(setLicence)];
  const searching = query.trim() !== "";
  const found = searchSettings<Row, Page>(pages, query);
  const open = pages.find(({ id }) => id === page)!;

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
  const move = (event: KeyboardEvent) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step === undefined || event.nativeEvent.isComposing) return;
    event.preventDefault();
    const stops = [field.current!, ...nav.current!.querySelectorAll<HTMLElement>("button")];
    stops[stops.indexOf(document.activeElement as HTMLElement) + step]?.focus();
  };

  return (
    <div className="settings" data-testid="settings">
      <nav ref={nav} aria-label="Settings" onKeyDown={move}>
        <h1>Settings</h1>
        <label>
          <Icon name="search" />
          <input ref={field} type="text" placeholder="Search settings" aria-label="Search settings" data-testid="settings-search" spellCheck={false} autoComplete="off" onInput={(event) => setQuery(event.currentTarget.value)} />
        </label>
        {GROUPS.map((group) => (
          <div key={group.title} className="settings-group">
            {group.title && <h2>{group.title}</h2>}
            {group.pages.map((id) => {
              const { name, icon } = pages.find((p) => p.id === id)!;
              const count = found.find((f) => f.page.id === id)?.rows.length;
              return (
                <button key={id} type="button" data-testid={`settings-${id}`} aria-current={(id === page && !searching) || undefined} onClick={() => go(id)}>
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
        <PageView key={open.id} name={open.name} about={open.about} action={open.action} testId={open.testId}>
          {open.before}
          {open.sections.map((section) => <SectionView key={section.title} section={{ ...section, rows: section.rows.filter((row) => !row.found && !row.hidden) }} />)}
          {open.body}
        </PageView>
      )}
      {copies.removing && <RemoveCopy copies={copies} path={copies.removing} />}
      <VariableDialogs state={variables} />
      {licence && <Dialog name="licence" title={licence.name} about="Licence" close={() => setLicence(undefined)}><pre className="licence">{licence.text}</pre></Dialog>}
    </div>
  );
}

function PageView({ name, about, live = false, action, testId, children }: { name: string; about: string; live?: boolean; action?: ReactNode; testId?: string; children: ReactNode }) {
  return (
    <section className="settings-page" data-testid="settings-page" aria-label={name}>
      <div data-testid={testId}>
        <header>
          <div>
            <h1>{name}</h1>
            <p role={live ? "status" : undefined}>{about}</p>
          </div>
          {action}
        </header>
        {children}
      </div>
    </section>
  );
}

function SectionView({ section: { title, rows, note } }: { section: Section }) {
  if (rows.length === 0 && !note) return null;
  return (
    <section>
      {title && <h2>{title}</h2>}
      {rows.length > 0 && <ul className="settings-rows">{rows.map((row) => <RowView key={row.id} row={row} />)}</ul>}
      {note}
    </section>
  );
}

function RowView({ row: { id, name, about, icon, state, control, testId = "setting", dataName } }: { row: Row }) {
  return (
    <li className="setting" data-testid={testId} data-setting={id} data-name={dataName}>
      <span className={`setting-icon ${state?.tone === "info" ? "" : (state?.tone ?? "")}`}>{icon}</span>
      <div>
        <p className="code-order">{shown(name)}</p>
        {about && <p className="setting-about code-order">{shown(about)}</p>}
      </div>
      {state && <span className={`status ${state.tone}`}><span>{state.words}</span></span>}
      {control}
    </li>
  );
}

const page = (id: PageId, name: string, about: string, icon: IconName, sections: Section[], body?: ReactNode): Page =>
  ({ id, name, about, icon, sections, rows: sections.flatMap((section) => section.rows), body });

// This computer

type Copies = ReturnType<typeof useComputer>;
function useComputer() {
  const connected = useSyncExternalStore(client.subscribeConnected, client.isConnected);
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const [answer, setAnswer] = useState<Computer>();
  const [problem, setProblem] = useState("");
  const [removing, setRemoving] = useState<string>();
  const [removed, setRemoved] = useState("");
  const load = useCallback(() => client.computer().then((next) => {
    setAnswer(next);
    setProblem("");
    return next;
  }), []);
  const tryLoad = useCallback(() => void load().catch((error: unknown) => setProblem(words(error))), [load]);
  useEffect(() => {
    if (connected) tryLoad();
  }, [connected, tryLoad]);
  return { answer, problem, load, tryLoad, sessions, removing, setRemoving, removed, setRemoved };
}

function computerPage({ answer, problem, tryLoad, sessions, setRemoving, removed }: Copies): Page {
  const about = `These settings change only ${isMac ? thisComputer : "this computer"}.`;
  const note = problem ? <p className="settings-note">{problem} <button type="button" className="quiet-button" onClick={tryLoad}>Try again</button></p>
    : !answer ? <p className="settings-note">Counting, this can take a moment</p> : undefined;
  if (!answer) return page("computer", "This computer", about, "laptop", [{ title: "What is kept here", rows: [], note }]);
  const { copies, data, dataBytes, worktrees } = answer;
  const copiesBytes = copies.some(({ bytes }) => bytes === null) ? null : copies.reduce((sum, { bytes }) => sum + bytes!, 0);
  return page("computer", "This computer", about, "laptop", [
    {
      title: "What is kept here", note,
      rows: [
        { id: "data", name: "Sessions and history", about: shortPath(data), icon: <Icon name="sessions" />, state: { words: space(dataBytes), tone: "info" }, control: <CopyPath path={data} what="sessions" /> },
        { id: "worktrees", name: "Folder for separate copies", about: shortPath(worktrees), icon: <Icon name="folder" />, state: { words: space(copiesBytes), tone: "info" }, control: <CopyPath path={worktrees} what="separate copies" /> },
      ],
    },
    {
      title: "Separate copies",
      rows: copies.map((copy) => {
        const session = sessions.find(({ id }) => id === copy.sessionId);
        const busy = copyInUse(session);
        return {
          id: copy.path, name: copy.project, words: "separate copies worktree", icon: <Icon name="branch" />,
          about: [copy.branch ?? "No branch", space(copy.bytes), session?.title ?? "No session"].join(", "),
          state: busy ? { words: "Its session is working", tone: "info" } : copyState(copy),
          control: (
            <button type="button" className="secondary" data-testid="copy-remove" data-path={copy.path} disabled={busy} aria-label={`Delete the copy ${shown(copy.branch ?? copy.project)}`} onClick={() => setRemoving(copy.path)}>Delete</button>
          ),
        };
      }),
      note: (
        <>
          <p className="settings-note" role="status" data-testid="copy-removed">{removed}</p>
          {copies.length === 0 && <p className="settings-note">There are none. ADE makes one when you start a session with "New worktree".</p>}
        </>
      ),
    },
  ]);
}

function CopyPath({ path, what }: { path: string; what: string }) {
  const [copied, setCopied] = useState(false);
  return <button type="button" className="secondary" aria-label={`Copy the path of the ${what}`} onClick={() => setCopied(copyText(path))}>{copied ? "Copied" : "Copy path"}</button>;
}

/** Says what would be lost before it deletes anything, from what the server knows now and not from the list. */
function RemoveCopy({ copies, path }: { copies: Copies; path: string }) {
  const { load, sessions, setRemoving, setRemoved } = copies;
  const [copy, setCopy] = useState<Copy>();
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(true);
  const keep = useRef<HTMLButtonElement>(null);
  const close = () => setRemoving(undefined);
  const look = useCallback(async () => {
    setBusy(true);
    try {
      const next = (await load()).copies.find((c) => c.path === path);
      setCopy(next);
      if (!next) setProblem("This copy is not there any more.");
    } catch (error) {
      setCopy(undefined);
      setProblem(words(error));
    }
    setBusy(false);
  }, [load, path]);
  useEffect(() => {
    // Enter must not delete anything by accident.
    keep.current!.focus();
    setRemoved("");
    void look();
  }, [look]);

  const title = sessions.find(({ id }) => id === copy?.sessionId)?.title;
  const facts = copy && removal({ ...copy, branch: copy.branch && shown(copy.branch) }, title && shown(title));
  const remove = async () => {
    setBusy(true);
    setProblem("");
    try {
      await client.removeCopy(path, facts!.lose);
    } catch (error) {
      setProblem(words(error));
      // Something may have changed since the question, and then it must be asked again.
      return look();
    }
    setRemoved(copy!.branch ? `The copy is deleted. The branch ${shown(copy!.branch)} is still there.` : "The copy is deleted.");
    close();
    copies.tryLoad();
  };
  return (
    <Dialog name="copy-question" title="Delete this separate copy?" about={copy ? shown([copy.project, copy.branch].filter(Boolean).join(", ")) : ""} close={close}>
      <p className="copy-path code-order">{shortPath(path)}</p>
      {!facts ? !problem && <p className="status running">Looking for changes that are not committed</p> : (
        <>
          <div className={facts.lose ? "copy-loss lose" : "copy-loss"} data-testid="copy-loss">
            <p>{facts.loss}</p>
            {facts.names.length > 0 && (
              <ul>
                {facts.names.map((name) => <li key={name} className="code-order">{shown(name)}</li>)}
                {facts.more > 0 && <li className="more">and {facts.more} more</li>}
              </ul>
            )}
          </div>
          <p className="form-note">Files that Git ignores, such as .env, are deleted too.</p>
          <p data-testid="copy-stays">{facts.stays}</p>
        </>
      )}
      {problem && <p className="dialog-error" role="alert">{problem}</p>}
      <div className="dialog-actions">
        {facts && <button type="button" className="secondary error" data-testid="copy-remove-sure" disabled={busy} onClick={() => void remove()}>{facts.button}</button>}
        <button ref={keep} type="button" className="primary" data-testid="copy-keep" onClick={close}>Keep copy</button>
      </div>
    </Dialog>
  );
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

const useAgents = () => useSyncExternalStore(client.subscribeAgents, client.agents);
const agentsPage = (agents: ReturnType<typeof useAgents>): Page => page("agents", "Agents", "The agents that this server can start.", "bot", [{
  title: "Agents",
  rows: (agents ?? []).map(({ id, name, icon }) => ({
    id: `agent-${id}`, name, about: "Sign in starts the agent and asks it how", icon: <AgentIcon name={name} icon={icon} />,
    control: <button type="button" className="secondary" data-testid="agent-sign-in" data-value={id} aria-label={`Sign in to ${shown(name)}`} onClick={() => openSignIn(id)}>Sign in</button>,
  })),
  note: agents?.length === 0 ? <p className="settings-note">This server has no agents. They come from the file agents.json.</p> : undefined,
}]);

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
