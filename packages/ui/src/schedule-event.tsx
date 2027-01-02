import type { CodeAccount, CodeHostKind, CodeProject, FromNews, Scheduled, Server, Setup, StartsWhen } from "@ade/client";
import { useEffect, useState } from "react";
import { asWhom } from "./account-words.ts";
import { AppIcon } from "./app-icon.tsx";
import { CopyButton } from "./copy-button.tsx";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { shown, words } from "./page.tsx";
import { Choice } from "./schedule-choice.tsx";
import { momentWords, NEWS, newsName, sampleOf } from "./schedule-words.ts";
import { serverName } from "./server-words.ts";
import { useWatches } from "./watches.ts";

// What starts a schedule in the place of a time: something new at GitHub or GitLab, or a request. docs/schedules.md is the contract.

const NEWS_NAMES = ["project", "number", "branch", "commit", "author", "url"] as const;

/** Where a schedule looks, when its account is one of this computer. */
export function useHost(when: StartsWhen, server: string): CodeHostKind | undefined {
  const { accounts } = useWatches();
  return when.kind === "news" && server === "" ? accounts.find(({ id }) => id === when.account)?.kind : undefined;
}

export const newNews = (account = ""): FromNews => ({ kind: "news", account, project: "", what: ["issue"], everyone: false });
/** Whether the form has everything that it needs. */
export const isWhole = (when: StartsWhen): boolean => when.kind !== "news" || (when.account !== "" && when.project.trim() !== "" && when.what.length > 0);

/** The first page of them, because this only helps with typing. */
function useProjects(account: string): CodeProject[] {
  const [known, setKnown] = useState<{ account: string; projects: CodeProject[] }>();
  useEffect(() => {
    if (account === "") return;
    let on = true;
    client.home.codeProjects(account).then(({ projects }) => on && setKnown({ account, projects: projects.filter(({ archived }) => !archived) }), () => {});
    return () => void (on = false);
  }, [account]);
  return known?.account === account ? known.projects : [];
}

export function NewsFields({ when, server, setup, disabled, set }: { when: FromNews; server: Server | undefined; setup: Setup | undefined; disabled: boolean; set: (next: FromNews) => void }) {
  const { accounts } = useWatches();
  const own = server?.key === "";
  const good = own ? accounts.filter(({ state }) => state === "ok") : [];
  const account = own ? accounts.find(({ id }) => id === when.account) : undefined;
  const projects = useProjects(account ? account.id : "");
  // The list of projects may come after the setup was chosen.
  const guess = projects.find(({ path }) => path.split("/").at(-1) === setup?.project.name)?.path;
  useEffect(() => {
    if (when.account === "" && good.length > 0) set({ ...when, account: good[0]!.id });
  }, [good[0]?.id, when.account]);
  useEffect(() => {
    if (when.project === "" && guess !== undefined) set({ ...when, project: guess });
  }, [guess]);
  if (!own && when.account === "") return <p className="form-note warning" data-testid="schedule-no-account">{server ? `The accounts of this app are not on ${serverName(server)}.` : ""} Choose this computer under Server. It looks with your account, so it has to be on.</p>;
  if (own && good.length === 0 && !account) return <p className="form-note warning" data-testid="schedule-no-account">No account is connected. Connect GitHub or GitLab in the Marketplace first.</p>;
  return (
    <>
      <div className="schedule-two">
        <div className="schedule-field">
          <span>Account</span>
          <Choice<string> testId="schedule-account" label="Account" disabled={disabled || good.length === 0} value={when.account} text={account ? asWhom(account) : own ? "Choose an account" : "An account there"} options={good.map((one: CodeAccount) => ({ value: one.id, name: asWhom(one) }))} pick={(id) => set({ ...when, account: id, project: "" })} />
        </div>
        <label>Project<input type="text" className="value-field" data-testid="schedule-project" list="schedule-projects" placeholder="acme/storefront" spellCheck={false} autoComplete="off" maxLength={300} value={when.project} readOnly={disabled} onChange={(event) => set({ ...when, project: event.target.value })} /></label>
        <datalist id="schedule-projects">{projects.map(({ path }) => <option key={path} value={path} />)}</datalist>
      </div>
      <div className="schedule-news" role="group" aria-label="What starts it">
        {NEWS.map((one) => {
          const name = newsName(one, account?.kind);
          return <label key={one} className="request-draft"><input type="checkbox" data-testid="schedule-news-kind" data-kind={one} checked={when.what.includes(one)} disabled={disabled} onChange={() => set({ ...when, what: NEWS.filter((kind) => (kind === one ? !when.what.includes(one) : when.what.includes(kind))) })} />{name[0]!.toUpperCase() + name.slice(1)}</label>;
        })}
      </div>
      <label className="request-draft"><input type="checkbox" data-testid="schedule-everyone" checked={when.everyone} disabled={disabled} onChange={(event) => set({ ...when, everyone: event.currentTarget.checked })} />Also from people outside the project</label>
      {when.everyone && <p className="form-note warning">Anybody who can write there can then start your agent, and that costs money. The limits below still count.</p>}
      <p className="form-note">ADE looks every 5 minutes. What is there now starts nothing. Each new thing starts one run, and comments of this account itself don't count. The task can have {NEWS_NAMES.map((name, i) => <span key={name}>{i === 0 ? "" : i === NEWS_NAMES.length - 1 ? " and " : ", "}<code>{`{{${name}}}`}</code></span>)}.</p>
    </>
  );
}

export const RequestNote = ({ server }: { server: Server | undefined }) => (
  <p className="form-note">A program on {server ? serverName(server) : "the server"} sends a request, such as a Git hook or a script. Nothing from outside reaches it. You get the address and the key after you save. The task can have a field of its JSON, such as <code>{"{{branch}}"}</code>.</p>
);
/** In the place of the commands that run without asking. */
export const AskNote = () => (
  <ul className="facts" data-testid="schedule-asks"><li><Icon name="shield" /><span>Other people write what is in it. So the agent asks before each command, each edit and each tool of an app, whatever the setup and its apps say. The run then ends as <b>Needs you</b>, and the agent waits for your answer, at most 2 of them on one server. What its own settings let it run, it runs without asking, also a command that you once allowed for always.</span></li></ul>
);

/** In the page of a schedule: what starts it, and whether ADE can see that. */
export function StartsSection({ one, server, now, away, load }: { one: Scheduled; server: Server; now: number; away: boolean; load: () => Promise<void> }) {
  const [asking, setAsking] = useState(false);
  const { accounts } = useWatches();
  const { when, events } = one;
  if (!events || (when.kind !== "news" && when.kind !== "request")) return null;
  const account = when.kind === "news" && server.key === "" ? accounts.find(({ id }) => id === when.account) : undefined;
  return (
    <section className="schedule-may schedule-starts" aria-label="What starts it" data-testid="schedule-starts">
      <h3>What starts it</h3>
      <ul className="facts">
        {when.kind === "news" ? (
          <>
            <li>{account ? <AppIcon app={account.kind} /> : <Icon name="clock" />}<span data-testid="schedule-looked">{account ? `${asWhom(account)} looks` : "ADE looks"} every 5 minutes, {events.lookedAt === null ? "and has not looked yet" : `last ${momentWords(events.lookedAt, now).replace(/^Today /, "at ")}`}</span></li>
            {when.everyone && <li className="warn"><Icon name="alert" /><span>Also things of people outside the project. They can start your agent, and that costs money</span></li>}
          </>
        ) : (
          <>
            {events.address !== null && <li><Icon name="link" /><span><code className="code-order" data-testid="schedule-address">{shown(events.address)}</code></span><CopyButton text={events.address} label="Copy the address" /></li>}
            <li className={events.hasKey ? undefined : "warn"}><Icon name="key" /><span data-testid="schedule-key-state">{events.hasKey ? "Each request needs its key" : "It needs a key before anything can start it"}</span><button type="button" className="secondary" data-testid="schedule-key" disabled={away} onClick={() => setAsking(true)}>{events.hasKey ? "New key" : "Make a key"}</button></li>
          </>
        )}
        {events.waiting > 0 && <li><Icon name="clock" /><span data-testid="schedule-waiting">{events.waiting === 1 ? "1 event waits for its turn" : `${events.waiting.toLocaleString("en")} events wait for their turn`}</span></li>}
        {events.problem !== null && <li className="warn"><Icon name="alert" /><span data-testid="schedule-event-problem">{shown(events.problem)}</span></li>}
      </ul>
      {asking && <KeyDialog one={one} server={server} load={load} close={() => setAsking(false)} />}
    </section>
  );
}

/** The key is only here, until the dialog closes. */
function KeyDialog({ one, server, load, close }: { one: Scheduled; server: Server; load: () => Promise<void>; close: () => void }) {
  const [had] = useState(one.events?.hasKey === true);
  const [made, setMade] = useState<{ address: string; key: string }>();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const make = () => {
    setBusy(true);
    setProblem("");
    client.at(server.key).scheduleKey(one.id).then((next) => {
      setMade(next);
      void load();
    }, (error: unknown) => setProblem(words(error))).finally(() => setBusy(false));
  };
  const command = made && `curl -H "Authorization: Bearer $KEY" --data '${sampleOf(one.setup.text)}' ${made.address}`;
  return (
    <Dialog name="schedule-key-dialog" title={made ? "The key for requests" : had ? "Make a new key?" : "Make a key"} about={shown(one.name)} close={() => { if (!busy) close(); }}>
      {made ? (
        <>
          <div className="schedule-once"><code data-testid="schedule-new-key">{made.key}</code><CopyButton text={made.key} label="Copy the key" testId="schedule-copy-key" /></div>
          <p className="form-note warning">ADE shows it only now. Keep it where only your program can read it.</p>
          <p className="form-note">Such as this, with the key in <code>KEY</code>:</p>
          <div className="schedule-once"><code data-testid="schedule-example">{command}</code><CopyButton text={command!} label="Copy the command" /></div>
          <p className="form-note">It also takes the key as the secret of a webhook of GitHub or GitLab. These can only reach it when you bring them to {serverName(server)} yourself. Everybody who can cause the event there can then start runs, such as with a comment in a public project.</p>
        </>
      ) : (
        <ul className="facts">
          {had && <li className="warn"><Icon name="alert" /><span>The old key stops at once. Programs that have it can't start this any more.</span></li>}
          <li><Icon name="key" /><span>Who has the key can start runs on {serverName(server)}, and choose what the agent reads in them.</span></li>
          <li><Icon name="lock" /><span>ADE shows it once, and keeps it encrypted.</span></li>
        </ul>
      )}
      <p className="dialog-error" role="alert">{shown(problem)}</p>
      <div className="dialog-actions">
        {made ? <button type="button" className="primary" data-testid="schedule-key-done" onClick={close}>Done</button> : (
          <>
            <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
            <button type="button" className="primary" data-testid="schedule-key-make" disabled={busy} onClick={make}>{busy ? "Making it" : had ? "Make a new key" : "Make a key"}</button>
          </>
        )}
      </div>
    </Dialog>
  );
}
