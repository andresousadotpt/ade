import type { BackupState, Server } from "@ade/client";
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { AppIcon } from "./app-icon.tsx";
import { agentName, openAdd } from "./app.ts";
import { codeHostOf, FEW, few, nameWithKey } from "./backup-names.ts";
import { behindOf, oldRulesWords, type Behind } from "./behind-words.ts";
import { getNow, subscribeNow } from "./clock.ts";
import { useClashes } from "./compare.tsx";
import { titleOf } from "./compare-words.ts";
import { client, useSelf } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { KitDialog } from "./kit-dialog.tsx";
import { Icon } from "./icons.tsx";
import { PageView, SectionView, shown, words, type Row } from "./page.tsx";
import { PERSONAL } from "./personal.ts";
import { RepositoryDialog } from "./repository-dialog.tsx";
import { RestoreDialog } from "./restore-dialog.tsx";
import { SyncChoice, syncWords } from "./sync-choice.tsx";
import { machineName, useSharedItems, useSyncedNames } from "./synced.ts";
import { clientsOf, copyWords, isClient, keyWords, seenWords, serverName } from "./server-words.ts";
import { list, whenWords } from "./variables.ts";

// The page Shared settings, from the mockup 29: how far each copy is, and the backup.

type Open = "kit" | "repository" | "restore";

type Work = "file" | "save" | "leave";

const variables = (count: number) => `${count} ${count === 1 ? "variable" : "variables"}`;

/** Asks again when something about the group or the backup changed. */
function useBackup(ready: boolean) {
  const [state, setState] = useState<BackupState>();
  const [problem, setProblem] = useState("");
  const turn = useRef(0);
  const load = useCallback(() => {
    const mine = ++turn.current;
    client.home.backup().then((next) => { if (mine === turn.current) { setState(next); setProblem(""); } }, (error: unknown) => { if (mine === turn.current) setProblem(words(error)); });
  }, []);
  /** What a change answered is newer than all that was asked before. */
  const take = useCallback((next: BackupState) => { turn.current++; setState(next); setProblem(""); }, []);
  useEffect(() => {
    if (ready) load();
    return client.home.onShared(load);
  }, [ready, load]);
  return { state, problem, load, take };
}

const NAMES = { machine: machineName, title: (item: Parameters<typeof titleOf>[0]) => titleOf(item, PERSONAL, agentName) };

/** It can get them while the user looks. */
function Missing({ name, behind, close }: { name: string; behind: Behind | null; close: () => void }) {
  return (
    <Dialog name="missing-changes" title={behind ? `${name} doesn't know these yet` : `${name} is up to date`} about="It gets them when it hears from one of your computers" close={close}>
      {behind && <ul className="import-rows" data-testid="missing-rows">{behind.lines.map((line, i) => <li key={i}><span className="code-order">{shown(line)}</span></li>)}</ul>}
      {behind && behind.links > 0 && <p className="form-note warning">{oldRulesWords(behind)}. What you took away there still counts until then.</p>}
      <div className="dialog-actions"><button type="button" className="primary" onClick={close}>Close</button></div>
    </Dialog>
  );
}

export function SharedPage({ servers, remove }: { servers: Server[]; remove: (server: Server) => void }) {
  const now = useSyncExternalStore(subscribeNow, getNow);
  const self = useSelf();
  const { state, problem, load, take } = useBackup(self.state === "ready");
  const [open, setOpen] = useState<Open>();
  const [done, setDone] = useState("");
  const [failed, setFailed] = useState("");
  const [busy, setBusy] = useState<Work>();
  const close = () => setOpen(undefined);
  const start = (dialog: Open) => { setDone(""); setFailed(""); setOpen(dialog); };
  const finish = (said: string, next?: BackupState) => {
    close();
    setDone(said);
    if (next) take(next);
    else load();
  };
  const run = (what: Work, work: () => Promise<string>) => {
    setBusy(what);
    setDone("");
    setFailed("");
    work().then(setDone, (error: unknown) => setFailed(words(error))).finally(() => { setBusy(undefined); load(); });
  };
  const saveFile = () => run("file", async () => {
    const url = URL.createObjectURL(await client.home.backupFile());
    const link = document.createElement("a");
    link.href = url;
    link.download = `ade-backup-${new Date().toLocaleDateString("sv-SE")}.age`;
    link.click();
    // The browser reads it after this.
    setTimeout(() => URL.revokeObjectURL(url), 60_000);
    return "";
  });
  const saveNow = () => run("save", async () => { take(await client.home.saveBackup()); return "Saved to the repository."; });

  const leaveOut = (machine: string, name: string) => run("leave", async () => {
    await client.home.removeMachine(machine);
    return `New backups have nothing of ${shown(name)} any more.`;
  });

  // Those that only control others are no servers, and have a full copy, too.
  const controllers = clientsOf(servers, client.shared()).filter(({ id }) => id !== self.id);
  const all = [...(servers.some(({ key }) => key === "") ? [] : [self]), ...servers, ...controllers];
  const several = all.length > 1;
  const items = useSharedItems();
  const [seeing, setSeeing] = useState<string>();
  const copies: Row[] = all.map((server) => {
    const changed = server.machine?.lastChange;
    const behind = server.key !== "" && server.machine ? behindOf(server.machine, items, NAMES) : null;
    const about = [isClient(server) && `Only controls other computers. Key ${keyWords(server.id!)}`, server.state === "offline" && seenWords(server.lastSeen, now), behind && oldRulesWords(behind), changed ? `Last changed a setting ${whenWords(changed, now)}` : "Has not changed a setting"].filter(Boolean).join(". ");
    const { tone, ...state } = copyWords(server);
    return { id: `copy-${server.key}`, testId: "copy", dataName: server.name, name: serverName(server), about, icon: <Icon name={server.key === "" || isClient(server) ? "laptop" : "server"} />, state: { ...state, tone },
      control: (
        <>
          {behind && <button type="button" className="secondary" data-testid="copy-changes" aria-label={`Show the changes that ${serverName(server)} hasn't got`} onClick={() => setSeeing(server.key)}>Show changes</button>}
          {/* A server has it on its own page. */}
          {controllers.includes(server) && <button type="button" className="secondary" data-testid="copy-remove" aria-label={`Remove ${serverName(server)}`} onClick={() => remove(server)}>Remove</button>}
        </>
      ),
    };
  });
  const seen = all.find(({ key }) => key === seeing);
  const clashes = useClashes(now);
  const settings: Row[] = [
    ...clashes.rows,
    { id: "kept-here", name: "Settings kept on each computer", about: "Anything that doesn't affect other computers, such as text size and notifications", icon: <Icon name="settings" />, state: { words: syncWords(useSyncedNames()), tone: "info" }, control: <SyncChoice>Choose what to sync</SyncChoice> },
  ];
  const { kit, repository } = state ?? {};
  const first = "Make a recovery kit first";
  const backup: Row[] = !state ? [] : [
    {
      id: "backup-repository", name: "Git repository", icon: repository && codeHostOf(repository.url) ? <AppIcon app={codeHostOf(repository.url)!} /> : <Icon name="branch" />,
      about: repository ? `Saves to ${repository.url} every day when something changed. ${repository.savedAt ? `Last saved ${whenWords(repository.savedAt, now)}` : "Not saved yet"}` : kit ? "Saves one encrypted file to a repository of yours every day" : first,
      state: repository ? (repository.problem || !kit?.works ? { words: "Not saved", tone: "needs_you" } : { words: "On", tone: "allowed" }) : undefined,
      control: (
        <>
          {repository && <button type="button" className="secondary" data-testid="backup-save" disabled={busy !== undefined} onClick={saveNow}>{busy === "save" ? "Saving" : "Save now"}</button>}
          <button type="button" className="secondary" data-testid="backup-repository" disabled={!kit || busy !== undefined} onClick={() => start("repository")}>{repository ? "Change" : "Set up"}</button>
        </>
      ),
    },
    {
      id: "backup-file", name: "Backup file", icon: <Icon name="file" />,
      about: !kit ? first : state.fileAt ? `One encrypted file, for wherever you like. Last made ${whenWords(state.fileAt, now)}` : "Save one encrypted file and keep it wherever you like",
      control: <button type="button" className="secondary" data-testid="backup-file" disabled={!kit || busy !== undefined} onClick={saveFile}>Save file</button>,
    },
    {
      id: "backup-kit", name: "Recovery kit", icon: <Icon name="key" />,
      about: kit && !kit.works ? "Needs your words again. The key that they said yes to is not on this computer any more" : kit ? `24 words that open your backups. Only you have them. Made ${whenWords(kit.at, now)}. Backups of this computer have the key ${keyWords(state.computer)}` : "24 words that open your backups. Only you have them",
      control: <button type="button" className="secondary" data-testid="backup-kit" onClick={() => start("kit")}>{kit ? "Change" : "Make one"}</button>,
    },
    {
      id: "backup-restore", name: "Restore", icon: <Icon name="download" />, about: "Brings back what is in a backup. What is on this computer already stays",
      control: <button type="button" className="secondary" data-testid="backup-restore" onClick={() => start("restore")}>Restore</button>,
    },
  ];
  const nameOf = (machine: string, name: string) => shown(nameWithKey(machine, name, all));
  const inGroup = all.filter(({ id }) => state?.missing.some(({ machine }) => machine === id));
  const count = (machine: string) => state?.missing.find((one) => one.machine === machine)?.count ?? 0;
  const own = inGroup.find(({ key }) => key === "");
  // A hacked computer can make up others. So those that the user installed from here come first.
  const gaps = inGroup.filter((server) => server !== own).sort((a, b) => Number(!a.machine?.host) - Number(!b.machine?.host)).map((server) => `${variables(count(server.id!))} of ${nameOf(server.id!, server.name)}`);
  const missing = [];
  if (own) missing.push(<p key="own" className="form-note warning" data-testid="backup-missing">{variables(count(own.id!))} of {serverName(own)} {count(own.id!) === 1 ? "is" : "are"} not in the backup. ADE can't open what is saved.</p>);
  if (gaps.length > 0) missing.push(<p key="others" className="form-note warning" data-testid="backup-missing">Not in the backup: {list(few(gaps))}. A server has to let this computer use it, and be connected once. Very large ones can have no room.</p>);
  // One that was off since then can have variables that nobody told this computer about.
  const silent = servers.filter((server) => state?.kit && server.key !== "" && server.state !== "ready" && (server.machine?.lastSeen ?? 0) < state.kit.at && !inGroup.includes(server));
  if (silent.length > 0) missing.push(<p key="silent" className="form-note warning" data-testid="backup-silent">{list(few(silent.map((server) => nameOf(server.id!, server.name))))} {silent.length === 1 ? "was" : "were"} not connected since you made the kit. Variables from there can be missing in the backup.</p>);
  const former = state?.kit ? state.former : [];
  if (former.length > 0) missing.push(
    <div key="former" className="form-note warning" data-testid="backup-former">
      <p>Another computer, which may not use this one, took {former.length === 1 ? "a server" : `${former.length} servers`} out of the group. What ADE knows of {former.length === 1 ? "it" : "them"} stays in new backups until you leave {former.length === 1 ? "it" : "them"} out.</p>
      {former.slice(0, FEW).map(({ machine, name }) => (
        <button key={machine} type="button" className="secondary" data-testid="backup-leave-out" disabled={busy !== undefined} onClick={() => leaveOut(machine, name)}>Leave out {nameOf(machine, name)}{count(machine) > 0 && `, ${variables(count(machine))} missing`}</button>
      ))}
    </div>,
  );
  return (
    <>
      <PageView name="Shared settings" about={several ? "Every computer has a full copy, so you can remove any of them and lose no settings." : "Every computer that you add gets a full copy of the settings."} testId="shared-page"
        action={<button type="button" className="primary with-icon" data-testid="server-add" onClick={() => openAdd("choose")}><Icon name="plus" />Add server</button>}>
        <SectionView section={{
          title: "Copies", rows: copies,
          note: <p className="settings-note">{several ? "You can change settings from any computer. Each server decides itself which apps may use it." : "This is the only copy. A second computer or a backup keeps your settings when this one is gone."}</p>,
        }} />
        <SectionView section={{ title: "Settings", rows: settings }} />
        <SectionView section={{
          title: "Backup", rows: backup,
          note: (
            <>
              {(problem || failed) && <p className="form-note error" role="alert" data-testid="backup-problem">{shown(problem || failed)}</p>}
              {state?.removed && !repository?.waits && <p className="form-note warning" data-testid="backup-removed">Another computer removed this one from the group. So new backups have no variables of your other servers. Keep the ones that you have.</p>}
              {repository?.problem && !failed && <p className="form-note warning" data-testid="backup-not-saved">{shown(repository.problem).replace(/\.$/, "")}.{!repository.waits && " ADE tries again every hour."}</p>}
              {missing}
              {state !== undefined && state.leftOut > 0 && <p className="form-note warning" data-testid="backup-left-out">{state.leftOut} {state.leftOut === 1 ? "setting is" : "settings are"} not in the backup, because there is no room.</p>}
              <p className="settings-note" role="status" data-testid="backup-done">{done}</p>
              <p className="settings-note">Backups are optional and always encrypted. You need one only when every computer is gone. They have your settings, the names and addresses of your servers, and your variables. Chats, sign-ins, connected phones and code that isn't pushed are not in them.</p>
            </>
          ),
        }} />
      </PageView>
      {seen?.machine && <Missing name={serverName(seen)} behind={behindOf(seen.machine, items, NAMES)} close={() => setSeeing(undefined)} />}
      {clashes.dialog}
      {state && open === "kit" && <KitDialog state={state} close={close} finish={finish} />}
      {state && open === "repository" && <RepositoryDialog state={state} close={close} finish={finish} />}
      {state && open === "restore" && <RestoreDialog state={state} close={close} finish={finish} />}
    </>
  );
}
