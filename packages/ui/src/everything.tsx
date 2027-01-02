import type { Said } from "@ade/client";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ComponentType, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { closeEverything, getScreen, isCovered, isMac, openSaid } from "./app.ts";
import { client } from "./core.ts";
import { Badge, settingItems, useCommandItems, useNamed, type Item } from "./everything-things.tsx";
import { findThings, joinSaid, lastSessions, LEAST_LETTERS, noteWords, NOTHING_MISSING, TITLES, type Found, type Missing } from "./everything-words.ts";
import { Icon } from "./icons.tsx";
import { commandFor } from "./keys.ts";
import { shown } from "./page.tsx";
import { serverName } from "./server-words.ts";
import { Status } from "./session-row.tsx";
import type { Page } from "./settings.tsx";

/** The same as in the server. */
const LONGEST = 200;
/** After the last letter, before the servers look. */
const PAUSE = 150;
/** So many a server gives at most. Then it did not stop because of the time. */
const ENOUGH = 20;

type Heard = { text: string; finds: Said[]; missing: Missing };
const SILENCE: Heard = { text: "", finds: [], missing: NOTHING_MISSING };

/** One field for sessions, what was said in them, pages, settings and commands. From the mockup 45. */
export default function Everything() {
  const dialog = useRef<HTMLDialogElement>(null);
  const [typed, setTyped] = useState("");
  const [chosen, setChosen] = useState("");
  const goal = useRef<Item["to"]>(undefined);
  const settings = useSettings();
  const named = useNamed(settings.items);
  const commands = useCommandItems();
  const heard = useSaid(typed);

  useLayoutEffect(() => {
    const element = dialog.current!;
    const before = document.activeElement;
    element.showModal();
    return () => {
      element.close();
      if (before instanceof HTMLElement && before.isConnected) before.focus();
    };
  }, []);
  // After everything else of that frame, so that the chat is there.
  useEffect(() => () => {
    if (goal.current === "chat") document.querySelector<HTMLElement>('[data-testid="composer"]')?.focus();
  }, []);

  const groups = useMemo(() => {
    if (typed.trim() === "") return first(named, commands);
    const found: Found<Item>[] = findThings([...named, ...commands], typed);
    const sessions = new Map(named.flatMap(({ session }) => (session ? [[session.id, session] as const] : [])));
    const said = joinSaid(heard.finds, sessions).map(({ of, row, text }): Item => ({
      id: `said ${of.id}`, group: "said", name: of.title, about: text, icon: <Badge project={of.project} />, click: () => openSaid(of.id, { text: heard.text, row }),
    }));
    return said.length > 0 ? [...found, { group: "said" as const, things: said }] : found;
  }, [typed, named, commands, heard]);
  const items = groups.flatMap(({ things }) => things);
  const at = Math.max(0, items.findIndex(({ id }) => id === chosen));
  const now = items[at];

  const pick = (item: Item) => {
    goal.current = item.to;
    closeEverything();
    item.click();
  };
  const choose = (next: number) => {
    const item = items[(next + items.length) % items.length];
    if (!item) return;
    setChosen(item.id);
    document.getElementById(optionId(item))?.scrollIntoView({ block: "nearest" });
  };
  const keyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return;
    if (commandFor(event, isMac, true) === "everything") closeEverything();
    else if (event.key === "ArrowDown") choose(at + 1);
    else if (event.key === "ArrowUp") choose(at - 1);
    else if (event.key === "Enter") {
      if (now && !event.repeat) pick(now);
    } else return;
    event.preventDefault();
  };
  const note = typed.trim() === "" ? "" : noteWords(items.length > 0, heard.text !== wanted(typed), heard.missing);

  return createPortal(
    <dialog
      ref={dialog} className="everything" aria-label="Find a session, a page, a setting or a command" data-testid="everything" onKeyDown={keyDown}
      onCancel={(event) => { event.preventDefault(); closeEverything(); }} onClose={closeEverything}
      onPointerDown={(event) => { if (event.target === event.currentTarget) closeEverything(); }}
    >
      {settings.Tell && <settings.Tell tell={settings.tell} />}
      <label>
        <Icon name="search" />
        <input
          type="text" placeholder="Find a session, a page, a setting or a command" aria-label="Find" data-testid="everything-field" maxLength={LONGEST} spellCheck={false} autoComplete="off" autoFocus
          role="combobox" aria-expanded="true" aria-controls="everything-list" aria-activedescendant={now && optionId(now)}
          onInput={(event) => { setTyped(event.currentTarget.value); setChosen(""); dialog.current!.querySelector("#everything-list")!.scrollTop = 0; }}
        />
      </label>
      {/* A click takes the cursor out of the field otherwise. */}
      <div id="everything-list" role="listbox" aria-label="Results" onPointerDown={(event) => event.preventDefault()}>
        {groups.map(({ group, things }) => (
          <div key={group} role="group" aria-label={TITLES[group]}>
            <h2 aria-hidden>{typed.trim() === "" && group === "sessions" ? "Last sessions" : TITLES[group]}</h2>
            {things.map((item) => <Line key={item.id} item={item} chosen={item === now} choose={() => setChosen(item.id)} pick={() => pick(item)} />)}
          </div>
        ))}
      </div>
      <p role="status" data-testid="everything-note">{note}</p>
    </dialog>,
    document.body,
  );
}

const optionId = ({ id }: Item) => `everything ${id}`.replace(/\s/g, "-");

function Line({ item, chosen, choose, pick }: { item: Item; chosen: boolean; choose: () => void; pick: () => void }) {
  const { group, name, about, icon, keys, session, code } = item;
  return (
    <div
      id={optionId(item)} role="option" aria-selected={chosen} data-testid="everything-item" data-group={group} data-name={shown(name)} onClick={pick}
      // The browser also says so when the list moves under a mouse that lies still.
      onPointerMove={(event) => { if (!chosen && (event.movementX !== 0 || event.movementY !== 0)) choose(); }}
    >
      {icon}
      <span className="everything-name code-order">{shown(name)}</span>
      <span className={code ? "everything-about code-order as-code" : "everything-about code-order"}>{shown(about)}</span>
      {session && (session.settled ? <span className="everything-side">Settled</span> : <Status session={session} />)}
      {keys && <span className="everything-side">{keys}</span>}
    </div>
  );
}

/** With nothing typed: the sessions of before, and what can be done now. */
function first(named: readonly Item[], commands: Item[]): Found<Item>[] {
  const open = isCovered() ? undefined : getScreen().sessionId;
  const sessions = new Map(named.flatMap((item) => (item.session ? [[item.session.id, item] as const] : [])));
  const last = lastSessions([...sessions.values()].map(({ session }) => session!), open).map(({ id }) => sessions.get(id)!);
  return [...(last.length > 0 ? [{ group: "sessions" as const, things: last }] : []), { group: "commands", things: commands }];
}

const wanted = (typed: string): string => (typed.trim().length < LEAST_LETTERS ? "" : typed.trim());

/** Asks every server that is there what was said in its sessions. What they answered stays while more letters are typed. */
function useSaid(typed: string): Heard {
  const text = wanted(typed);
  const [heard, setHeard] = useState(SILENCE);
  useEffect(() => {
    if (text === "") return setHeard(SILENCE);
    const stop = new AbortController();
    const timer = setTimeout(() => void ask(text, stop.signal).then((next) => { if (!stop.signal.aborted) setHeard(next); }), PAUSE);
    return () => {
      clearTimeout(timer);
      stop.abort();
    };
  }, [text]);
  return text.startsWith(heard.text) ? heard : SILENCE;
}
async function ask(text: string, signal: AbortSignal): Promise<Heard> {
  const finds: Said[] = [];
  const missing: Missing = { away: [], old: [], failed: [], cut: [] };
  await Promise.all(client.servers().map(async (server) => {
    const name = serverName(server);
    const there = client.server(server.key);
    if (!there || server.state !== "ready") return void missing.away.push(name);
    try {
      const found = await there.searchAll(text, signal);
      finds.push(...found.finds);
      if (found.more && found.finds.length < ENOUGH) missing.cut.push(name);
    } catch (error) {
      const tooOld = [404, 405].includes((error as { status?: number }).status!);
      missing[tooOld ? "old" : "failed"].push(name);
    }
  }));
  return { text, finds, missing };
}

/** The settings are searched by their rows, which come with the page that shows them. */
function useSettings(): { items: Item[]; Tell: ComponentType<{ tell: (pages: Page[]) => void }> | undefined; tell: (pages: Page[]) => void } {
  const [Tell, setTell] = useState<ComponentType<{ tell: (pages: Page[]) => void }>>();
  const [items, setItems] = useState<Item[]>([]);
  useEffect(() => void import("./settings.tsx").then(({ TellPages }) => setTell(() => TellPages)), []);
  const tell = useCallback((pages: Page[]) => setItems(settingItems(pages)), []);
  return { items, Tell, tell };
}
