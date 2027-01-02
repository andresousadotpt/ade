import type { Permission, SavedSetup, Server, Setup, SetupChoices } from "@ade/client";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import type { newSession } from "./drafts.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { checkKeys } from "./key-check.ts";
import { Menu } from "./menu.tsx";
import type { Gap } from "./setup-choices.ts";
import { serverName } from "./server-words.ts";
import { aboutSetup, appsText, appsWith, setupOf } from "./setups.ts";

// What saved setups add to the form for a new session. docs/setups.md is the contract.

const shown = (text: string) => showHidden(text).text;

export function SetupMenu({ setups, servers, chosen, disabled, canSave, pick, save }: {
  setups: SavedSetup[]; servers: Server[]; chosen: SavedSetup | null; disabled: boolean;
  /** The form has enough for one. */
  canSave: boolean;
  pick: (setup: SavedSetup | null) => void;
  /** Opens the dialog, for a new one or for the one that is chosen. */
  save: (what: "new" | "chosen") => void;
}) {
  return (
    <Menu testId="setups" className={chosen ? "pill strong" : "pill"} disabled={disabled} button={<><Icon name="bookmark" /><span className="cut">{chosen ? shown(chosen.name) : "Setups"}</span><Icon name="down" size={14} /></>}>
      {(close) => {
        const then = (act: () => void) => () => { close(); act(); };
        return (
          <div role="menu" aria-label="Setups" className="menu-items">
            {setups.map((setup) => (
              <button key={setup.id} type="button" role="menuitemradio" aria-checked={setup.id === chosen?.id} data-testid="setup-choice" data-name={setup.name} onClick={then(() => pick(setup))}>
                <span>{shown(setup.name)}<small>{aboutSetup(setup, servers)}</small></span>
                {setup.id === chosen?.id && <Icon name="check" />}
              </button>
            ))}
            {chosen && <button type="button" role="menuitem" className="apart" data-testid="setup-none" onClick={then(() => pick(null))}><span>Start without a setup</span></button>}
            {chosen && <button type="button" role="menuitem" data-testid="setup-change" disabled={!canSave} onClick={then(() => save("chosen"))}><span>Change or delete this setup</span></button>}
            <button type="button" role="menuitem" className={setups.length > 0 && !chosen ? "apart" : undefined} data-testid="setup-save" disabled={!canSave} onClick={then(() => save("new"))}>
              <span>Save as {chosen ? "another" : "a"} setup{!canSave && <small>Choose an agent and a folder first</small>}</span>
            </button>
          </div>
        );
      }}
    </Menu>
  );
}

export const PERMISSIONS: { id: Permission; short: string; title: string; about: string }[] = [
  { id: "ask", short: "Ask each step", title: "Ask before each step", about: "As the agent asks by itself" },
  { id: "edits", short: "Edit without asking", title: "Edit files without asking", about: "Only in the separate copy, also scripts and build files that run later. Commands, and everything else, still ask" },
];

export function PermissionMenu({ chosen, disabled, pick }: { chosen: Permission; disabled: boolean; pick: (permission: Permission) => void }) {
  return (
    <Menu testId="permission" disabled={disabled} button={<><Icon name="shield" /><span className="cut">{PERMISSIONS.find(({ id }) => id === chosen)!.short}</span></>}>
      {(close) => (
        <div role="menu" aria-label="What the agent may do without asking" className="menu-items">
          {PERMISSIONS.map(({ id, title, about }) => (
            <button key={id} type="button" role="menuitemradio" aria-checked={id === chosen} data-testid="permission-choice" data-value={id} onClick={() => { pick(id); close(); }}>
              <span>{title}<small>{about}</small></span>
              {id === chosen && <Icon name="check" />}
            </button>
          ))}
        </div>
      )}
    </Menu>
  );
}

/** `others`: apps that only another agent may use. What was chosen for them stays. */
export function AppsMenu({ apps, others, chosen, disabled, pick }: { apps: SetupChoices["apps"]; others: string[]; chosen: string[] | null; disabled: boolean; pick: (apps: string[] | null) => void }) {
  const all = apps.map(({ id }) => id);
  return (
    <Menu testId="setup-apps" disabled={disabled} button={<><Icon name="servers" /><span className="cut">{appsText(all, chosen)}</span></>}>
      {() => (
        <div role="menu" aria-label="Apps that the agent can use" className="menu-items">
          {apps.map(({ id, name }) => {
            const on = chosen === null || chosen.includes(id);
            return (
              <button key={id} type="button" role="menuitemcheckbox" aria-checked={on} data-testid="setup-app" data-name={name} onClick={() => pick(appsWith([...all, ...others], chosen, id))}>
                <span>{shown(name)}</span>
                {on && <Icon name="check" />}
              </button>
            );
          })}
        </div>
      )}
    </Menu>
  );
}

/** What is missing. `again`: a button for a server that is gone or didn't answer. */
export function Gaps({ gaps, again }: { gaps: Gap[]; again: { title: string; act: () => void } }) {
  if (gaps.length === 0) return null;
  return (
    <ul className="facts" role="alert" data-testid="setup-missing">
      {gaps.map(({ what, words }) => (
        <li key={words} className="warn" data-what={what}>
          <Icon name="alert" /><span>{shown(words)}</span>
          {what === "server" && <button type="button" className="secondary" data-testid="setup-again" onClick={again.act}>{again.title}</button>}
        </li>
      ))}
    </ul>
  );
}

/** Saves the form under a name, or changes or deletes the chosen setup. */
export function SetupDialog({ old, fields, about, server, shares, variables, project, close, saved }: {
  old: SavedSetup | null;
  fields: typeof newSession;
  about: Pick<Setup, "worktree" | "permission" | "model"> & { agent: string };
  /** The server in the form. Undefined when it is the only one. */
  server: Server | undefined;
  /** Other servers get it, too. */
  shares: boolean;
  variables: string[];
  project: string;
  close: () => void;
  /** With the id of what is saved, or null when it was deleted. */
  saved: (id: string | null) => Promise<void>;
}) {
  const field = useRef<HTMLInputElement>(null);
  const [fixed, setFixed] = useState(server !== undefined && old?.server?.machine === server.id);
  const [needed, setNeeded] = useState(() => new Set(fields.variables));
  const [step, setStep] = useState<"saving" | "sure" | "deleting">();
  const [problem, setProblem] = useState("");
  const busy = step === "saving" || step === "deleting";
  useEffect(() => field.current!.focus(), []);
  const names = [...new Set([...fields.variables, ...variables])].sort();
  const fail = (error: unknown) => {
    setStep(undefined);
    setProblem(error instanceof TypeError ? "The server did not answer" : (error as Error).message);
  };
  const save = (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const name = field.current!.value.trim();
    if (name === "") return setProblem("Give it a name");
    setProblem("");
    setStep("saving");
    checkKeys([fields.text.trim()], { folder: fields.folder.trim(), server: fields.server }, project, (clean) => {
      const wanted = { ...about, name, server: fixed ? { machine: server!.id!, name: server!.machine?.name ?? server!.name } : null, text: clean(fields.text.trim()), variables: [...needed] };
      setupOf(fields, wanted).then((setup) => client.home.saveSetup(old?.id ?? null, setup)).then(saved).catch(fail);
    }, () => setStep(undefined));
  };
  const remove = () => {
    if (step !== "sure") return setStep("sure");
    setStep("deleting");
    client.home.removeSetup(old!.id).then(() => saved(null)).catch(fail);
  };
  const tick = (name: string) => setNeeded((now) => new Set(now.has(name) ? [...now].filter((one) => one !== name) : [...now, name]));
  return (
    <Dialog name="setup" title={old ? "Change this setup" : "Save as a setup"} about="The choices in the form and its text. Nothing starts" close={() => { if (!busy) close(); }}>
      <form className="variable-form" onSubmit={save}>
        <label>Name<input ref={field} type="text" className="value-field" data-testid="setup-name" maxLength={80} autoComplete="off" placeholder="Fix what CI found" defaultValue={old?.name ?? ""} readOnly={busy} onInput={() => setProblem("")} /></label>
        {server && (
          <label className="setup-tick"><input type="checkbox" data-testid="setup-fixed" checked={fixed} disabled={busy} onChange={() => setFixed(!fixed)} /><span>Always on {serverName(server)}<small>Otherwise it runs on the server that you choose in the form</small></span></label>
        )}
        {names.length > 0 && (
          <fieldset className="setup-needs" disabled={busy}>
            <legend>Variables that it needs</legend>
            <div>{names.map((name) => <label key={name} className="setup-tick"><input type="checkbox" data-testid="setup-variable" data-name={name} checked={needed.has(name)} onChange={() => tick(name)} /><span className="code-order">{shown(name)}</span></label>)}</div>
            <p className="form-note">It only starts when each of these has a value. The agent still has to ask before it uses one. Values are never in a setup.</p>
          </fieldset>
        )}
        {shares && <p className="form-note">All servers of your group get it. Everyone who can read one of them can read its text.</p>}
        <p className="dialog-error" role="alert" data-testid="setup-problem">{problem}</p>
        <div className="dialog-actions">
          {old && <button type="button" className={`secondary apart${step === "sure" ? " error" : ""}`} data-testid="setup-remove" disabled={busy} onClick={remove}>{step === "deleting" ? "Deleting" : step === "sure" ? `Delete it${shares ? " on all servers" : ""}` : "Delete"}</button>}
          <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="setup-save-now" disabled={busy}>{step === "saving" ? "Saving" : "Save"}</button>
        </div>
      </form>
    </Dialog>
  );
}
