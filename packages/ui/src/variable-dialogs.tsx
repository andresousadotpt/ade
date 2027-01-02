import type { Environment, Server, Variable } from "@ade/client";
import { VariablesExist } from "@ade/client";
import { useEffect, useMemo, useRef, useState, type ClipboardEvent, type DragEvent, type FormEvent, type ReactNode } from "react";
import { choiceOf, clientsWith, idFor, thereAlready, unsureWith, whyNot, type Choice, type Spread } from "./all-variables.ts";
import { computer, isMac } from "./app.ts";
import { client } from "./core.ts";
import { nameWithKey } from "./backup-names.ts";
import { Dialog } from "./dialog.tsx";
import { Back, Doubts } from "./doubts.tsx";
import { readEnv, startsPlain, type EnvEntry } from "./env-file.ts";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { shown, words } from "./page.tsx";
import { boxesOn, isAlone, passOn, recipientOf, send, takeAway, type Book } from "./save-variables.ts";
import { awayWords, serverName } from "./server-words.ts";
import { openWords, ServerTicks, type OwnValues, type Tick } from "./server-ticks.tsx";
import { PRIVATE, ValueField, type Field } from "./value-field.tsx";
import { doubts, ENVIRONMENTS, list, MOST, nameProblem, placeWords, valueProblem, type Doubt } from "./variables.ts";

// The dialogs of the page Environment: add, replace, choose servers, delete and import.

type Kind = Variable["kind"];
export const where = ({ project, environment }: Pick<Spread, "project" | "environment">) => placeWords(project, environment);

export type Open = { do: "add" } | { do: "change" | "remove" | "servers"; variable: Spread } | { do: "import" };
type DialogProps = { book: Book; /** The project that is chosen at first. */ first: string | null; close: () => void; finish: (said: string) => void };

export function VariableDialogs({ open, ...common }: DialogProps & { open: Open }) {
  switch (open.do) {
    case "add": return <VariableDialog {...common} />;
    case "change": return <VariableDialog key={open.variable.key} {...common} variable={open.variable} />;
    case "servers": return <ServersDialog {...common} variable={open.variable} />;
    case "remove": return <RemoveDialog {...common} variable={open.variable} />;
    case "import": return <ImportDialog {...common} />;
  }
}

type Place = { project: string | null; environment: Environment | null };
/** Who can use it: one project or all, and where. */
function PlaceMenus({ choices, project, environment, change, disabled }: Place & { choices: Choice[]; change: (place: Place) => void; disabled: boolean }) {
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
      {menu<string | null>("variable-project", "Project", project, [...choices.map(({ key, name }): [string, string] => [key, name]), [null, "All projects"]], (next) => change({ project: next, environment }), <Icon name="project" />)}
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

/** The servers that can get something for this project, and why the others can't. */
function ticksFor(book: Book, choice: Choice | null, servers = book.servers): Tick[] {
  return servers.map((server) => {
    const off = whyNot(server, book.answers.get(server.key), recipientOf(book, server), choice);
    return { server, ...(off === undefined ? (server.state === "ready" ? {} : { about: `${awayWords(server)}. It gets this when it is back` }) : { off }) };
  });
}
const CLAIMED = "Only this server itself says that it has this. Choose it only if you gave it this variable";
const UNKNOWN = "It can't be told which project this is there";
const claims = { about: CLAIMED, warning: true };
const usable = (ticks: Tick[], chosen: ReadonlySet<string>): Server[] => ticks.filter(({ server, off }) => off === undefined && chosen.has(server.key)).map(({ server }) => server);
const away = (servers: Server[]): string => {
  const names = servers.filter(({ state }) => state !== "ready").map(serverName);
  return names.length === 0 ? "" : ` ${list(names)} ${names.length === 1 ? "gets it when it is" : "get it when they are"} back.`;
};

/** Adds a variable, or gives one a new value. What is typed is only in the fields. */
function VariableDialog({ book, first, variable, close, finish }: DialogProps & { variable?: Spread }) {
  const alone = isAlone(book);
  const [kind, setKind] = useState<Kind>(variable?.kind ?? "secret");
  const [place, setPlace] = useState<Place>({ project: first, environment: "development" });
  const [chosen, setChosen] = useState<ReadonlySet<string>>(() => new Set(variable ? variable.on.filter(({ claimed }) => !claimed).map(({ server }) => server.key) : [book.servers[0]!.key]));
  const [ownKeys, setOwnKeys] = useState<ReadonlySet<string>>(new Set());
  const [problem, setProblem] = useState("");
  const [doubt, setDoubt] = useState<Doubt[]>();
  const [busy, setBusy] = useState(false);
  const nameField = useRef<HTMLInputElement>(null);
  const field = useRef<Field>(null);
  const own = useRef<OwnValues>(new Map());
  const form = useRef<HTMLFormElement>(null);
  const broken = variable?.kind === "plain" && variable.on.every((one) => one.broken);
  useEffect(() => (variable ? field : nameField).current!.focus(), [variable]);

  const choice = variable ? null : place.project === null ? null : (book.choices.find(({ key }) => key === place.project) ?? null);
  /** The project of the variable, for a server that doesn't say where it has it. */
  const same = variable && choiceOf(book.choices, variable);
  const ticks: Tick[] = !variable ? ticksFor(book, choice) : [...variable.on.map(({ server, broken, claimed }): Tick => {
    const off = whyNot(server, book.answers.get(server.key), recipientOf(book, server), null);
    return { server, ...(off === undefined ? (claimed ? claims : broken ? { about: "It can't open what it has", warning: true } : {}) : { off }) };
  }), ...variable.sealedFor.map(({ server, claimed }): Tick => {
    const off = whyNot(server, book.answers.get(server.key), recipientOf(book, server), same ?? null) ?? (variable.project !== null && !same ? UNKNOWN : undefined);
    return { server, ...(off !== undefined ? { off } : claimed ? claims : {}) };
  })];
  const servers = usable(ticks, chosen);
  const clients = variable ? clientsWith(variable) : [];
  const environment = variable ? variable.environment : place.environment;
  const typedName = () => variable?.name ?? nameField.current!.value.trim();
  const there = (name: string) => thereAlready(book.all, name, choice, environment, alone ? [""] : servers.map(({ key }) => key));
  const exists = (name: string, on: string[]): Doubt => ({
    id: "exists", title: `${name} exists already`, brief: "",
    about: `There is one for ${placeWords(choice?.name ?? null, place.environment)}${alone ? "" : ` on ${list(on)}`}. Saving replaces its value.`,
  });
  const projectOn = (server: Server): string | null => {
    const held = variable?.on.find((one) => one.server.key === server.key);
    return held ? (held.variable.project?.key ?? null) : ((variable ? same : choice)?.at.get(server.key) ?? null);
  };

  const save = async (sure: boolean) => {
    const name = typedName();
    const values = new Map(servers.map(({ key }) => [key, (ownKeys.has(key) ? own.current.get(key) : undefined) ?? field.current!]));
    const fields = alone ? [field.current!] : [...new Set(values.values())];
    const stop = (wrong: string, where: HTMLElement) => {
      setProblem(wrong);
      where.focus();
    };
    const wrongName = variable ? undefined : nameProblem(name);
    if (wrongName !== undefined) return stop(wrongName, nameField.current!);
    if (!alone && servers.length === 0) return setProblem("Choose at least one server");
    const wrong = fields.find((one) => valueProblem(one.value) !== undefined);
    if (wrong) return stop(valueProblem(wrong.value)!, wrong);
    const replaced = variable ? new Map<string, Variable>() : there(name);
    const names = servers.filter(({ key }) => replaced.has(key)).map(serverName);
    const shows = kind === "plain" && [...replaced.values()].some((old) => old.kind === "secret");
    if (shows && !alone) return setProblem(`${name} is a secret on ${list(names)}, and can't become plain there`);
    const looks = new Map(fields.flatMap(({ value }) => doubts(value, kind)).map((one) => [one.id, one]));
    const found = [...looks.values(), ...(replaced.size > 0 ? [exists(name, names)] : [])];
    setProblem("");
    if (!sure && found.length > 0) return setDoubt(found);
    setBusy(true);
    try {
      if (!alone) {
        const id = variable?.id ?? idFor(book.all, replaced, name, choice?.name ?? null, environment);
        await send(book, [{ entry: { id, name, kind, environment }, places: servers.map((server) => ({ server, project: projectOn(server), value: values.get(server.key)!.value })) }]);
      } else if (variable) await client.home.changeVariable(variable.id, { value: field.current!.value, ...(kind === variable.kind ? {} : { kind }) });
      else await client.home.addVariables([{ name, kind, value: field.current!.value, project: projectOn(book.servers[0]!), environment }], doubt?.some(({ id }) => id === "exists") === true);
    } catch (error) {
      setBusy(false);
      if (error instanceof VariablesExist) return setDoubt([exists(name, names)]);
      setDoubt(undefined);
      return setProblem(words(error));
    }
    for (const one of fields) one.value = "";
    finish(`${name} is saved.${away(servers)}${kind === "plain" ? " Agents get it at their next start." : ""}`);
  };
  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    if (!busy && !doubt) void save(false);
  };
  const again = () => {
    setDoubt(undefined);
    requestAnimationFrame(() => field.current?.focus());
  };
  const enter = () => form.current!.requestSubmit();
  const onlyExists = doubt?.every(({ id }) => id === "exists") === true;
  const title = doubt ? doubt[0]!.title : !variable ? "Add a variable" : variable.kind === "secret" || broken ? `Replace ${variable.name}` : `Edit ${variable.name}`;
  const about = doubt ? `${variable?.name ?? typedName()} is for ${(variable ? variable.environment : environment) ?? "development and staging"}` : variable ? `${variable.kind === "secret" ? "Secret" : "Plain variable"} for ${where(variable)}` : alone ? "ADE keeps it on this computer" : "Sealed for the servers that you choose, before it leaves this app";
  const others = book.servers.filter((server) => !(variable ? [...variable.on, ...variable.sealedFor].some((one) => one.server.key === server.key) : servers.some(({ key }) => key === server.key)));
  const plain = variable?.value ?? "";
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
          <ValueField field={field} secret={kind === "secret"} testId="variable-value" start={plain} off={busy} changed={() => setProblem("")} enter={enter} />
          <p className="form-note">{kind === "secret" ? "Secret. You can replace it later, but not read it." : "Plain. You and every agent of these projects can read it."}</p>
        </div>
        {!variable && <div><div className="value-label">Who can use it</div><PlaceMenus choices={book.choices} {...place} change={setPlace} disabled={busy} /></div>}
        {!alone && (
          <div>
            <div className="value-label">{variable ? "Servers that get the new value" : "Servers"}</div>
            <ServerTicks ticks={ticks} chosen={chosen} change={(next) => { setProblem(""); setChosen(next); }} busy={busy} own={{ keys: ownKeys, change: setOwnKeys, values: own.current, secret: kind === "secret", enter }}>
              <p className="form-note" data-testid="variable-openers">{variable ? (servers.length < ticks.length ? "A server without a tick keeps the value that it has." : "") : openWords(servers.length, others)}</p>
            </ServerTicks>
          </div>
        )}
        {alone && clients.length > 0 && <p className="form-note" data-testid="variable-clients">{list(clients.map(serverName))} {clients.length === 1 ? "keeps the value that it has" : "keep the value that they have"}.</p>}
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

/** "laptop loses it only when it lets this app in." Empty when all of them are sure to lose it. */
function unsureWords(unsure: Server[], all: readonly Server[]): string {
  if (unsure.length === 0) return "";
  const one = unsure.length === 1;
  return `${list(unsure.map((server) => nameIn(server, all)))} ${one ? "loses it only when it lets" : "lose it only when they let"} this app in. Until ${one ? "it says" : "they say"} so, this page counts it there.`;
}
const nameIn = (server: Server, all: readonly Server[]): string => shown(nameWithKey(server.id ?? "", server.name, all.map(({ id, name }) => ({ id, name }))));

/** Gives a variable to more servers, or takes it away from some. */
function ServersDialog({ book, variable, close, finish }: DialogProps & { variable: Spread }) {
  const before = useMemo(() => new Set([...variable.on, ...variable.sealedFor].map(({ server }) => server.key)), [variable]);
  const [chosen, setChosen] = useState<ReadonlySet<string>>(before);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const holders = variable.on.filter(({ server, broken }) => server.state === "ready" && !broken);
  /** This computer comes first, and then those that were given it. */
  const from = holders[0];
  const unsure = new Set([...variable.on, ...variable.sealedFor].filter(({ claimed }) => claimed).map(({ server }) => server.key));
  const choice = variable.project === null ? null : (choiceOf(book.choices, variable) ?? null);
  const isUnknown = variable.project !== null && !choice;
  // One that runs no agents can only lose it.
  const everyone = [...book.servers, ...clientsWith(variable)];
  const ticks = ticksFor(book, choice, everyone).map((tick): Tick => {
    const { server } = tick;
    if (before.has(server.key)) return chosen.has(server.key) ? { server, ...(unsure.has(server.key) ? claims : {}) } : { server, warning: true, about: variable.kind === "secret" ? `${serverName(server)} still knows the current value. Replace it where it came from, too` : "Its agents keep it until their next start" };
    if (isUnknown) return { server, off: UNKNOWN };
    if (!from) return { server, off: "No server that has the value is connected" };
    return (variable.differs || from.server.key !== "") && !tick.off && !tick.about ? { server, about: `It gets the value of ${serverName(from.server)}` } : tick;
  });
  const added = usable(ticks, chosen).filter(({ key }) => !before.has(key));
  const taken = everyone.filter(({ key }) => before.has(key) && !chosen.has(key));
  const unsureLost = unsureWords(unsureWith(taken, book.shared), everyone);
  const left = everyone.filter(({ key }) => before.has(key) && chosen.has(key)).length + added.length;
  const save = async () => {
    setBusy(true);
    setProblem("");
    try {
      if (added.length > 0) await passOn(book, from!, added.map((server) => ({ server, project: choice?.at.get(server.key) ?? null })));
      if (taken.length > 0) await takeAway(boxesOn(variable.id, taken));
    } catch (error) {
      setBusy(false);
      return setProblem(words(error));
    }
    finish(`The servers of ${variable.name} are changed.${away(added)}${unsureLost && ` ${unsureLost}`}`);
  };
  return (
    <Dialog name="servers-dialog" title={`Servers with ${variable.name}`} about={`${variable.kind === "secret" ? "Secret" : "Plain variable"} for ${where(variable)}`} close={close}>
      <div className="variable-form">
        <ServerTicks ticks={ticks} chosen={chosen} change={setChosen} busy={busy}>
          <p className="form-note" data-testid="variable-openers">{left === 0 ? "To take it away from all of them, delete it." : openWords(left, book.servers.filter(({ key }) => !before.has(key) && !added.some((one) => one.key === key)))}</p>
        </ServerTicks>
        {unsureLost && <p className="form-note" data-testid="variable-unsure">{unsureLost}</p>}
        <p className="dialog-error" role="alert">{problem}</p>
        <div className="dialog-actions">
          <button type="button" className="refuse" onClick={close}>Cancel</button>
          <button type="button" className="primary" data-testid="servers-save" disabled={busy || left === 0 || added.length + taken.length === 0} onClick={() => void save()}>{busy ? "Saving" : "Save"}</button>
        </div>
      </div>
    </Dialog>
  );
}

function RemoveDialog({ book, variable, close, finish }: DialogProps & { variable: Spread }) {
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  // Others can have it from the time when they ran agents.
  const alone = isAlone(book) && variable.sealedFor.length === 0;
  const servers = [...variable.on, ...variable.sealedFor].map(({ server }) => server);
  const unsure = unsureWith(servers, book.shared);
  const sure = servers.filter((server) => !unsure.includes(server));
  const unsureLost = unsureWords(unsure, servers);
  const remove = () => {
    setBusy(true);
    (alone ? client.home.removeVariable(variable.id) : takeAway(boxesOn(variable.id, servers))).then(() => finish(`${variable.name} is deleted.${unsureLost && ` ${unsureLost}`}`), (error: unknown) => {
      setBusy(false);
      setProblem(words(error));
    });
  };
  const secret = variable.kind === "secret";
  return (
    <Dialog name="variable-question" title={`Delete ${variable.name}?`} about={`${secret ? "Secret" : "Plain variable"} for ${where(variable)}`} close={close}>
      <p>{secret ? "Commands can't use it any more, and ADE can't bring the value back." : "Agents that work now keep it until their next start."}</p>
      {!alone && <p data-testid="variable-goes">It goes away on {list(sure.map((server) => nameIn(server, servers)))}.{unsureLost && ` ${unsureLost}`}{secret && " The old value stays there in the locked history, so cancel it where it came from, too."}</p>}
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
function ImportDialog({ book, first, close }: DialogProps) {
  const alone = isAlone(book);
  const [read, setRead] = useState<Read>();
  const [place, setPlace] = useState<Place>({ project: first, environment: "development" });
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set([book.servers[0]!.key]));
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
    const folder = window.ade!.folderOf(file);
    const from = `${folder && `${shown(folder)}/`}${shown(file.name)} on ${computer}`;
    file.text().then((text) => take(text, from), () => setProblem("The file could not be read"));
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

  const choice = book.choices.find(({ key }) => key === place.project) ?? null;
  const serverTicks = ticksFor(book, choice);
  const servers = alone ? book.servers : usable(serverTicks, chosen);
  const rows = entries.current.map(({ name, value, again, refers }) => {
    const wrong = nameProblem(name) ?? (value === "" ? "It has no value" : valueProblem(value));
    const kind = kinds[name] ?? (startsPlain(name) ? "plain" : "secret");
    const places = thereAlready(book.all, name, choice, place.environment, servers.map(({ key }) => key));
    const old = [...places.values()];
    // A secret can't become plain again.
    const fixed = old.some((one) => one.kind === "secret");
    const kept = fixed ? "secret" : kind;
    const found = wrong ? [] : doubts(value, kept);
    const ticked = wrong === undefined && (ticks[name] ?? (old.length === 0 && !found.some(({ id }) => id === "live")));
    const notes = wrong ? [wrong] : [
      old.length > 0 && (ticked ? "Replaces the one that you have" : "Exists already"), ...found.map(({ brief }) => brief),
      again && "Twice in the file, this is the last one", refers && "Has a $ name in it, which ADE doesn't fill in",
    ].filter(Boolean);
    return { name, value, kind: kept, fixed, places, there: old.length > 0, wrong, ticked, notes, warn: wrong !== undefined || old.length > 0 || found.length > 0 };
  });
  const ready = rows.filter(({ ticked }) => ticked);
  const save = () => {
    if (ready.length > MOST) return setProblem(`ADE takes at most ${MOST} at once`);
    if (servers.length === 0) return setProblem("Choose at least one server");
    setBusy(true);
    setProblem("");
    const { environment } = place;
    const done = alone
      ? client.home.addVariables(ready.map(({ name, kind, value }) => ({ name, kind, value, project: choice?.at.get("") ?? null, environment })), ready.some(({ there }) => there))
      : send(book, ready.map(({ name, kind, value, places }) => ({ entry: { id: idFor(book.all, places, name, choice?.name ?? null, environment), name, kind, environment }, places: servers.map((server) => ({ server, project: choice?.at.get(server.key) ?? null, value })) })));
    done.then(() => {
      entries.current = [];
      setSaved(ready.length);
    }, (error: unknown) => {
      setBusy(false);
      setProblem(error instanceof VariablesExist ? `Something changed in the meantime: ${list(error.names)} ${error.names.length === 1 ? "exists" : "exist"} already` : words(error));
    });
  };
  const { unread } = read;
  return (
    <Dialog name="import-dialog" wide title={`Import ${ready.length} ${ready.length === 1 ? "variable" : "variables"}`} about={`From ${read.from}`} close={close}>
      <PlaceMenus choices={book.choices} {...place} change={setPlace} disabled={busy} />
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
      {!alone && (
        <ServerTicks ticks={serverTicks} chosen={chosen} change={(next) => { setProblem(""); setChosen(next); }} busy={busy}>
          <p className="form-note" data-testid="variable-openers">{openWords(servers.length, book.servers.filter((server) => !servers.some(({ key }) => key === server.key)))}</p>
        </ServerTicks>
      )}
      {unread.length > 0 && <p className="form-note warning" data-testid="import-unread">{unread.length === 1 ? `Line ${unread[0]} was not understood, so it is left out` : `Lines ${list(unread.slice(0, 20).map(String))}${unread.length > 20 ? " and more" : ""} were not understood, so they are left out`}</p>}
      <p className="form-note">You can replace a secret later, but not read it. Agents can read plain variables.</p>
      <p className="dialog-error" role="alert">{problem}</p>
      <div className="dialog-actions">
        <button type="button" className="refuse" onClick={close}>Cancel</button>
        <button type="button" className="primary" data-testid="import-save" disabled={busy || ready.length === 0} onClick={save}>{busy ? "Saving" : "Import"}</button>
      </div>
    </Dialog>
  );
}
