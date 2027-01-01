import type { AdeClient, Environment, Project, Server, TerminalRun, Variable, Variables } from "@ade/client";
import { VariablesExist } from "@ade/client";
import { useCallback, useEffect, useRef, useState, useSyncExternalStore, type ClipboardEvent, type DragEvent, type FormEvent, type ReactNode } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { agentName, isMac, openSession } from "./app.ts";
import { getNow, subscribeNow } from "./clock.ts";
import { copyText } from "./copy.ts";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Back, Doubts } from "./doubts.tsx";
import { readEnv, startsPlain, type EnvEntry } from "./env-file.ts";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { PageView, SectionView, shown, words, type Row, type Section } from "./page.tsx";
import { awayWords, serverName } from "./server-words.ts";
import { PRIVATE, ValueField, type Field } from "./value-field.tsx";
import { allProjects, doubts, ENVIRONMENTS, list, MOST, nameProblem, placeWords, projectNames, PROMISE, sameAs, usableBy, valueProblem, whenWords, type Doubt } from "./variables.ts";

// The page Environment of one server: all variables, what used them, and the dialogs to add, replace, delete and import them.

type Kind = Variable["kind"];
const where = ({ project, environment }: Pick<Variable, "project" | "environment">) => placeWords(project && project.name, environment);

type Open = { do: "add" } | { do: "change" | "remove"; variable: Variable } | { do: "import" };
type VariablesState = ReturnType<typeof useVariables>;
function useVariables(from: AdeClient) {
  const connected = useSyncExternalStore(client.subscribeConnected, from.isConnected);
  const agents = useSyncExternalStore(client.subscribeAgents, from.agents);
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const now = useSyncExternalStore(subscribeNow, getNow);
  const [answer, setAnswer] = useState<Variables>();
  const [allowed, setAllowed] = useState<TerminalRun[]>([]);
  const [problem, setProblem] = useState("");
  const [project, setProject] = useState<string>();
  const [open, setOpen] = useState<Open>();
  const [done, setDone] = useState("");
  const turn = useRef(0);
  const load = useCallback(() => {
    const mine = ++turn.current;
    from.variables().then((next) => {
      if (mine !== turn.current) return;
      setAnswer(next);
      setProblem("");
    }, (error: unknown) => { if (mine === turn.current) setProblem(words(error)); });
  }, [from]);
  useEffect(() => {
    if (connected) load();
    return from.onVariables(load);
  }, [connected, load]);
  useEffect(() => {
    let stopped = false;
    const look = () => from.runs().then(({ allowed }) => { if (!stopped) setAllowed(allowed); }, (error: unknown) => console.warn("runs", words(error)));
    if (connected) void look();
    const stop = from.onRuns(() => void look());
    return () => {
      stopped = true;
      stop();
    };
  }, [connected, from]);
  /** Something that needs no dialog. */
  const ask = (done: Promise<unknown>) => void done.then(load, (error: unknown) => setProblem(words(error)));
  const start = (next: Open) => {
    setDone("");
    setOpen(next);
  };
  const finish = (said: string) => {
    setDone(said);
    setOpen(undefined);
    load();
  };
  return { from, connected, answer, allowed, ask, problem, load, agents, sessions, now, project, setProject, open, start, close: () => setOpen(undefined), done, finish };
}

/** The variables of one server. With several, each one has its own. */
export function EnvironmentPage({ server, servers, pick }: { server: Server; servers: Server[]; pick: (key: string) => void }) {
  const state = useVariables(client.at(server.key));
  const { from, connected, answer, allowed, ask, problem, load, agents, sessions, now, start, done } = state;
  const all = answer?.variables ?? [];
  const projects = allProjects(answer?.projects ?? [], all);
  const names = projectNames(projects);
  const project = state.project !== undefined && names.has(state.project) ? state.project : undefined;
  const filter = (key: string | undefined, name: string) => (
    <button key={key ?? ""} type="button" data-testid="variable-filter" aria-pressed={key === project} onClick={() => state.setProject(key)}>{name}</button>
  );
  const row = (variable: Variable): Row => {
    const { id, name, kind, value, usedAt, unseen } = variable;
    const secret = kind === "secret";
    const broken = answer!.broken.includes(id);
    return {
      id: `variable-${id}`, testId: "variable", dataName: name,
      name: secret || value === null ? name : `${name} = ${value}`, icon: <Icon name={secret ? "lock" : "terminal"} />,
      about: unseen ? `Secret for ${where(variable)}. Someone added it in a terminal, and an agent can do that, too` : secret ? `Secret for ${where(variable)}` : `Plain variable for ${where(variable)}. Agents can read it`, words: "environment variable",
      state: broken ? { words: "Can't be opened", tone: "needs_you" } : unseen ? { words: "Is this yours?", tone: "needs_you" } : secret ? { words: usedAt === null ? "Never used" : `Used ${whenWords(usedAt, now)}`, tone: "info" } : undefined,
      control: (
        <>
          {unseen && <button type="button" className="secondary" data-testid="variable-accept" aria-label={`Accept ${name}`} onClick={() => ask(from.acceptVariable(id))}>Yes</button>}
          <button type="button" className="secondary" data-testid="variable-replace" aria-label={`${secret || broken ? "Replace" : "Edit"} ${name}`} onClick={() => start({ do: "change", variable })}>{secret || broken ? "Replace" : "Edit"}</button>
          <button type="button" className="icon-button" data-testid="variable-remove" aria-label={`Delete ${name}`} title="Delete" onClick={() => start({ do: "remove", variable })}><Icon name="remove" /></button>
        </>
      ),
    };
  };
  const visible = usableBy(all, project);
  const sections: Section[] = [
    {
      title: "", rows: visible.map(row),
      note: (
        <>
          {problem ? <p className="settings-note">{problem} <button type="button" className="quiet-button" onClick={load}>Try again</button></p>
            : !answer ? <p className="settings-note">{connected ? "Loading" : awayWords(server)}</p>
            : all.length === 0 ? <p className="settings-note">There are none yet. Add one here, or type it when an agent asks for it.</p>
            : visible.length === 0 && <p className="settings-note">This project has none.</p>}
          <p className="settings-note" role="status" data-testid="variable-done">{done}</p>
        </>
      ),
    },
    {
      title: "Recent use",
      rows: (answer?.uses ?? []).map((use, i) => ({
        id: `use-${i}`, testId: "variable-use", name: use.command, icon: use.agent === "" ? <Icon name="terminal" /> : <AgentIcon name={agentName(use.agent, server.key)} icon={agents?.find(({ id }) => id === use.agent)?.icon} />,
        about: [use.agent === "" ? `In a terminal, with ${list(use.names)}` : `${agentName(use.agent, server.key)} used ${list(use.names)}`, use.exitCode === null ? "ended early" : use.exitCode !== 0 && `exit ${use.exitCode}`].filter(Boolean).join(", "),
        state: { words: whenWords(use.at, now), tone: "info" },
        control: sessions.some(({ id }) => id === use.sessionId) && <button type="button" className="secondary" onClick={() => openSession(use.sessionId)}>Open session</button>,
      })),
      note: <p className="settings-note">{answer?.uses.length === 0 && "No command used a secret yet. "}{PROMISE} So use test values only.</p>,
    },
    {
      title: "In your own terminal", rows: allowed.map((run) => ({
        id: `allowed-${run.id}`, testId: "allowed-run", name: run.command, icon: <Icon name="terminal" />, about: `May run again in ${shown(run.folder)} with ${list(run.names)}, ${run.environment}`,
        control: <button type="button" className="secondary" data-testid="allowed-stop" aria-label={`Ask again before ${run.command}`} onClick={() => ask(from.forgetRun(run.id))}>Stop allowing</button>,
      })),
      note: answer && <TerminalHelp programs={answer.programs} />,
    },
  ];
  return (
    <>
      <PageView
        name="Environment" about="Type a value once, then choose which projects can use it." testId="variables-page"
        action={<button type="button" className="primary with-icon" data-testid="variable-add" disabled={!answer} onClick={() => start({ do: "add" })}><Icon name="plus" />Add variable</button>}
      >
        {servers.length > 1 && (
          <div className="filters">
            <div role="group" aria-label="Servers">{servers.map(({ key, name }) => <button key={key} type="button" data-testid="variable-server" aria-pressed={key === server.key} onClick={() => pick(key)}>{shown(name)}</button>)}</div>
          </div>
        )}
        <div className="filters">
          <div role="group" aria-label="Projects">{filter(undefined, "All")}{projects.map(({ key }) => filter(key, names.get(key)!))}</div>
          <button type="button" className="quiet-button with-icon" data-testid="variable-import" disabled={!answer} onClick={() => start({ do: "import" })}><Icon name="download" />Import .env</button>
        </div>
        {sections.map((section) => <SectionView key={section.title} section={section} />)}
      </PageView>
      <VariableDialogs state={state} server={server} />
    </>
  );
}

const COMMANDS = [["ade run -- pnpm db:migrate", "Runs a command with the secrets of this project. ADE asks you first"], ["ade secret set DATABASE_URL", "Asks for a new secret, and hides what you type"]] as const;
/** In quotes for a shell. */
const quoted = (text: string) => `'${text.replaceAll("'", "'\\''")}'`;

function TerminalHelp({ programs }: { programs: string }) {
  const [copied, setCopied] = useState(false);
  // Last, so that nothing in that folder can take the place of another program.
  const line = `export PATH="$PATH":${quoted(programs)}`;
  return (
    <div className="terminal-help" data-testid="terminal-help">
      <dl>{COMMANDS.map(([command, about]) => <div key={command}><dt>{command}</dt><dd>{about}</dd></div>)}</dl>
      <p className="settings-note">Your shell finds <span className="code-order">ade</span> after you add this line to its settings, such as <span className="code-order">~/.zshrc</span>. ADE doesn't change that file.</p>
      <div className="terminal-line">
        <code className="copy-path code-order">{shown(line)}</code>
        <button type="button" className="secondary" data-testid="terminal-copy" onClick={() => setCopied(copyText(line))}>{copied ? "Copied" : "Copy"}</button>
      </div>
      <p className="settings-note">The command gets no input, and its output comes back without the values. A program of an agent can also ask for this, so look at each command before you allow it.</p>
    </div>
  );
}

/** The open dialog of the page. */
function VariableDialogs({ state, server }: { state: VariablesState; server: Server }) {
  const { from, open, answer, project, close, finish } = state;
  if (!open || !answer) return null;
  const projects = allProjects(answer.projects, answer.variables);
  const first = project ?? answer.projects[0]?.key ?? null;
  const common = { from, on: server.key === "" ? "this computer" : serverName(server), variables: answer.variables, projects, close, finish };
  switch (open.do) {
    case "add": return <VariableDialog {...common} first={first} />;
    case "change": return <VariableDialog key={open.variable.id} {...common} first={first} variable={open.variable} />;
    case "remove": return <RemoveDialog from={from} variable={open.variable} close={close} finish={finish} />;
    case "import": return <ImportDialog {...common} first={first} />;
  }
}

type DialogProps = { from: AdeClient; /** Where ADE keeps them. */ on: string; variables: Variable[]; projects: Project[]; /** The project that is chosen at first. */ first: string | null; close: () => void; finish: (said: string) => void };

/** Who can use it: one project or all, and where. */
function PlaceMenus({ projects, project, environment, change, disabled }: { projects: Project[]; project: string | null; environment: Environment | null; change: (place: { project: string | null; environment: Environment | null }) => void; disabled: boolean }) {
  const names = projectNames(projects);
  const menu = <T extends string | null>(testId: string, label: string, chosen: T, choices: [T, string][], pick: (value: T) => void, icon: ReactNode) => (
    <Menu testId={testId} className="pill strong" disabled={disabled} button={<>{icon}<span className="cut">{choices.find(([value]) => value === chosen)![1]}</span><Icon name="down" size={14} /></>}>
      {(close) => (
        <div role="menu" aria-label={label} className="menu-items">
          {choices.map(([value, name]) => (
            <button key={value ?? ""} type="button" role="menuitemradio" aria-checked={value === chosen} data-testid={`${testId}-choice`} data-value={value ?? "all"} onClick={() => { pick(value); close(); }}>
              <span>{name}</span>
              {value === chosen && <Icon name="check" />}
            </button>
          ))}
        </div>
      )}
    </Menu>
  );
  return (
    <div className="places">
      {menu<string | null>("variable-project", "Project", project, [...projects.map(({ key }): [string, string] => [key, names.get(key)!]), [null, "All projects"]], (next) => change({ project: next, environment }), <Icon name="project" />)}
      {menu<Environment | null>("variable-environment", "Environment", environment, ENVIRONMENTS, (next) => change({ project, environment: next }), undefined)}
    </div>
  );
}

function KindSwitch({ name, kind, change, disabled }: { name: string; kind: Kind; change: (kind: Kind) => void; disabled: boolean }) {
  return (
    <div className="segments" role="radiogroup" aria-label={`Kind of ${name}`} data-testid="variable-kind">
      {(["secret", "plain"] as const).map((one) => (
        <label key={one}><input type="radio" name={`kind-${name}`} value={one} checked={kind === one} disabled={disabled} onChange={() => change(one)} />{one === "secret" ? "Secret" : "Plain"}</label>
      ))}
    </div>
  );
}

/** Adds a variable, or gives one a new value. What is typed is only in the field. */
function VariableDialog({ from, on, variables, projects, first, variable, close, finish }: DialogProps & { variable?: Variable }) {
  const [kind, setKind] = useState<Kind>(variable?.kind ?? "secret");
  const [place, setPlace] = useState({ project: first, environment: "development" as Environment | null });
  const [problem, setProblem] = useState("");
  const [doubt, setDoubt] = useState<Doubt[]>();
  const [busy, setBusy] = useState(false);
  const nameField = useRef<HTMLInputElement>(null);
  const field = useRef<Field>(null);
  const form = useRef<HTMLFormElement>(null);
  const broken = variable?.kind === "plain" && variable.value === null;
  useEffect(() => (variable ? field : nameField).current!.focus(), [variable]);

  const typedName = () => variable?.name ?? nameField.current!.value.trim();
  const exists = (name: string): Doubt => ({
    id: "exists", title: `${name} exists already`, brief: "",
    about: `There is one for ${placeWords(projects.find(({ key }) => key === place.project)?.name ?? null, place.environment)}. Saving replaces its value.`,
  });
  const save = async (sure: boolean) => {
    const name = typedName();
    const { value } = field.current!;
    const wrongName = variable ? undefined : nameProblem(name);
    const wrong = wrongName ?? valueProblem(value);
    if (wrong !== undefined) {
      setProblem(wrong);
      (wrongName === undefined ? field : nameField).current!.focus();
      return;
    }
    const there = !variable && sameAs(variables, name, place.project, place.environment) !== undefined;
    const found = [...doubts(value, kind), ...(there ? [exists(name)] : [])];
    setProblem("");
    if (!sure && found.length > 0) return setDoubt(found);
    setBusy(true);
    try {
      if (variable) await from.changeVariable(variable.id, { value, ...(kind === variable.kind ? {} : { kind }) });
      else await from.addVariables([{ name, kind, value, ...place }], doubt?.some(({ id }) => id === "exists") === true);
    } catch (error) {
      setBusy(false);
      if (error instanceof VariablesExist) return setDoubt([exists(name)]);
      setDoubt(undefined);
      return setProblem(words(error));
    }
    field.current!.value = "";
    finish(`${name} is saved.${kind === "plain" ? " Agents get it at their next start." : ""}`);
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!busy && !doubt) void save(false);
  };
  const again = () => {
    setDoubt(undefined);
    requestAnimationFrame(() => field.current?.focus());
  };
  const onlyExists = doubt?.every(({ id }) => id === "exists") === true;
  const title = doubt ? doubt[0]!.title : !variable ? "Add a variable" : variable.kind === "secret" || broken ? `Replace ${variable.name}` : `Edit ${variable.name}`;
  const about = doubt ? (variable?.name ?? typedName()) : variable ? `${variable.kind === "secret" ? "Secret" : "Plain variable"} for ${where(variable)}` : `ADE keeps it on ${on}`;
  return (
    <Dialog name="variable-dialog" title={title} about={about} close={close}>
      <form ref={form} className="variable-form" hidden={doubt !== undefined} onSubmit={submit}>
        {!variable && (
          <label>
            Name
            <input {...PRIVATE} ref={nameField} type="text" className="value-field" data-testid="variable-name" maxLength={200} readOnly={busy} placeholder="DATABASE_URL" onInput={() => setProblem("")} />
          </label>
        )}
        <div>
          <div className="value-label">{variable ? "New value" : "Value"}{!(variable?.kind === "secret") && <KindSwitch name={variable?.name ?? "this variable"} kind={kind} change={setKind} disabled={busy} />}</div>
          <ValueField field={field} secret={kind === "secret"} testId="variable-value" start={variable?.value ?? ""} off={busy} changed={() => setProblem("")} enter={() => form.current!.requestSubmit()} />
          <p className="form-note">{kind === "secret" ? "Secret. You can replace it later, but not read it." : "Plain. You and every agent of these projects can read it."}</p>
        </div>
        {!variable && <div><div className="value-label">Who can use it</div><PlaceMenus projects={projects} {...place} change={setPlace} disabled={busy} /></div>}
        <p className="dialog-error" role="alert" data-testid="variable-problem">{problem}</p>
        <div className="dialog-actions">
          <button type="button" className="refuse" onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="variable-save" disabled={busy}>{busy ? "Saving" : "Save"}</button>
        </div>
      </form>
      {doubt && (
        <div className="variable-form" role="alert">
          <Doubts doubts={doubt} />
          <div className="dialog-actions">
            <button type="button" className="refuse" data-testid="variable-anyway" disabled={busy} onClick={() => void save(true)}>{busy ? "Saving" : onlyExists ? "Replace it" : "Save anyway"}</button>
            <Back words={onlyExists ? "Go back" : "Use another value"} testId="variable-another" back={again} />
          </div>
        </div>
      )}
    </Dialog>
  );
}

function RemoveDialog({ from, variable, close, finish }: { from: AdeClient; variable: Variable; close: () => void; finish: (said: string) => void }) {
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const remove = () => {
    setBusy(true);
    from.removeVariable(variable.id).then(() => finish(`${variable.name} is deleted.`), (error: unknown) => {
      setBusy(false);
      setProblem(words(error));
    });
  };
  const secret = variable.kind === "secret";
  return (
    <Dialog name="variable-question" title={`Delete ${variable.name}?`} about={`${secret ? "Secret" : "Plain variable"} for ${where(variable)}`} close={close}>
      <p>{secret ? "Commands can't use it any more, and ADE can't bring the value back." : "Agents that work now keep it until their next start."}</p>
      <p className="dialog-error" role="alert">{problem}</p>
      <div className="dialog-actions">
        <button type="button" className="secondary error" data-testid="variable-remove-sure" disabled={busy} onClick={remove}>{busy ? "Deleting" : "Delete"}</button>
        <Back words="Keep it" testId="variable-keep" back={close} />
      </div>
    </Dialog>
  );
}

const LARGEST = 1_048_576;
/** What the dialog shows of a file. The values are not in here. */
type Read = { from: string; names: string[]; unread: number[] };

/** A .env file is read here in the page. Its values are never shown, and they are gone when the dialog closes. */
function ImportDialog({ from, variables, projects, first, close }: DialogProps) {
  const [read, setRead] = useState<Read>();
  const [place, setPlace] = useState({ project: first, environment: "development" as Environment | null });
  const [kinds, setKinds] = useState<Record<string, Kind>>({});
  const [ticks, setTicks] = useState<Record<string, boolean>>({});
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const [dragged, setDragged] = useState(false);
  const [saved, setSaved] = useState<number>();
  const entries = useRef<EnvEntry[]>([]);
  const zone = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  useEffect(() => {
    zone.current!.focus();
    return () => void (entries.current = []);
  }, []);

  const take = (text: string, from: string) => {
    const file = readEnv(text);
    if (file.entries.length === 0) return setProblem(`There is no variable in ${from}`);
    entries.current = file.entries;
    setProblem("");
    setRead({ from, names: file.entries.map(({ name }) => name), unread: file.unread });
  };
  const open = (file: File | undefined) => {
    if (!file) return;
    if (file.size > LARGEST) return setProblem("This file is too large for a .env file");
    file.text().then((text) => take(text, shown(file.name)), () => setProblem("The file could not be read"));
  };
  const paste = (event: ClipboardEvent) => {
    event.preventDefault();
    const [file] = event.clipboardData.files;
    if (file) open(file);
    else take(event.clipboardData.getData("text/plain"), "what you pasted");
  };
  const drag = (event: DragEvent) => {
    if (!event.dataTransfer.types.includes("Files")) return;
    event.preventDefault();
    setDragged(event.type === "dragover");
    if (event.type === "drop") open(event.dataTransfer.files[0]);
  };

  if (saved !== undefined) {
    return (
      <Dialog name="import-dialog" title={saved === 1 ? "1 variable is saved" : `${saved} variables are saved`} about="You find them on this page" close={close}>
        <ul className="facts"><li className="warn"><Icon name="alert" /><span data-testid="import-after">Agents can still open the file. Delete it when you no longer need it.</span></li></ul>
        <div className="dialog-actions"><Back words="Done" testId="import-done" back={close} /></div>
      </Dialog>
    );
  }
  if (!read) {
    return (
      <Dialog name="import-dialog" title="Import a .env file" about="It is read here, and its values stay hidden" close={close}>
        <div ref={zone} className="drop-zone" data-testid="import-drop" data-dragged={dragged || undefined} tabIndex={0} role="group" aria-label="Drop or paste a .env file" onPaste={paste} onDragOver={drag} onDragLeave={drag} onDrop={drag}>
          <Icon name="download" size={20} />
          <p>Drop the file here, or paste its text with {isMac ? "⌘V" : "Ctrl+V"}</p>
          <button type="button" className="secondary" onClick={() => picker.current!.click()}>Choose a file</button>
          <input ref={picker} type="file" hidden data-testid="import-file" onChange={(event) => { open(event.currentTarget.files?.[0]); event.currentTarget.value = ""; }} />
          {isMac && <p className="form-note">⌘⇧. shows hidden files such as .env in the window for choosing</p>}
        </div>
        <p className="dialog-error" role="alert" data-testid="import-problem">{problem}</p>
      </Dialog>
    );
  }

  const rows = entries.current.map(({ name, value, again, refers }) => {
    const wrong = nameProblem(name) ?? (value === "" ? "It has no value" : valueProblem(value));
    const kind = kinds[name] ?? (startsPlain(name) ? "plain" : "secret");
    const there = sameAs(variables, name, place.project, place.environment);
    // A secret can't become plain again.
    const kept = there?.kind === "secret" ? "secret" : kind;
    const found = wrong ? [] : doubts(value, kept);
    const ticked = wrong === undefined && (ticks[name] ?? (!there && !found.some(({ id }) => id === "live")));
    const notes = wrong ? [wrong] : [
      there && (ticked ? "Replaces the one that you have" : "Exists already"), ...found.map(({ brief }) => brief),
      again && "Twice in the file, this is the last one", refers && "Has a $ name in it, which ADE doesn't fill in",
    ].filter(Boolean);
    return { name, value, kind: kept, fixed: there?.kind === "secret", there: there !== undefined, wrong, ticked, notes, warn: wrong !== undefined || there !== undefined || found.length > 0 };
  });
  const chosen = rows.filter(({ ticked }) => ticked);
  const save = () => {
    if (chosen.length > MOST) return setProblem(`ADE takes at most ${MOST} at once`);
    setBusy(true);
    setProblem("");
    from.addVariables(chosen.map(({ name, kind, value }) => ({ name, kind, value, ...place })), chosen.some(({ there }) => there)).then(() => {
      entries.current = [];
      setSaved(chosen.length);
    }, (error: unknown) => {
      setBusy(false);
      setProblem(error instanceof VariablesExist ? `Something changed in the meantime: ${list(error.names)} ${error.names.length === 1 ? "exists" : "exist"} already` : words(error));
    });
  };
  const { unread } = read;
  return (
    <Dialog name="import-dialog" title={`Import ${chosen.length} ${chosen.length === 1 ? "variable" : "variables"}`} about={`From ${read.from}`} close={close}>
      <PlaceMenus projects={projects} {...place} change={setPlace} disabled={busy} />
      <ul className="import-rows">
        {rows.map(({ name, kind, fixed, wrong, ticked, notes, warn }) => (
          <li key={name} data-testid="import-row" data-name={name}>
            <label>
              <input type="checkbox" checked={ticked} disabled={wrong !== undefined || busy} onChange={() => setTicks({ ...ticks, [name]: !ticked })} />
              <span><span className="import-name">{shown(name)}</span>{notes.length > 0 && <small className={warn ? "warning" : undefined}>{notes.join(". ")}</small>}</span>
            </label>
            {wrong === undefined && <KindSwitch name={name} kind={kind} change={(next) => setKinds({ ...kinds, [name]: next })} disabled={busy || fixed} />}
          </li>
        ))}
      </ul>
      {unread.length > 0 && <p className="form-note warning" data-testid="import-unread">{unread.length === 1 ? `Line ${unread[0]} was not understood, so it is left out` : `Lines ${list(unread.slice(0, 20).map(String))}${unread.length > 20 ? " and more" : ""} were not understood, so they are left out`}</p>}
      <p className="form-note">You can replace a secret later, but not read it. Agents can read plain variables.</p>
      <p className="dialog-error" role="alert">{problem}</p>
      <div className="dialog-actions">
        <button type="button" className="refuse" onClick={close}>Cancel</button>
        <button type="button" className="primary" data-testid="import-save" disabled={busy || chosen.length === 0} onClick={save}>{busy ? "Saving" : "Import"}</button>
      </div>
    </Dialog>
  );
}
