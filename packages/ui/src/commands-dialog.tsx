import type { CommandTime, ProjectCommand } from "@ade/client";
import { useState, type FormEvent } from "react";
import type { CommandsScreen } from "./app.ts";
import { client, serverByKey } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { shown, words } from "./page.tsx";
import { timeOf, TIMES } from "./project-commands.ts";
import { serverName } from "./server-words.ts";
import { commandsChanged, useCommands } from "./use-commands.ts";

// The commands of a project: those of its repository, which need a yes, and the user's own. docs/project-commands.md is the contract.

type Draft = { id?: string; name: string; command: string; when: CommandTime };

export default function CommandsDialog({ server, of, close }: CommandsScreen & { close: () => void }) {
  const { known, problem } = useCommands(server, of);
  const [draft, setDraft] = useState<Draft>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  const on = serverByKey(server);
  /** Each change goes to the project itself, which has no other folder. */
  const act = async (work: (folder: string) => Promise<unknown>) => {
    if (busy || !known) return;
    setBusy(true);
    setFailed("");
    try {
      await work(known.path);
      setDraft(undefined);
    } catch (error) {
      setFailed(words(error));
    }
    // Also after an error, because the file can be another one now.
    commandsChanged();
    setBusy(false);
  };
  const save = (event: FormEvent) => {
    event.preventDefault();
    if (draft) void act((folder) => client.at(server).saveCommand(folder, draft));
  };
  const shared = known?.commands.filter((one) => one.shared) ?? [];
  const own = known?.commands.filter((one) => !one.shared) ?? [];
  const waits = shared.filter(({ allowed }) => !allowed).length;
  return (
    <Dialog name="commands-dialog" wide title={known ? `Commands of ${shown(known.project)}` : "Commands"} about={`For its sessions on ${serverName(on)}`} close={() => { if (!busy) close(); }}>
      {!known && <p className={problem ? "form-note error" : "form-note"} role={problem ? "alert" : "status"}>{problem ?? "Loading"}</p>}
      {known && (
        <>
          {(shared.length > 0 || known.problem) && (
            <section className="command-group" data-testid="commands-shared">
              <h3>From the repository</h3>
              {known.problem && <p className="form-note error" role="alert" data-testid="commands-problem">{shown(known.problem)}</p>}
              {shared.length > 0 && <p className="form-note">{waits > 0 ? "Read each command before you allow it. Another person may have written it." : "You allowed these. ADE asks again when one of them changes."}</p>}
              <ul>{shared.map((one) => (
                <Line key={one.id} one={one}>
                  {one.allowed
                    ? <button type="button" className="secondary" data-testid="command-stop" aria-label={`Stop allowing ${shown(one.name)}`} disabled={busy} onClick={() => act((folder) => client.at(server).allowCommand(folder, one.id, false))}>Stop allowing</button>
                    : <button type="button" className="primary" data-testid="command-allow" aria-label={`Allow ${shown(one.name)}`} disabled={busy} onClick={() => act((folder) => client.at(server).allowCommand(folder, one.id, true))}>Allow</button>}
                </Line>
              ))}</ul>
            </section>
          )}
          <section className="command-group" data-testid="commands-own">
            <h3>From here</h3>
            {own.length === 0 && !draft && <p className="form-note">None yet. They are only on {serverName(on)}. For everybody, put them into <span className="code-order">.ade/commands.json</span> in the repository.</p>}
            <ul>{own.map((one) => (draft?.id === one.id ? null : (
              <Line key={one.id} one={one}>
                <button type="button" className="secondary" data-testid="command-edit" aria-label={`Edit ${shown(one.name)}`} disabled={busy} onClick={() => { setFailed(""); setDraft({ id: one.id, name: one.name, command: one.command, when: one.when }); }}>Edit</button>
                <button type="button" className="icon-button" data-testid="command-remove" aria-label={`Delete ${shown(one.name)}`} title="Delete" disabled={busy} onClick={() => act((folder) => client.at(server).removeCommand(folder, one.id))}><Icon name="remove" /></button>
              </Line>
            )))}</ul>
            {draft ? (
              <form className="variable-form command-form" onSubmit={save}>
                <div>
                  <label>Name<input type="text" className="value-field" data-testid="command-name" maxLength={40} autoComplete="off" placeholder="Install" required autoFocus value={draft.name} readOnly={busy} onChange={(event) => setDraft({ ...draft, name: event.target.value })} /></label>
                  <div className="command-when"><span>When</span><Times when={draft.when} disabled={busy} pick={(when) => setDraft({ ...draft, when })} /></div>
                </div>
                <label>Command<input type="text" className="value-field code-order" data-testid="command-text" maxLength={1_000} autoComplete="off" spellCheck={false} placeholder="pnpm install" required value={draft.command} readOnly={busy} onChange={(event) => setDraft({ ...draft, command: event.target.value })} /></label>
                <p className="form-note">{draft.when === "button" ? "It runs in a terminal of the session, like something that you type." : <>It gets the plain variables of the project, and no secret. <span className="code-order">$ADE_PROJECT</span> is the folder of the project itself.</>}</p>
                <div className="dialog-actions">
                  <button type="button" className="secondary" disabled={busy} onClick={() => { setDraft(undefined); setFailed(""); }}>Cancel</button>
                  <button type="submit" className="primary" data-testid="command-save" disabled={busy || draft.name.trim() === "" || draft.command.trim() === ""}>{busy ? "Saving" : "Save"}</button>
                </div>
              </form>
            ) : <button type="button" className="secondary with-icon" data-testid="command-add" disabled={busy} onClick={() => { setFailed(""); setDraft({ name: "", command: "", when: own.some(({ when }) => when === "new_copy") || shared.some(({ when }) => when === "new_copy") ? "button" : "new_copy" }); }}><Icon name="plus" />Add a command</button>}
          </section>
          <p className="form-note error" role="alert" data-testid="commands-error">{failed}</p>
          <p className="form-note">These run with the rights of your account there. A yes counts for the words of a command, and not for the files that it uses. An agent can have changed those.</p>
        </>
      )}
    </Dialog>
  );
}

/** The whole command, because the user decides about it. */
/** It may need more than one line. */
const LONG = 50;

function Line({ one, children }: { one: ProjectCommand; children: React.ReactNode }) {
  return (
    <li className={one.command.length > LONG ? "long" : undefined} data-testid="command" data-name={one.name} data-allowed={one.allowed}>
      <div>
        <p><b className="code-order">{shown(one.name)}</b> <small>{timeOf(one.when).title}</small></p>
        <pre className="code-order">{shown(one.command)}</pre>
      </div>
      {children}
    </li>
  );
}

function Times({ when, disabled, pick }: { when: CommandTime; disabled: boolean; pick: (when: CommandTime) => void }) {
  return (
    <Menu testId="command-when" className="value-field choice-field" disabled={disabled} button={<><span className="cut">{timeOf(when).title}</span><Icon name="down" size={14} /></>}>
      {(close) => (
        <div role="menu" aria-label="When it runs" className="menu-items">
          {TIMES.map((time) => (
            <button key={time.when} type="button" role="menuitemradio" aria-checked={time.when === when} data-testid="command-when-choice" data-value={time.when} onClick={() => { close(); pick(time.when); }}>
              <span>{time.title}<small>{time.about}</small></span>
              {time.when === when && <Icon name="check" />}
            </button>
          ))}
        </div>
      )}
    </Menu>
  );
}
