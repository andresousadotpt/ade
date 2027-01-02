import { CodeError, type MadeAccount, type Server, type StartedSignIn, type ToolAccount, type ToolApp, type ToolApps, type ToolPlace, type AskedTool } from "@ade/client";
import { useEffect, useRef, useState, type FormEvent, type ReactNode, type RefObject } from "react";
import { client } from "./core.ts";
import { OpenPage } from "./open-page.tsx";
import { copyText } from "./copy.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { keysIn } from "./key-rules.ts";
import { shown, words } from "./page.tsx";
import { serverName } from "./server-words.ts";
import "./servers.css";
import "./market.css";
import { addressIn, readEntry, showsPlace, wholeValue, type Entry, type EntryField } from "./tool-entry.ts";
import { AccountForm } from "./tool-access.tsx";
import { commandText, hasQuery, placeText, rulesText, toolAccountName, toolAccountState, whereText } from "./tool-words.ts";
import { Problem, useWork } from "./tool-work.tsx";
import { PRIVATE } from "./value-field.tsx";

// Connecting an app by its address, as a program or from a configuration, from the mockup 04. Then its accounts.
// A value is only in its field and in `values`, and never in a state.

const at = (server: Server) => client.at(server.key);

// The fields for headers, or for the variables of a program

/** `name`: empty for one that the user names. */
type FieldRow = Omit<EntryField, "value"> & { key: number; /** Its value came with a command or a configuration, so the user can look at it. */ given?: boolean };
let lastKey = 0;
const rowOf = ({ name, before, after, about, optional }: Omit<EntryField, "value">): FieldRow => ({ key: ++lastKey, name, before, after, ...(about ? { about } : {}), ...(optional ? { optional } : {}) });
const plain = (name: string): FieldRow => rowOf({ name, before: "", after: "" });
/** By the key of the row. */
type Values = Map<number, string>;

function Fields({ rows, change, values, onWeb, busy }: { rows: FieldRow[]; change: (rows: FieldRow[]) => void; values: RefObject<Values>; onWeb: boolean; busy: boolean }) {
  return (
    <div className="tool-fields">
      {rows.map((row) => <FieldView key={row.key} row={row} values={values} onWeb={onWeb} busy={busy} remove={() => { values.current.delete(row.key); change(rows.filter(({ key }) => key !== row.key)); }} />)}
      <button type="button" className="quiet-button with-icon" data-testid="tool-field-add" disabled={busy} onClick={() => change([...rows, plain("")])}><Icon name="plus" />{onWeb ? "Add a header" : "Add a variable"}</button>
    </div>
  );
}

function FieldView({ row: { key, name, before, after, given, about, optional }, values, onWeb, busy, remove }: { row: FieldRow; values: RefObject<Values>; onWeb: boolean; busy: boolean; remove: () => void }) {
  const field = useRef<HTMLInputElement>(null);
  const [isShown, setShown] = useState(false);
  useEffect(() => {
    const element = field.current!;
    const start = values.current.get(key) ?? "";
    element.value = start;
    setShown(showsPlace(start));
    return () => void (element.value = "");
  }, [key, values]);
  const label = name.toLowerCase() === "authorization" && onWeb ? "Token" : shown(name);
  return (
    <div className="tool-field" data-testid="tool-field" data-name={name}>
      {name === "" ? <label>Name<input type="text" name="field-name" className="value-field" data-testid="tool-field-name" maxLength={100} readOnly={busy} {...PRIVATE} placeholder={onWeb ? "X-API-Key" : "API_KEY"} /></label> : <input type="hidden" name="field-name" value={name} />}
      <label className="code-order">{name === "" ? "Value" : label}{before.trim() !== "" && before.trim() !== "Bearer" && <small> After “{shown(before.trim())}”</small>}{after.trim() !== "" && <small> Before “{shown(after.trim())}”</small>}{optional && <small className="tool-field-about">It also works without it</small>}{about && <small className="tool-field-about">{shown(about)}</small>}<input ref={field} type={isShown ? "text" : "password"} name="field-value" className="value-field" data-testid="tool-field-value" maxLength={16_000} readOnly={busy} {...PRIVATE} /></label>
      {given && <button type="button" className="quiet-button" data-testid="tool-field-show" aria-pressed={isShown} aria-label={`Show the value of ${shown(name)}`} onClick={() => setShown(!isShown)}>{isShown ? "Hide" : "Show"}</button>}
      <button type="button" className="quiet-button icon-button" aria-label={`Remove ${name || "this one"}`} data-testid="tool-field-remove" disabled={busy} onClick={remove}><Icon name="close" /></button>
    </div>
  );
}

/** What is in the fields now, or what is missing. */
function collect(form: HTMLFormElement, rows: FieldRow[]): { fields: [string, string][] } | { problem: string } {
  const of = (name: string) => [...form.querySelectorAll<HTMLInputElement>(`input[name="${name}"]`)].map(({ value }) => value);
  const [names, values] = [of("field-name"), of("field-value")];
  const fields: [string, string][] = [];
  for (const [i, row] of rows.entries()) {
    const [name, value] = [names[i]!.trim(), values[i]!];
    if (value.trim() === "" && (name === "" || row.optional)) continue;
    if (name === "") return { problem: "Write a name for each value" };
    if (value.trim() === "") return { problem: `Write a value for ${shown(name)}, or remove it` };
    fields.push([name, wholeValue({ ...row, name }, value)]);
  }
  return { fields };
}

// Connecting

/** What an address said about itself, or why it said nothing. */
type Found = { url: string; said: AskedTool } | { url: string; problem: string };
/** Asks an address that somebody pasted or left. Nothing is saved, and while someone types, nobody is asked. */
function useFound(server: Server) {
  const [found, setFound] = useState<Found | { url: string }>();
  /** The question that counts. An older one ends, here and at the server. */
  const turn = useRef<AbortController>(undefined);
  useEffect(() => () => turn.current?.abort(), []);
  const forget = () => { turn.current?.abort(); turn.current = undefined; setFound(undefined); };
  const look = (text: string, again = false) => {
    const url = addressIn(text)?.url;
    if (url === undefined || (!again && found?.url === url)) return;
    turn.current?.abort();
    const mine = (turn.current = new AbortController());
    setFound({ url });
    at(server).askTool({ url }, mine.signal).then((said) => { if (mine === turn.current) setFound({ url, said }); }, (error: unknown) => {
      // An older server can't be asked before. Then it says everything after "Continue".
      if (mine === turn.current) setFound(error instanceof CodeError ? { url, problem: words(error) } : undefined);
    });
  };
  return { found, look, forget };
}
const SIGN_INS: Record<AskedTool["how"], [icon: string, words: string, more: string]> = { browser: ["lock", "You sign in with your browser", "OAuth"], fields: ["key", "It wants a token or a header", ""], none: ["check", "It needs no sign-in", ""] };

function FoundView({ url, said }: { url: string; said: AskedTool }) {
  const [icon, signIn, more] = SIGN_INS[said.how];
  return (
    <ul className="facts" data-testid="tool-found" data-how={said.how}>
      <li className="good"><Icon name="check" /><span>{said.connected === undefined ? "There is an app" : <>This is <strong className="code-order">{shown(said.connected)}</strong>, which is connected already{said.how !== "none" && ". It gets another account"}</>}</span>{said.name && <small className="code-order">{shown(`${said.name} ${said.version ?? ""}`.trim())}</small>}</li>
      <li><Icon name={icon as "lock"} /><span>{signIn}{said.server !== undefined && <small className="tool-field-about code-order">At {shown(said.server)}{said.server !== hostOf(url) && <>. Then {shown(hostOf(url))} can use your account there</>}</small>}</span>{more && <small>{more}</small>}</li>
    </ul>
  );
}

type Step = { is: "where" } | { is: "choose"; entries: Entry[]; left: string[] } | { is: "fields" | "browser"; place: ToolPlace } | { is: "run"; place: ToolPlace; /** As the registry or a configuration calls it. */ name?: string } | { is: "give"; made: MadeAccount };

/** An app from the registry, which the user has seen. */
export type FromMarket = { name: string; about: string; entries: Entry[]; warnings: string[] };
const withoutValues = (entries: Entry[]) => entries.map((entry) => ({ ...entry, fields: [] }));

/** `to`: an app that is there already, and gets another account. */
export function AddToolDialog({ servers, to, from, picture, close, finish }: { servers: Server[]; to?: { server: Server; app: ToolApp }; from?: FromMarket; /** Its logo. */ picture?: ReactNode; close: () => void; finish: (server: Server, made: MadeAccount, said: string) => void }) {
  const [server, setServer] = useState(to?.server ?? servers[0]!);
  const [step, setStep] = useState<Step>(to ? { is: "command" in to.app.place ? "run" : to.app.accounts.some(({ how }) => how === "fields") ? "fields" : "browser", place: to.app.place } : from ? { is: "choose", entries: withoutValues(from.entries), left: [] } : { is: "where" });
  const values = useRef<Values>(new Map());
  const [rows, setRows] = useState<FieldRow[]>(() => (to?.app.accounts.find(({ how }) => how === "fields")?.fields ?? []).map(plain));
  const typed = useRef<HTMLTextAreaElement>(null);
  /** Kept for the way back. It can have a key in it. */
  const text = useRef("");
  /** With their values, while the user chooses one. */
  const found = useRef<Entry[]>(from?.entries ?? []);
  const work = useWork();
  const { found: asked, look: ask, forget } = useFound(server);
  /** The name that the user gives it, before it is connected. */
  const called = useRef<HTMLInputElement>(null);
  const [named, setNamed] = useState(from?.name);
  const several = servers.length > 1;
  const where = whereText(server);
  useEffect(() => {
    if (step.is === "where") {
      // Not as a part of the page, where it would stay.
      typed.current!.value = text.current;
      typed.current!.focus();
      ask(text.current, true);
    }
    else if (step.is === "fields") document.querySelector<HTMLInputElement>('[data-testid="tool-add"] [data-testid="tool-field-value"]')?.focus();
  }, [step.is]);

  const back = () => {
    work.forget();
    values.current.clear();
    setRows([]);
    setStep(from ? { is: "choose", entries: withoutValues(from.entries), left: [] } : { is: "where" });
  };
  const made = (account: MadeAccount) => {
    values.current.clear();
    setStep({ is: "give", made: account });
  };
  const add = (place: ToolPlace, fields: [string, string][], name = named) => work.run(at(server).addTool({ place, fields, ...(name ? { name } : {}) }), made, (error) => {
    if (!(error instanceof CodeError) || error.code !== "sign_in" || fields.length > 0) return false;
    if (error.browser) setStep({ is: "browser", place });
    else {
      setRows([plain("Authorization")]);
      setStep({ is: "fields", place });
    }
    return true;
  });
  const take = (entry: Entry) => {
    const next = entry.fields.map((field): FieldRow => ({ ...rowOf(field), given: field.value !== undefined }));
    values.current = new Map(entry.fields.flatMap(({ value }, i) => (value === undefined ? [] : [[next[i]!.key, value]])));
    setRows(next);
    if ("command" in entry.place) setStep({ is: "run", place: entry.place, ...(from ? { name: from.name } : entry.name !== entry.place.command ? { name: entry.name } : {}) });
    else if (next.length > 0) setStep({ is: "fields", place: entry.place });
    else {
      if (!from) setStep({ is: "where" });
      add(entry.place, []);
    }
  };
  // With one way and one server there is nothing to choose.
  useEffect(() => { if (from?.entries.length === 1 && !several) take(from.entries[0]!); }, []);
  const look = () => {
    text.current = typed.current!.value;
    const read = readEntry(text.current);
    if ("problem" in read) return work.say(read.problem);
    work.say("");
    const url = addressIn(text.current)?.url;
    const said = asked && "said" in asked && asked.url === url ? asked.said : undefined;
    if (said) {
      // Another account doesn't change the name of the app.
      const name = called.current?.value.trim() || undefined;
      setNamed(name);
      if (said.how === "none") return add({ url: url! }, [], name);
      if (said.how === "fields") setRows([plain("Authorization")]);
      return setStep({ is: said.how, place: { url: url! } });
    }
    setNamed(from?.name);
    forget();
    if (read.entries.length === 1 && read.left.length === 0) take(read.entries[0]!);
    // The values stay out of the state.
    else {
      found.current = read.entries;
      setStep({ is: "choose", entries: withoutValues(read.entries), left: read.left });
    }
  };
  const send = (place: ToolPlace) => (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (work.busy) return;
    const given = collect(event.currentTarget, rows);
    if ("problem" in given) return work.say(given.problem);
    if ("url" in place && given.fields.length === 0 && !rows.some(({ optional }) => optional)) return work.say("Write a value first");
    add(place, given.fields);
  };
  const leave = to ? close : back;
  const title = to ? `Add an account for ${shown(to.app.name)}` : step.is === "run" ? "Run this command?" : step.is === "give" ? "Choose its projects" : from ? `Connect ${shown(from.name)}` : "Add an app";
  const about = from && step.is === "choose" ? shown(from.about) : step.is === "where" || step.is === "choose" ? "By its address, as a program, or from a configuration" : step.is === "give" || !("place" in step) ? `On ${where}` : "url" in step.place ? `${shown(placeText(step.place))}${several ? `, for ${where}` : ""}` : `${step.is === "run" && step.name ? `${shown(step.name)}, on` : "On"} ${where}`;
  const said = step.is === "where" && asked && "said" in asked ? asked.said : undefined;
  return (
    <Dialog name="tool-add" title={title} about={about} picture={picture} close={() => { if (!(work.busy && step.is === "run")) close(); }}>
      {step.is === "where" && (
        <form className="variable-form" onSubmit={(event) => { event.preventDefault(); if (!work.busy) look(); }}>
          <label>Address, command or configuration
            <textarea
              ref={typed} className="value-field" data-testid="tool-where" rows={said ? 1 : 4} readOnly={work.busy} {...PRIVATE} onBlur={(event) => { /* Another window is in front, and the address may be half of one. */ if (document.activeElement === event.currentTarget) return; /* A button must not move while it is pressed. */ if (!event.relatedTarget?.matches("button:active")) ask(event.currentTarget.value); }}
              onInput={(event) => { forget(); work.say(""); if ((event.nativeEvent as InputEvent).inputType === "insertFromPaste") ask(event.currentTarget.value, true); }}
              placeholder={"https://mcp.example.com/mcp\nnpx -y @acme/postgres-mcp\n{ \"mcpServers\": … }"}
              onKeyDown={(event) => { if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing && !/^\s*[{["]/.test(event.currentTarget.value)) { event.preventDefault(); event.currentTarget.form!.requestSubmit(); } }}
            />
            <span className="form-note">ADE asks an address what it offers, as soon as you paste it. A program starts only after you said yes to the whole command.</span>
          </label>
          {several && <ServerChoice servers={servers} chosen={server} busy={work.busy} choose={(next) => { forget(); setServer(next); }} />}
          {said && <FoundView url={asked!.url} said={said} />}
          {said && <PlaceNote place={{ url: asked!.url }} />}
          {said && said.connected === undefined && <label>Name<input key={asked!.url} ref={called} type="text" className="value-field" data-testid="tool-found-name" defaultValue={said.name ?? ""} placeholder="The one that it gives itself" maxLength={60} autoComplete="off" spellCheck={false} /></label>}
          {(work.busy || (asked && !("said" in asked) && !("problem" in asked))) && <p className="status running" data-testid="tool-busy"><span>Asking this address</span></p>}
          <Problem of={work.problem.words === "" && asked && "problem" in asked ? { words: asked.problem, printed: "" } : work.problem} />
          <div className="dialog-actions">
            <button type="button" className="refuse" onClick={close}>Cancel</button>
            <button type="submit" className="primary" data-testid="tool-continue" disabled={work.busy}>{said?.how === "browser" ? "Continue to sign-in" : said?.how === "none" ? "Connect" : "Continue"}</button>
          </div>
        </form>
      )}
      {from && step.is !== "give" && from.warnings.map((said) => <p key={said} className="key-note" data-testid="tool-warning"><Icon name="alert" /><span>{shown(said)}</span></p>)}
      {step.is === "choose" && (
        <>
          {from && several && <div className="variable-form"><ServerChoice servers={servers} chosen={server} busy={work.busy} choose={setServer} /></div>}
          <p>{from ? (step.entries.length === 1 ? "ADE asks the app what it offers. Nothing starts without another question." : `There are ${step.entries.length} ways to connect it. Choose one.`) : step.entries.length === 1 ? "ADE can use one app of this configuration." : `There are ${step.entries.length} apps in it. Choose one. You can add the others after it.`}</p>
          <div className="server-ways tool-choices">
            {step.entries.map(({ name, place }, i) => (
              <button key={i} type="button" className="server-way" data-testid="tool-choice" data-name={name} disabled={work.busy} onClick={() => take(found.current[i]!)}>
                <span className="code-order">{from ? ("url" in place ? "At its address" : `As a program on ${where}`) : shown(name)}<small>{shown(placeText(place))}</small></span><Icon name="right" />
              </button>
            ))}
          </div>
          {step.left.map((said, i) => <p key={i} className="form-note" data-testid="tool-left">{shown(said)}</p>)}
          {work.busy && <p className="status running" data-testid="tool-busy"><span>Asking this address</span></p>}
          <Problem of={work.problem} />
          <div className="dialog-actions"><button type="button" className="refuse" onClick={from ? close : back}>{from ? "Cancel" : "Back"}</button></div>
        </>
      )}
      {step.is === "fields" && (
        <form className="variable-form" onSubmit={send(step.place)}>
          <p>{from && rows.some(({ name, about }) => about || name.toLowerCase() !== "authorization") ? "Fill in what this app asks for." : "This app wants a sign-in."} Make a token on its own page, and give it only the rights that agents need.{rows.length > 0 && rows.every(({ optional }) => optional) && " Without one, ADE asks the app how to sign in."}</p>
          <Fields rows={rows} change={setRows} values={values} onWeb busy={work.busy} />
          <p className="form-note">Encrypted on {where}, and sent only to this address. ADE gives it to no agent.{"url" in step.place && step.place.url.startsWith("http:") && ` While this app doesn't run, another program on ${where} can take its place and get it.`}</p>
          <PlaceNote place={step.place} />
          {work.busy && <p className="status running"><span>Asking this address</span></p>}
          <Problem of={work.problem} />
          <div className="dialog-actions">
            <button type="button" className="refuse" disabled={work.busy} onClick={leave}>{to ? "Cancel" : "Back"}</button>
            <button type="submit" className="primary" data-testid="tool-connect" disabled={work.busy}>{work.busy ? "Connecting" : "Connect"}</button>
          </div>
        </form>
      )}
      {step.is === "run" && "command" in step.place && (
        <form className="variable-form" onSubmit={send(step.place)}>
          <p>This program runs on {where} as you, with the same access to your files that you have. Go on only if you trust who made it.</p>
          <pre className="tool-command code-order" data-testid="tool-command" tabIndex={0}>{shown(commandText(step.place.command, step.place.args))}</pre>
          <PlaceNote place={step.place} />
          <Fields rows={rows} change={setRows} values={values} onWeb={false} busy={work.busy} />
          {rows.some(({ given }) => given) && <p className="key-note" data-testid="tool-given"><Icon name="alert" /><span>These values came {from ? "from the registry" : "with what you pasted"}. Look at them before you go on: they can change what the program does.</span></p>}
          <p className="form-note">Its variables are encrypted on {where}. ADE gives them to this program and to no agent. It asks again for another command.</p>
          {work.busy && <p className="status running" data-testid="tool-busy"><span>Starting it on {where}. The first time can take a while</span></p>}
          <Problem of={work.problem} />
          <div className="dialog-actions">
            <button type="button" className="refuse" disabled={work.busy} onClick={leave}>{to ? "Cancel" : "Back"}</button>
            <button type="submit" className="primary" data-testid="tool-run" disabled={work.busy}>{work.busy ? "Starting" : "Approve and run"}</button>
          </div>
        </form>
      )}
      {step.is === "browser" && (
        <BrowserStep
          server={server} url={"url" in step.place ? step.place.url : ""} wanted={{ place: step.place, ...(named ? { name: named } : {}) }} finish={made} leave={leave} leaveWords={to ? "Cancel" : "Back"}
          token={() => { setRows([plain("Authorization")]); setStep({ is: "fields", place: step.place }); }}
        />
      )}
      {step.is === "give" && <GiveStep server={server} made={step.made} close={close} finish={(said) => finish(server, step.made, said)} />}
    </Dialog>
  );
}

const ServerChoice = ({ servers, chosen, busy, choose }: { servers: Server[]; chosen: Server; busy: boolean; choose: (server: Server) => void }) => (
  <div className="tool-servers">
    <span>For the agents on</span>
    <div className="server-ways" role="radiogroup" aria-label="Server">
      {servers.map((one) => (
        <label key={one.key} className="server-way" data-testid="tool-server" data-name={one.name}>
          <input type="radio" name="tool-server" checked={one.key === chosen.key} disabled={busy} onChange={() => choose(one)} /><span>{serverName(one)}</span>
        </label>
      ))}
    </div>
  </div>
);

/** What is in the address or the command is no secret: everybody sees it who sees the app. */
function PlaceNote({ place }: { place: ToolPlace }) {
  const text = "url" in place ? place.url : [place.command, ...place.args].join("\n");
  const key = keysIn([text]).length > 0;
  if (!key && !hasQuery(place)) return null;
  const what = "url" in place ? "address" : "command";
  return <p className="key-note" data-testid="tool-place-note"><Icon name="alert" /><span>{key ? `There seems to be a key in this ${what}.` : "This address has values after the “?”."} ADE keeps and shows the {what} as it is. {"url" in place ? "If the app also takes a header, use that for a key." : "Put a key into a variable, if the program can read it there."}</span></p>;
}

const hostOf = (url: string) => URL.parse(url)?.host ?? url;
/** Where Google takes the client of everybody. */
const GOOGLE = "oauth2.googleapis.com";
/** Anybody can write an app that asks for a sign-in at Google. Only its own ones get the steps of Google. */
const isOfGoogle = (url: string) => /(?:^|\.)(?:google|googleapis)\.com$/.test(URL.parse(url)?.hostname ?? "");
const GOOGLE_STEPS: [words: string, name: string, address: string][] = [
  ["Turn on the interface of this app, in a project of yours.", "Open the library", "https://console.cloud.google.com/apis/library"],
  ["Say who may sign in, and add yourself as a test user.", "Open the audience", "https://console.cloud.google.com/auth/audience"],
  ["Create a client of the kind “Desktop app”, and tick that an agent uses it. Then write its id and its secret here.", "Create a client", "https://console.cloud.google.com/auth/clients/create"],
];
const GoogleSteps = () => (
  <>
    <p>Google wants a client that belongs to you. You do this once for all apps of Google.</p>
    <ol className="tool-steps" data-testid="tool-google">{GOOGLE_STEPS.map(([said, name, address]) => <li key={address}><span>{said}</span><OpenPage address={address} testId="tool-google-page">{name}</OpenPage></li>)}</ol>
  </>
);

const ENDS = { denied: "You said no there, or the page did", failed: "The sign-in did not work there", over: "Nobody came back from the browser in time" };

/** The address opens only after a click, and what comes back goes to the server that asked. */
function BrowserStep({ server, url, wanted, finish, leave, leaveWords, token }: {
  server: Server; /** Of the app. */ url: string; wanted: { place: ToolPlace; name?: string } | { account: string; more?: false }; finish: (made: MadeAccount) => void; leave: () => void; leaveWords: string; /** Another way to sign in. */ token?: () => void;
}) {
  const [phase, setPhase] = useState<"asks" | "client" | "waits" | "ends" | "failed">("asks");
  const [started, setStarted] = useState<StartedSignIn>();
  const [back, setBack] = useState("");
  /** Who gets a client that the user types. */
  const [gets, setGets] = useState<string>();
  const [opened, setOpened] = useState<"no" | "yes" | "failed">("no");
  const [copied, setCopied] = useState("");
  const [problem, setProblem] = useState("");
  const running = useRef<{ stop: AbortController; id?: string }>(undefined);
  const id = useRef<HTMLInputElement>(null);
  const secret = useRef<HTMLInputElement>(null);

  const stop = () => {
    const it = running.current;
    running.current = undefined;
    it?.stop.abort();
    if (it?.id !== undefined) at(server).cancelToolSignIn(it.id).catch(() => {});
  };
  const begin = async (own: { clientId?: string; clientSecret?: string; server?: string } = {}) => {
    stop();
    const mine: { stop: AbortController; id?: string } = { stop: new AbortController() };
    running.current = mine;
    const isOver = () => running.current !== mine;
    setPhase("asks");
    setProblem("");
    setOpened("no");
    try {
      // The browser is on this computer, and the app can be on another one.
      const home = await client.home.toolApps();
      if (isOver()) return;
      setBack(home.back);
      const next = await at(server).startToolSignIn({ ...wanted, ...own, back: home.back });
      if (isOver()) return void at(server).cancelToolSignIn(next.id).catch(() => {});
      mine.id = next.id;
      setStarted(next);
      setPhase("waits");
      const brought = await client.home.awaitBrowser(next.state, mine.stop.signal);
      if (isOver()) return;
      if ("error" in brought) {
        stop();
        setProblem(ENDS[brought.error]);
        return setPhase("failed");
      }
      setPhase("ends");
      const made = await at(server).finishToolSignIn(next.id, { state: next.state, code: brought.code, iss: brought.iss });
      if (isOver()) return;
      running.current = undefined;
      finish(made);
    } catch (error) {
      if (isOver()) return;
      stop();
      if (error instanceof CodeError && error.code === "client_id") {
        setGets(error.server);
        return setPhase("client");
      }
      setProblem(words(error));
      setPhase("failed");
    }
  };
  useEffect(() => {
    void begin();
    return stop;
  }, []);
  useEffect(() => { if (phase === "client") id.current!.focus(); }, [phase]);
  const open = () => {
    const { url } = started!;
    window.ade!.openLink(URL.parse(url)?.href ?? url).then((isOpen) => setOpened(isOpen ? "yes" : "failed"), () => setOpened("failed"));
  };
  const cancel = <button type="button" className="refuse" data-testid="tool-browser-leave" onClick={() => { stop(); leave(); }}>{leaveWords}</button>;
  const scopes = (started && URL.parse(started.url)?.searchParams.get("scope")?.split(" ").filter(Boolean)) || [];
  const other = token && phase !== "ends" && <button type="button" className="quiet-button apart" data-testid="tool-use-token" onClick={() => { stop(); token(); }}>Use a token instead</button>;
  if (phase === "client") {
    return (
      <form className="variable-form" data-testid="tool-client" onSubmit={(event) => {
        event.preventDefault();
        const clientId = id.current!.value.trim();
        if (clientId === "") return setProblem("Write the client id first");
        void begin({ clientId, ...(gets !== undefined ? { server: gets } : {}), ...(secret.current!.value.trim() ? { clientSecret: secret.current!.value.trim() } : {}) });
      }}>
        {gets === GOOGLE && isOfGoogle(url) ? <GoogleSteps /> : <p>This app wants to know ADE first. Make a client for it in your account there, and write its id here.</p>}
        <p>{gets !== undefined && <> <strong className="code-order" data-testid="tool-client-server">{shown(gets)}</strong> gets what you write, so check that you know this name. With your sign-in, <strong className="code-order">{shown(hostOf(url))}</strong> can use your account there.</>} {gets === GOOGLE ? "If it asks for the address to return to, it is this one:" : "It asks for the address to return to:"}</p>
        <div className="terminal-line">
          <code data-testid="tool-back">{back}</code>
          <button type="button" className="secondary" onClick={() => setCopied(copyText(back) ? "back" : "")}>{copied === "back" ? "Copied" : "Copy"}</button>
        </div>
        <label>Client id<input ref={id} type="text" className="value-field" data-testid="tool-client-id" maxLength={500} {...PRIVATE} /></label>
        <label>Client secret, if there is one<input ref={secret} type="password" className="value-field" data-testid="tool-client-secret" maxLength={2_000} {...PRIVATE} /></label>
        <p className="form-note">The port in the address can change when ADE starts again. Then the app there needs the new one before the next sign-in.</p>
        <Problem of={{ words: problem, printed: "" }} />
        <div className="dialog-actions">{other}{cancel}<button type="submit" className="primary" data-testid="tool-client-continue">Continue</button></div>
      </form>
    );
  }
  return (
    <div className="variable-form" data-testid="tool-browser" data-phase={phase}>
      {phase === "asks" ? <p className="status running"><span>Asking how to sign in</span></p> : phase === "failed" ? null : (
        <>
          <p>You sign in at <strong className="code-order" data-testid="tool-sign-in-server">{shown(started!.opens)}</strong>. Check that you know this name before you type a password there.</p>
          <p data-testid="tool-sign-in-app">With it, {hostOf(url) === started!.opens ? "the app" : <strong className="code-order">{shown(hostOf(url))}</strong>} can use your account there{scopes.length > 0 && <>. It asks for these rights: {scopes.map((scope, i) => <span key={i}>{i > 0 && ", "}<code className="code-order">{shown(scope)}</code></span>)}</>}</p>
          {started!.server !== started!.opens && <p className="key-note" data-testid="tool-sign-in-gets"><Icon name="alert" /><span>The app says that <strong className="code-order">{shown(started!.server)}</strong> gets this sign-in, and not {shown(started!.opens)}. Go on only if you know that both belong together.</span></p>}
          <p className="status running" role="status"><span>{phase === "ends" ? "You are back. Connecting" : opened === "yes" ? "Waiting for your browser" : "Waiting until you opened it"}</span></p>
          {opened === "failed" && <p className="dialog-error" role="alert" data-testid="tool-not-opened">ADE could not open this page. Copy the link and open it yourself, on this computer.</p>}
        </>
      )}
      <Problem of={{ words: problem, printed: "" }} />
      <div className="dialog-actions">
        {other}
        {phase === "waits" && <button type="button" className="quiet-button with-icon" data-testid="tool-copy-link" data-address={started!.url} onClick={() => setCopied(copyText(started!.url) ? "link" : "")}><Icon name="copy" />{copied === "link" ? "Copied" : "Copy link"}</button>}
        {phase !== "ends" && cancel}
        {phase === "waits" && <button type="button" className={opened === "yes" ? "secondary" : "primary"} data-testid="tool-open-browser" onClick={open}>{opened === "yes" ? "Open again" : "Open the browser"}</button>}
        {phase === "failed" && <button type="button" className="primary" data-testid="tool-again" onClick={() => void begin()}>Try again</button>}
      </div>
    </div>
  );
}

/** The last step: no project has the app before the user says it. */
function GiveStep({ server, made, close, finish }: { server: Server; made: MadeAccount; close: () => void; finish: (said: string) => void }) {
  const [known, setKnown] = useState<ToolApps>();
  const [problem, setProblem] = useState("");
  useEffect(() => {
    let isOver = false;
    at(server).toolApps().then((next) => { if (!isOver) setKnown(next); }, (error: unknown) => { if (!isOver) setProblem(words(error)); });
    return () => { isOver = true; };
  }, [server]);
  const app = known?.apps.find(({ id }) => id === made.app);
  const account = app?.accounts.find(({ id }) => id === made.account);
  if (!known || !app || !account) {
    return (
      <>
        <p>{problem === "" ? "It is connected." : "It is connected. Open its page to choose its projects."}</p>
        <Problem of={{ words: problem, printed: "" }} />
        <div className="dialog-actions"><button type="button" className="primary" onClick={close}>Close</button></div>
      </>
    );
  }
  return (
    <>
      <ul className="facts" data-testid="tool-made">
        <li className="good"><Icon name="check" /><span><strong className="code-order">{shown(app.name)}</strong> is connected</span>{app.version && <small className="code-order">{shown(`${app.says} ${app.version}`)}</small>}</li>
        <li><Icon name="shield" /><span>{account.tools === 1 ? "1 tool" : `${account.tools} tools`}{app.tools.length > 0 ? `: ${rulesText(app.tools)}` : ""}</span></li>
      </ul>
      <AccountForm server={server} app={app} account={account} projects={known.projects} parts={app.accounts.some(({ agents }) => agents) ? ["name", "projects", "agents"] : ["name", "projects"]} button="Done" saved={() => finish(`${shown(app.name)} is connected.`)} />
    </>
  );
}

// An account that is there

type OfAccount = { server: Server; app: ToolApp; account: ToolAccount; /** Its logo. */ picture: ReactNode; close: () => void; finish: (said: string) => void };

export function ToolAccountDialog({ server, app, account, picture, close, renew, finish }: OfAccount & { renew: () => void }) {
  const name = shown(toolAccountName(account, app.place));
  const where = whereText(server);
  const [asked, setAsked] = useState(false);
  const work = useWork();
  const keep = useRef<HTMLButtonElement>(null);
  // Enter must not delete anything by accident.
  useEffect(() => { if (asked) keep.current!.focus(); }, [asked]);
  const state = toolAccountState(account);
  const program = "command" in app.place;
  const remove = () => work.run(at(server).removeTool(account.id), () => finish(`${shown(app.name)}: ${name} is disconnected.`));
  const look = () => work.run(at(server).lookAtTool(account.id), () => finish("ADE read its tools again."));
  return (
    <Dialog name="tool-account" title={asked ? `Disconnect ${name}?` : name} about={`${shown(app.name)}, on ${where}`} picture={picture} close={() => { if (!work.busy) close(); }}>
      {asked ? (
        <>
          <p>{account.how === "none" && !program ? `ADE forgets it on ${where}.` : program ? `ADE stops the program for this account and deletes its variables on ${where}. What the program saved itself stays.` : `ADE deletes the sign-in on ${where}. The app itself can still know it, so end it on its own page too.`} Agents lose its tools at once.</p>
          <Problem of={work.problem} />
          <div className="dialog-actions">
            <button type="button" className="secondary error" data-testid="tool-remove-sure" disabled={work.busy} onClick={remove}>{work.busy ? "Disconnecting" : "Disconnect"}</button>
            <button ref={keep} type="button" className="primary" disabled={work.busy} onClick={close}>Keep it</button>
          </div>
        </>
      ) : (
        <>
          <p><span className={`status ${state.tone}`}><span>{state.words}</span></span></p>
          {account.state === "ended" && <p>{account.how === "none" ? "This app wants a sign-in now. Disconnect this account and add a new one." : "The app doesn't take this sign-in any more. Reconnect it, and agents can go on."}</p>}
          {account.state === "rights" && <p>An agent asked for something that this sign-in may not do. The app wants: <code className="code-order">{shown(account.wants ?? "more rights")}</code>. {account.how === "browser" ? "Reconnect it only if agents should be able to do that." : "Use a token with these rights if agents should be able to do that."}</p>}
          <Problem of={work.problem} />
          <AccountForm server={server} app={app} account={account} projects={[]} parts={["name"]} button="Save" saved={() => finish("Saved.")}>
            <button type="button" className="secondary error apart" data-testid="tool-remove" disabled={work.busy} onClick={() => setAsked(true)}>Disconnect</button>
            <button type="button" className="secondary" data-testid="tool-look" disabled={work.busy} onClick={look}>{work.busy ? "Looking" : "Look again"}</button>
            {account.how !== "none" && <button type="button" className="secondary" data-testid="tool-renew-open" disabled={work.busy} onClick={renew}>Reconnect</button>}
          </AccountForm>
        </>
      )}
    </Dialog>
  );
}

export function RenewToolDialog({ server, app, account, picture, close, finish }: OfAccount) {
  const name = shown(toolAccountName(account, app.place));
  const where = whereText(server);
  const onWeb = "url" in app.place;
  const [rows, setRows] = useState<FieldRow[]>(() => account.fields.map(plain));
  const values = useRef<Values>(new Map());
  const work = useWork();
  const done = () => finish(`${shown(app.name)}: ${name} has a new sign-in.`);
  /** The app chose these rights, when an agent called it. */
  const { wants } = account;
  const [more, setMore] = useState<boolean>();
  return (
    <Dialog name="tool-renew" title={`Reconnect ${name}`} about={`${shown(app.name)}, on ${where}`} picture={picture} close={() => { if (!work.busy) close(); }}>
      {wants !== null && (account.how !== "browser" || more === undefined) && <p data-testid="tool-wants">An agent asked for something that this sign-in may not do. The app wants: <code className="code-order">{shown(wants)}</code>. {account.how === "browser" ? "Ask for it only if agents should be able to do that." : "Use a token with these rights if agents should be able to do that."}</p>}
      {account.how === "browser" && wants !== null && more === undefined ? (
        <div className="dialog-actions">
          <button type="button" className="refuse" onClick={close}>Cancel</button>
          <button type="button" className="secondary" data-testid="tool-renew-same" onClick={() => setMore(false)}>Without it</button>
          <button type="button" className="secondary" data-testid="tool-renew-more" onClick={() => setMore(true)}>Ask for it, too</button>
        </div>
      ) : account.how === "browser" ? <BrowserStep server={server} url={"url" in app.place ? app.place.url : ""} wanted={{ account: account.id, ...(more === false ? { more } : {}) }} finish={done} leave={close} leaveWords="Cancel" /> : (
        <form className="variable-form" onSubmit={(event) => {
          event.preventDefault();
          if (work.busy) return;
          const given = collect(event.currentTarget, rows);
          if ("problem" in given) return work.say(given.problem);
          work.run(at(server).renewTool(account.id, given.fields), done);
        }}>
          <p>{onWeb ? "The new values are checked first." : "The program starts with them first."} Then they take the place of all old ones.</p>
          <Fields rows={rows} change={setRows} values={values} onWeb={onWeb} busy={work.busy} />
          <Problem of={work.problem} />
          <div className="dialog-actions">
            <button type="button" className="refuse" disabled={work.busy} onClick={close}>Cancel</button>
            <button type="submit" className="primary" data-testid="tool-renew-sure" disabled={work.busy}>{work.busy ? "Checking" : "Reconnect"}</button>
          </div>
        </form>
      )}
    </Dialog>
  );
}

export function RenameToolDialog({ server, app, picture, close, finish }: Omit<OfAccount, "account">) {
  const field = useRef<HTMLInputElement>(null);
  const work = useWork();
  useEffect(() => field.current!.select(), []);
  return (
    <Dialog name="tool-rename" title={`Rename ${shown(app.name)}`} about={shown(placeText(app.place))} picture={picture} close={close}>
      <form className="variable-form" onSubmit={(event) => { event.preventDefault(); if (!work.busy) work.run(at(server).nameToolApp(app.id, field.current!.value), () => finish("Saved.")); }}>
        <label>Name<input ref={field} type="text" className="value-field" data-testid="tool-name" defaultValue={shown(app.name)} maxLength={60} autoComplete="off" spellCheck={false} /></label>
        <p className="form-note">Only in ADE. Agents see it from their next start.</p>
        <Problem of={work.problem} />
        <div className="dialog-actions"><button type="button" className="refuse" onClick={close}>Cancel</button><button type="submit" className="primary" data-testid="tool-rename-sure" disabled={work.busy}>Save</button></div>
      </form>
    </Dialog>
  );
}
