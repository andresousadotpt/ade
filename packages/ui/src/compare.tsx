import type { SavedSetup, SharedItem, Version } from "@ade/client";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { agentName } from "./app.ts";
import { client } from "./core.ts";
import { clashesOf, compareLines, linesOf, titleOf } from "./compare-words.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { shown, words, type Row } from "./page.tsx";
import { PERSONAL } from "./personal.ts";
import { machineName, useSharedItems } from "./synced.ts";
import { whenWords } from "./variables.ts";

// A setting that two computers changed at the same time, from the mockup 29. The later one counts until the user says
// which one it should be.

const titleOfItem = (item: SharedItem): string => shown(titleOf(item, PERSONAL, agentName));

/** One row for each clash. */
export function useClashes(now: number): { rows: Row[]; dialog: ReactNode } {
  const items = useSharedItems();
  const [open, setOpen] = useState<string>();
  const clashes = clashesOf(items);
  const chosen = clashes.find(({ item }) => item === open);
  const rows = clashes.map((item): Row => {
    const [first] = item.others;
    const more = item.others.length - 1;
    return {
      id: `clash-${item.item}`, testId: "clash", dataName: item.item, name: titleOfItem(item), icon: <Icon name={item.item.startsWith("setup/") ? "bookmark" : "settings"} />,
      about: `Changed in two places. Using ${machineName(item.by)}'s version from ${whenWords(item.at, now)}, and ${machineName(first!.by)}'s from ${whenWords(first!.at, now)} is kept${more > 0 ? `, with ${more} more` : ""}`,
      state: { words: "Check this", tone: "needs_you" },
      control: <button type="button" className="secondary" data-testid="clash-compare" aria-label={`Compare the versions of ${titleOfItem(item)}`} onClick={() => setOpen(item.item)}>Compare</button>,
    };
  });
  return { rows, dialog: chosen && <Compare key={chosen.item} item={chosen} now={now} close={() => setOpen(undefined)} /> };
}

/** Writes this version again in the name of this computer, so that it is the newest one. */
async function write(item: string, content: unknown): Promise<void> {
  const setup = /^setup\/(.+)$/.exec(item)?.[1];
  if (setup === undefined) await client.home.setShared(item.slice("setting/".length), content);
  else if (content === null) await client.home.removeSetup(setup);
  else await client.home.saveSetup(setup, content as SavedSetup);
  await client.loadServers();
}

function Compare({ item, now, close }: { item: SharedItem; now: number; close: () => void }) {
  const [at, setAt] = useState(0);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => cancel.current!.focus(), []);
  const kept = item.others[at] ?? item.others[0]!;
  const lines = compareLines(linesOf(item.item, item.content, PERSONAL), linesOf(item.item, kept.content, PERSONAL));
  const use = (version: Version) => {
    setBusy(true);
    setProblem("");
    write(item.item, version.content).then(close, (error: unknown) => { setBusy(false); setProblem(words(error)); });
  };
  const head = (version: Version, state: string) => <><b>{machineName(version.by)}</b><small>{state}, {whenWords(version.at, now)}</small></>;
  return (
    <Dialog name="compare" wide title={titleOfItem(item)} about="Two computers changed it before they heard of each other" close={() => { if (!busy) close(); }}>
      {item.others.length > 1 && (
        <div className="segments" role="radiogroup" aria-label="Kept versions">
          {item.others.map((one, i) => <label key={`${one.by} ${one.at}`}><input type="radio" name="compare-with" checked={kept === one} disabled={busy} onChange={() => setAt(i)} />{machineName(one.by)}</label>)}
        </div>
      )}
      <div className="compare-box">
        <table className="compare" data-testid="compare-table">
          <thead><tr><td /><th scope="col">{head(item, "Used now")}</th><th scope="col">{head(kept, "Kept")}</th></tr></thead>
          <tbody>
            {lines.map(({ key, label, used, kept, same }) => (
              <tr key={key} className={same ? "same" : undefined} data-same={same}>
                <th scope="row" className="code-order">{shown(label)}</th>
                <td className="code-order">{shown(used)}</td>
                <td className="code-order">{shown(kept)}</td>
              </tr>
            ))}
          </tbody>
          <tfoot><tr>
            <td />
            <td><button type="button" className="secondary" data-testid="compare-used" disabled={busy} onClick={() => use(item)}>Keep this one</button></td>
            <td><button type="button" className="secondary" data-testid="compare-kept" disabled={busy} onClick={() => use(kept)}>Use this one</button></td>
          </tr></tfoot>
        </table>
      </div>
      <p className="form-note">What you choose counts on all your computers.</p>
      <p className="dialog-error" role="alert" data-testid="compare-problem">{problem}</p>
      <div className="dialog-actions"><button ref={cancel} type="button" className="refuse" disabled={busy} onClick={close}>Decide later</button></div>
    </Dialog>
  );
}
