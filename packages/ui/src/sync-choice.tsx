import { useState, useSyncExternalStore } from "react";
import { useNow } from "./clock.ts";
import { Dialog } from "./dialog.tsx";
import { PERSONAL, type Personal } from "./personal.ts";
import { machineName, sync, useSharedItems, useSyncedNames } from "./synced.ts";
import { whenWords } from "./variables.ts";

// Which settings of this computer are the same on the others, from the mockups 29 and 40.

export const syncWords = (on: readonly string[]): string => `${on.length} of ${PERSONAL.length} synced`;

export function SyncChoice({ children }: { children: string }) {
  const [open, setOpen] = useState(false);
  const known = useSharedItems() !== undefined;
  return (
    <>
      <button type="button" className="secondary" data-testid="sync-choose" aria-label="Choose which settings to sync" disabled={!known} onClick={() => setOpen(true)}>{children}</button>
      {open && <SyncDialog close={() => setOpen(false)} />}
    </>
  );
}

function SyncDialog({ close }: { close: () => void }) {
  const on = useSyncedNames();
  useSharedItems();
  const now = useNow();
  return (
    <Dialog name="sync" title="Sync personal settings" about="Then a change on one computer counts on the others, too" close={close}>
      <ul className="import-rows" data-testid="sync-rows">
        {PERSONAL.map((one) => <One key={one.name} one={one} on={on.includes(one.name)} now={now} />)}
      </ul>
      <p className="form-note">Each computer chooses for itself. When you turn one off, this computer keeps the value that it has.</p>
      <div className="dialog-actions"><button type="button" className="primary" data-testid="sync-done" onClick={close}>Done</button></div>
    </Dialog>
  );
}

function One({ one, on, now }: { one: Personal; on: boolean; now: number }) {
  const here = useSyncExternalStore(one.subscribe, one.get);
  const there = sync.there(one);
  const same = there && JSON.stringify(there.content) === JSON.stringify(here);
  return (
    <li>
      <label>
        <input type="checkbox" data-testid="sync-one" data-name={one.name} checked={on} onChange={() => (on ? sync.turnOff(one) : sync.turnOn(one))} />
        <span>
          {one.title}
          <small>{one.words(here)} here{on || !there || same ? "" : `. Turning it on takes ${one.words(there.content)}, which ${machineName(there.by)} set ${whenWords(there.at, now)}`}</small>
        </span>
      </label>
    </li>
  );
}
