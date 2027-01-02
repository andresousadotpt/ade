import type { Cleaned, Cleanup } from "@ade/client";
import { useEffect, useRef, useState } from "react";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { shown, words } from "./page.tsx";

// Deletes settled sessions, from the mockup 40. It says first what is lost. docs/settings.md is the contract.

const AGES = [[7, "7 days"], [30, "30 days"], [90, "90 days"], [0, "All"]] as const;
type Days = (typeof AGES)[number][0];
const sessions = (count: number) => `${count} ${count === 1 ? "session" : "sessions"}`;
const copies = (count: number) => `${count} separate ${count === 1 ? "copy" : "copies"}`;

/** `done`: what it did, for the page under it. */
export function CleanUp({ server, name, disabled = false, done }: { server: string; /** Of another server. */ name?: string; disabled?: boolean; done: (said: string) => void }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" className="secondary" data-testid="cleanup" aria-label="Clean up settled sessions" disabled={disabled} onClick={() => { done(""); setOpen(true); }}>Clean up</button>
      {open && <CleanDialog server={server} name={name} close={() => setOpen(false)} done={done} />}
    </>
  );
}

function CleanDialog({ server, name, close, done }: { server: string; name: string | undefined; close: () => void; done: (said: string) => void }) {
  const [days, setDays] = useState<Days>(30);
  const [plan, setPlan] = useState<{ days: Days; found: Cleanup }>();
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const [left, setLeft] = useState<Cleaned>();
  const keep = useRef<HTMLButtonElement>(null);
  // Enter must not delete anything by accident.
  useEffect(() => keep.current!.focus(), []);
  useEffect(() => {
    let on = true;
    setPlan(undefined);
    setProblem("");
    client.at(server).cleanup(days).then((found) => on && setPlan({ days, found }), (error: unknown) => on && setProblem(words(error)));
    return () => void (on = false);
  }, [server, days]);

  const found = plan?.days === days ? plan.found : undefined;
  const go = found?.go ?? [];
  const withCopy = go.filter(({ copy }) => copy).length;
  const clean = async () => {
    setBusy(true);
    setProblem("");
    try {
      const cleaned = await client.at(server).cleanUp(go.map(({ id }) => id));
      const gone = new Set(cleaned.gone);
      const said = `Deleted ${sessions(go.filter(({ id }) => gone.has(id)).length)}.`;
      done(said);
      if (cleaned.stay.length === 0) return close();
      setLeft(cleaned);
    } catch (error) {
      setProblem(words(error));
    }
    setBusy(false);
  };
  const title = `Clean up sessions${name === undefined ? "" : ` on ${name}`}`;
  if (left) {
    return (
      <Dialog name="cleanup-dialog" title={title} about="Not everything could go" close={close}>
        <Staying all={left.stay} />
        <div className="dialog-actions"><button type="button" className="primary" onClick={close}>Done</button></div>
      </Dialog>
    );
  }
  return (
    <Dialog name="cleanup-dialog" title={title} about="Only settled sessions. What you didn't commit is never deleted" close={() => { if (!busy) close(); }}>
      <div className="cleanup-age">
        <span id="cleanup-age">Nothing happened in them for</span>
        <div className="segments" role="radiogroup" aria-labelledby="cleanup-age">
          {AGES.map(([value, label]) => <label key={value}><input type="radio" name="cleanup-days" data-testid={`cleanup-${value}`} checked={value === days} disabled={busy} onChange={() => setDays(value)} />{label}</label>)}
        </div>
      </div>
      {!found ? !problem && <p className="status running" role="status">Looking at each session and its copy</p> : go.length === 0 ? <p data-testid="cleanup-none">{found.settled === 0 ? "No session is settled." : found.stay.length > 0 ? "Nothing can go now." : "No settled session is that old."}</p> : (
        <>
          <div className="copy-loss lose" data-testid="cleanup-go">
            <p>{sessions(go.length)}{withCopy > 0 && ` and ${copies(withCopy)}`} will be deleted. Nobody can bring them back.</p>
            <ul className="titles">
              {go.map(({ id, title, copy }) => <li key={id}>{shown(title)}{copy && <small>, with its copy</small>}</li>)}
            </ul>
          </div>
          <ul className="facts">
            <li><Icon name="sessions" /><span>The chats go, with their images and the results of their tools.</span></li>
            {withCopy > 0 && <li className="warn"><Icon name="alert" /><span>Files in the copies that Git ignores go, too, such as .env.</span></li>}
            <li><Icon name="branch" /><span>All branches and commits stay, and the numbers in Usage.</span></li>
          </ul>
        </>
      )}
      {found && found.stay.length > 0 && <Staying all={found.stay} />}
      <p className="dialog-error" role="alert" data-testid="cleanup-problem">{problem}</p>
      <div className="dialog-actions">
        {go.length > 0 && <button type="button" className="secondary error" data-testid="cleanup-sure" disabled={busy} onClick={() => void clean()}>{busy ? "Deleting" : `Delete ${sessions(go.length)}`}</button>}
        <button ref={keep} type="button" className="primary" data-testid="cleanup-keep" disabled={busy} onClick={close}>{go.length > 0 ? "Keep them" : "Close"}</button>
      </div>
    </Dialog>
  );
}

const Staying = ({ all }: { all: Cleanup["stay"] }) => (
  <div className="copy-loss" data-testid="cleanup-stay">
    <p>{all.length === 1 ? "1 session stays" : `${all.length} sessions stay`}</p>
    <ul className="titles">
      {all.map(({ id, title, why }) => <li key={id}>{shown(title)}<small>: {shown(why)}</small></li>)}
    </ul>
  </div>
);
