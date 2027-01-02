import type { BackupState, Restored } from "@ade/client";
import { useEffect, useMemo, useRef, useState, type ChangeEvent, type FormEvent } from "react";
import { bytesOf, cleanFolder, countByServer, folderProblem, foldersOf, namesOf, openBackup, planOf, tooMany, type Backup, type Clash, type Folder } from "./backup-file.ts";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { keysOf, readWords } from "./kit.ts";
import { allowWith } from "./kit-dialog.tsx";
import { shown, words as problemWords } from "./page.tsx";
import { addressWords, keyWords } from "./server-words.ts";
import { list } from "./variables.ts";
import { WordsField } from "./words-field.tsx";

// Brings back a backup: where it is, the words, what is in it, and what came back. It is opened here in the page.

type Chosen = { name: string; bytes: Uint8Array };
/** `more`: how many others the repository has. */
type Files = { files: Chosen[]; more: number };
type Props = { state: BackupState; close: () => void; finish: (said: string) => void };
/** The server makes none that is larger. */
const LARGEST = 40 * 1_024 * 1_024;

/** With its end, because the end of an address can change where it leads. And it says how much is missing. */
const middle = (text: string) => (text.length > 400 ? `${text.slice(0, 200)} … ${text.length - 400} more characters are not shown … ${text.slice(-200)}` : text);
const many = (count: number, one: string) => `${count} ${one}${count === 1 ? "" : "s"}`;
const dateWords = (at: number) => new Date(at).toLocaleString("en-GB", { day: "numeric", month: "long", year: "numeric", hour: "2-digit", minute: "2-digit" });
const madeWords = ({ computer, name, at }: Backup) => `Made by ${shown(name)} (${keyWords(computer)}) on ${dateWords(at)}`;
type Done = { restored: Restored; beaten: string[]; /** Servers whose part the user didn't take. */ left: string[]; backup: Backup; kit: string | undefined };

export function RestoreDialog({ state, close, finish }: Props) {
  const [files, setFiles] = useState<Files>();
  const [opened, setOpened] = useState<{ backups: Backup[]; words: string[] }>();
  const [chosen, setChosen] = useState(0);
  const [result, setResult] = useState<Done>();
  if (result) return <Result {...result} done={() => finish("The backup is restored.")} />;
  if (opened) return <Look key={chosen} {...opened} chosen={chosen} choose={setChosen} state={state} close={close} done={setResult} />;
  return files ? <Words {...files} close={close} open={setOpened} /> : <Source close={close} next={setFiles} />;
}

function Source({ close, next }: { close: () => void; next: (files: Files) => void }) {
  const picker = useRef<HTMLInputElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const pick = ({ target }: ChangeEvent<HTMLInputElement>) => {
    const file = target.files?.[0];
    target.value = "";
    if (!file) return;
    if (file.size > LARGEST) return setProblem("This file is too large for a backup of ADE");
    file.arrayBuffer().then((bytes) => next({ files: [{ name: file.name, bytes: new Uint8Array(bytes) }], more: 0 }), () => setProblem("This file can't be read"));
  };
  const get = (event: FormEvent) => {
    event.preventDefault();
    const url = field.current!.value.trim();
    if (url === "" || busy) return setProblem(busy ? "" : "Type the address of the repository");
    setProblem("");
    setBusy(true);
    const files = async () => {
      const { files, more } = await client.home.fetchBackups(url);
      if (files.length === 0) throw new Error("The files in this repository are too large for backups of ADE");
      next({ files: await Promise.all(files.map(async ({ name, data }) => ({ name, bytes: (await bytesOf(data)) ?? new Uint8Array() }))), more });
    };
    files().catch((error: unknown) => { setBusy(false); setProblem(problemWords(error)); });
  };
  return (
    <Dialog name="restore" title="Restore from a backup" about="You need the backup and its 24 words" close={() => { if (!busy) close(); }}>
      <input ref={picker} type="file" hidden data-testid="restore-file" onChange={pick} />
      <button type="button" className="server-way" data-testid="restore-pick" disabled={busy} onClick={() => picker.current!.click()}><Icon name="file" /><span>Choose a backup file<small>Its name ends with .age</small></span><Icon name="right" /></button>
      <form className="variable-form" onSubmit={get}>
        <label>Or the address of a Git repository<input ref={field} type="text" className="value-field" data-testid="restore-url" maxLength={2_000} autoComplete="off" spellCheck={false} placeholder="git@example.com:you/backups.git" readOnly={busy} onInput={() => setProblem("")} /></label>
        <p className="form-note">git on this computer must be able to read it without a question. So you may have to sign in there first.</p>
        <p className="dialog-error" role="alert" data-testid="restore-problem">{problem}</p>
        <div className="dialog-actions">
          <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="restore-get" disabled={busy}>{busy ? "Getting it" : "Get it"}</button>
        </div>
      </form>
    </Dialog>
  );
}

function Words({ files, more, close, open }: Files & { close: () => void; open: (opened: { backups: Backup[]; words: string[] }) => void }) {
  const field = useRef<HTMLTextAreaElement>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const read = async () => {
    const read = await readWords(field.current!.value);
    if ("problem" in read) throw new Error(read.problem);
    const keys = await keysOf(read.words);
    const backups: Backup[] = [];
    let problem = "";
    for (const { name, bytes } of files) {
      await openBackup(keys, bytes).then((backup) => backups.push(backup), (error: Error) => { problem ||= files.length > 1 ? `${shown(name)}: ${error.message}` : error.message; });
    }
    if (backups.length === 0) throw new Error(problem);
    open({ backups: backups.sort((a, b) => b.at - a.at), words: read.words });
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    setProblem("");
    setBusy(true);
    read().catch((error: unknown) => { setBusy(false); setProblem((error as Error).message); });
  };
  return (
    <Dialog name="restore" title="Type the 24 words" about={files.length === 1 ? shown(files[0]!.name) : `${files.length} backups are in the repository`} close={close}>
      <form className="variable-form" onSubmit={submit}>
        <WordsField field={field} off={busy} changed={() => setProblem("")} />
        <p className="form-note">They stay in this window. ADE opens the backup here.</p>
        {more > 0 && <p className="form-note warning">ADE didn't get {many(more, "other file")} of this repository, because there are too many or they are too large. When yours is missing, get its file with Git and choose it here.</p>}
        <p className="dialog-error" role="alert" data-testid="restore-problem">{problem}</p>
        <div className="dialog-actions">
          <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="restore-open" disabled={busy}>{busy ? "Opening it" : "Open"}</button>
        </div>
      </form>
    </Dialog>
  );
}

type LookProps = { backups: Backup[]; words: string[]; chosen: number; choose: (index: number) => void; state: BackupState; close: () => void; done: (result: Done) => void };
function Look({ backups, words, chosen, choose, state, close, done }: LookProps) {
  const backup = backups[chosen]!;
  const [from, setFrom] = useState<ReadonlySet<string>>(new Set());
  /** What the user typed for a folder, and which value they took for a place. */
  const [typed, setTyped] = useState<ReadonlyMap<string, string>>(new Map());
  const [picks, setPicks] = useState<ReadonlyMap<string, string>>(new Map());
  const nameOf = (server: string | undefined) => shown(namesOf(backup)(server));
  const folders = foldersOf(backup, from);
  const plan = useMemo(() => planOf(backup, new Map([...typed].map(([path, here]) => [path, cleanFolder(here)])), from, picks), [backup, typed, from, picks]);
  const [again, setAgain] = useState(true);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const counts = [...countByServer(backup)];
  const others = counts.flatMap(([server]) => (server === undefined ? [] : [server]));
  const tick = (server: string) => { const next = new Set(from); if (!next.delete(server)) next.add(server); setFrom(next); setProblem(""); };
  const restore = (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const wrong = folders.map(({ path }) => folderProblem(cleanFolder(typed.get(path) ?? path))).find(Boolean);
    const open = plan.clashes.find(({ picked }) => picked === undefined);
    const stop = wrong ?? (open && `Choose a value for ${shown(open.name)}`) ?? tooMany(plan);
    if (stop) return setProblem(stop);
    setProblem("");
    setBusy(true);
    client.home.restoreBackup({ settings: backup.settings, variables: plan.variables }).then(async (restored) => {
      // It is restored already, so this can't fail the whole.
      const kit = !state.kit && again ? await allowWith(words, state.computer).then(() => undefined, problemWords) : undefined;
      done({ restored, beaten: plan.beaten, left: others.filter((server) => !from.has(server)), backup, kit });
    }, (error: unknown) => { setBusy(false); setProblem(problemWords(error)); });
  };
  return (
    <Dialog name="restore" wide title="Is this the right backup?" about={madeWords(backup)} close={() => { if (!busy) close(); }}>
      <form className="variable-form" onSubmit={restore} onInput={() => setProblem("")}>
        {backups.length > 1 && (
          <div className="server-ways" role="radiogroup" aria-label="Backups">
            {backups.map((one, i) => <label key={i} className="server-way" data-testid="restore-backup"><input type="radio" name="backup" checked={i === chosen} disabled={busy} onChange={() => choose(i)} /><span>{shown(one.name)}<small>{dateWords(one.at)}</small></span></label>)}
          </div>
        )}
        <ul className="facts" data-testid="restore-facts">
          <li><Icon name="settings" /><span>{many(backup.settings.length, "setting")}</span></li>
          <li><Icon name="key" /><span>{many(backup.variables.length, "variable")}{counts.length > 0 && `: ${list(counts.map(([server, count]) => `${count} of ${nameOf(server)}`))}`}</span></li>
          <li><Icon name="server" /><span>{backup.servers.length === 0 ? "It was the only computer" : `${many(backup.servers.length, "server")} to install again: ${list(backup.servers.map(({ id }) => nameOf(id)))}`}</span></li>
          {backup.unread > 0 && <li className="warn"><Icon name="alert" /><span>{many(backup.unread, "variable")} can't be read, and will be missing.</span></li>}
        </ul>
        {others.length > 0 && (
          <fieldset className="restore-from">
            <legend>Bring the variables of these servers to this computer, too?</legend>
            <p className="form-note">Take only servers that you trust. Each one chose its own name and values, and agents here get these values. Its key is beside the name.</p>
            {others.map((server) => <label key={server} className="tick"><input type="checkbox" data-testid="restore-from" data-name={nameOf(server)} checked={from.has(server)} disabled={busy} onChange={() => tick(server)} /><span>{shown(backup.servers.find(({ id }) => id === server)?.name ?? "A server")}<span className="form-note code-order">, key {keyWords(server)}</span><Part backup={backup} server={server} /></span></label>)}
          </fieldset>
        )}
        {folders.length > 0 && <p className="form-note">Where are these projects on this computer now? A folder that isn't there yet is fine.</p>}
        {folders.map((folder) => <label key={folder.path}><FolderName {...folder} nameOf={nameOf} /><input type="text" className="value-field" data-testid="restore-folder" data-path={folder.path} maxLength={4_096} autoComplete="off" spellCheck={false} value={typed.get(folder.path) ?? folder.path} readOnly={busy} onChange={({ target }) => setTyped(new Map(typed).set(folder.path, target.value))} /></label>)}
        {plan.clashes.map((clash) => <ClashChoice key={clash.place} clash={clash} nameOf={nameOf} off={busy} pick={(key) => setPicks(new Map(picks).set(clash.place, key))} />)}
        {!state.kit && <label className="tick"><input type="checkbox" data-testid="restore-again" checked={again} disabled={busy} onChange={() => setAgain(!again)} /><span>Use the same words for new backups of this computer<small>Without this, this computer makes no backups until you make a kit.</small></span></label>}
        <p className="form-note">What is on this computer already stays as it is.</p>
        <p className="dialog-error" role="alert" data-testid="restore-problem">{problem}</p>
        <div className="dialog-actions">
          <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="restore-now" disabled={busy}>{busy ? "Restoring" : "Restore"}</button>
        </div>
      </form>
    </Dialog>
  );
}

type NameOf = (server: string | undefined) => string;
function FolderName({ path, servers, nameOf }: Folder & { nameOf: NameOf }) {
  return <span className="code-order">{shown(path)} <small className="form-note">on {list(servers.map(nameOf))}</small></span>;
}

/** The names of what a server had, with the value of those that are not secret. */
function Part({ backup, server }: { backup: Backup; server: string }) {
  const own = backup.variables.filter((one) => one.server === server);
  return (
    <small className="restore-part">
      {own.map(({ name, kind, value, project }, i) => <span key={i}>{shown(name)}{kind === "plain" && ` = ${shown(middle(value))}`}{project === null ? " for all projects" : ` in ${shown(middle(project))}`}</span>)}
    </small>
  );
}

function ClashChoice({ clash: { name, project, environment, choices, picked }, nameOf, off, pick }: { clash: Clash; nameOf: NameOf; off: boolean; pick: (key: string) => void }) {
  return (
    <div className="server-ways" role="radiogroup" aria-label={`The value of ${shown(name)}`} data-testid="restore-clash" data-name={name}>
      <p className="form-note">{shown(name)}{project !== null && ` in ${shown(project)}`}{environment && `, ${environment}`} has different values. Which one comes here?</p>
      {choices.map(({ key, servers, project, value }) => <label key={key} className="server-way"><input type="radio" checked={key === picked} disabled={off} onChange={() => pick(key)} /><span>The one of {list(servers.map(nameOf))}{value !== undefined && <small>{shown(middle(value))}</small>}{project !== null && <small>{shown(project)}</small>}</span></label>)}
    </div>
  );
}

function Result({ restored: { settings, variables, kept, refused }, beaten, left, backup, kit, done }: Done & { done: () => void }) {
  const nameOf = (server: string | undefined) => shown(namesOf(backup)(server));
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => button.current!.focus(), []);
  const stayed = [kept.settings > 0 && many(kept.settings, "setting"), kept.variables.length > 0 && list(kept.variables.map(shown))].filter((one) => one !== false);
  return (
    <Dialog name="restore" title="The backup is restored" about={madeWords(backup)} close={done}>
      <ul className="facts" data-testid="restore-result">
        <li className="good"><Icon name="check" /><span>{many(settings, "setting")} and {many(variables, "variable")} came back</span></li>
        {stayed.length > 0 && <li><Icon name="lock" /><span>There already, and not changed: {list(stayed)}</span></li>}
        {beaten.length > 0 && <li><Icon name="alert" /><span>{list(beaten.map(shown))} had more than one value. The one of {shown(backup.name)} was taken.</span></li>}
        {left.length > 0 && <li><Icon name="server" /><span>Not taken, because you didn't choose it: the variables of {list(left.map(nameOf))}</span></li>}
        {refused.settings > 0 && <li className="warn"><Icon name="alert" /><span>{many(refused.settings, "setting")} did not come back, because this ADE doesn't know {refused.settings === 1 ? "it or it is" : "them or they are"} too large.</span></li>}
        {refused.variables.length > 0 && <li className="warn"><Icon name="alert" /><span>This ADE doesn't take {list(refused.variables.map(shown))}.</span></li>}
        {kit !== undefined && <li className="warn"><Icon name="alert" /><span>New backups are not set up: {shown(kit)}</span></li>}
        {backup.servers.map(({ id, addresses }) => <li key={id}><Icon name="server" /><span>Install {nameOf(id)} again <small className="form-note">{addressWords(addresses[0])}</small></span></li>)}
        <li><Icon name="bot" /><span>Sign in to your agents again. Sign-ins are in no backup.</span></li>
      </ul>
      {backup.servers.length > 0 && <p className="form-note">When your servers are back, give them their variables in Environment.</p>}
      <div className="dialog-actions"><button ref={button} type="button" className="primary" data-testid="restore-done" onClick={done}>Done</button></div>
    </Dialog>
  );
}
