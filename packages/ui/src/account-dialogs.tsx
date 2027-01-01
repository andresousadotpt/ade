import { CodeError, type CodeAbout, type CodeAccount, type CodeHostKind, type CodeProgram, type CodeWanted } from "@ade/client";
import { useEffect, useRef, useState, type FormEvent, type ReactNode, type RefObject } from "react";
import { computer } from "./app.ts";
import { accountName, endWords, hostName, newTokenPage, place, problemWords, programName, rightsWords, stateWords, tokensPage, wholeAddress, writeWords } from "./account-words.ts";
import { client } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { AppIcon } from "./app-icon.tsx";
import type { App } from "./apps.ts";
import { Icon } from "./icons.tsx";
import { shown, words } from "./page.tsx";
import "./servers.css";
import "./market.css";
import { PRIVATE } from "./value-field.tsx";

// Connecting, renewing and disconnecting an account, from the mockup 15.

const here = computer === "This Mac" ? computer : "this computer";

function OpenPage({ address, testId, children }: { address: string; testId: string; children: string }) {
  const [failed, setFailed] = useState(false);
  const open = () => {
    setFailed(false);
    window.ade!.openLink(address).then((opened) => setFailed(!opened), () => setFailed(true));
  };
  return <button type="button" className="quiet-button apart account-page" data-testid={testId} data-address={address} onClick={open}><Icon name="link" />{failed ? "The page could not be opened" : children}</button>;
}

/** Who it is, when it ends, and what it may do. */
function Facts({ about, kind, how, checked }: { about: CodeAbout; kind: CodeHostKind; how: "token" | "program"; /** Just now, and not only when it was connected. */ checked: boolean }) {
  const { login, name, rights } = about;
  const may = rightsWords(kind, rights);
  const code = (right: string) => <code key={right} className="code-order">{shown(right)}</code>;
  return (
    <ul className="facts account-facts" data-testid="account-facts">
      <li className="good"><Icon name="check" /><span>{checked ? "It works, signed in" : "Signed in"} as <strong className="code-order">{shown(login)}</strong>{name !== login && <span className="code-order"> ({shown(name)})</span>}</span></li>
      {how === "token" && <li><Icon name="clock" /><span>{endWords(about, kind)}</span></li>}
      {!may ? <li className="warn"><Icon name="alert" /><span>{hostName(kind)} doesn't say what this {how === "token" ? "token" : "sign-in"} may do. {how === "token" ? "You see it on the page where you made it." : "It can be everything that you can do there."}</span></li> : (
        <>
          {may.reads.length > 0 && <li><Icon name="file" /><span>It can read: {may.reads.map(code)}</span></li>}
          {may.more.length > 0 && (
            <li className="warn" data-testid="account-more">
              <Icon name="alert" />
              <span>
                It can do more than ADE needs for reading:
                {may.more.map(({ right, words: said }) => <span key={right} className="account-right">{code(right)} {said ?? "ADE doesn't know this one"}</span>)}
              </span>
            </li>
          )}
          {may.reads.length + may.more.length === 0 && <li><Icon name="file" /><span>It has no rights of its own, so it reads only what is public</span></li>}
        </>
      )}
      {how === "program" && <li className="warn"><Icon name="alert" /><span>Agents on {here} can run {programName(kind)} too, with everything that it may do.</span></li>}
    </ul>
  );
}

function Way({ name, checked, off = false, pick, title, aside, children, value }: { name: string; checked: boolean; off?: boolean; pick: () => void; title: string; aside?: string | undefined; children: ReactNode; value: string }) {
  return (
    <label className="server-way" data-testid={`account-${name}`} data-value={value}>
      <input type="radio" name={name} checked={checked} disabled={off} onChange={pick} />
      <span>{title}<small>{children}</small></span>
      {aside && <small>{aside}</small>}
    </label>
  );
}

const Header = ({ kind, children }: { kind: CodeHostKind; children: ReactNode }) => <div className="account-app"><AppIcon app={kind} /><p>{children}</p></div>;

/** What the user calls an account, next to others of the same app. */
const NameField = ({ field, value, login }: { field: RefObject<HTMLInputElement | null>; value: string; login: string }) => (
  <label>Name for it, if you like<input ref={field} type="text" className="value-field" data-testid="account-name" defaultValue={value} maxLength={60} autoComplete="off" spellCheck={false} placeholder={`Work, for example. Otherwise ${shown(login)}`} /></label>
);

type Step = "how" | "token" | "program";

export function ConnectDialog({ app: { id: kind, name }, close, finish }: { app: App; close: () => void; finish: (account: CodeAccount) => void }) {
  const [step, setStep] = useState<Step>("how");
  const [typed, setTyped] = useState("https://gitlab.com");
  /** Nobody is asked while someone types. */
  const [left, setLeft] = useState(typed);
  const [picked, setPicked] = useState<"token" | "program">();
  const program = useProgram(kind, left);
  const address = kind === "github" ? "https://github.com" : wholeAddress(typed).replace(/\/+$/, "");
  const how = picked ?? (program?.state === "ready" && left === typed ? "program" : "token");
  const about = step !== "how" ? place(address) : kind === "github" ? "github.com" : "gitlab.com or your own server";
  return (
    <Dialog name="account-connect" title={`Connect ${name}`} about={about} close={close}>
      {step === "how" ? (
        <form className="variable-form" onSubmit={(event) => { event.preventDefault(); if (address !== "") setStep(how); }}>
          {kind === "gitlab" && <label>GitLab address<input type="text" className="value-field" data-testid="account-address" defaultValue={typed} maxLength={300} autoComplete="off" spellCheck={false} onInput={(event) => { setTyped(event.currentTarget.value); setPicked(undefined); }} onBlur={() => setLeft(typed)} /></label>}
          <div className="server-ways" role="radiogroup" aria-label="How to sign in">
            <Way name="how" value="program" checked={how === "program"} off={program?.state !== "ready" || left !== typed} pick={() => setPicked("program")} title={`Use your ${name} CLI sign-in`} aside={program?.state === "ready" ? "Recommended" : undefined}>{left === typed ? programWords(program, kind) : `ADE looks for ${programName(kind)} when the address is complete`}</Way>
            <Way name="how" value="token" checked={how === "token"} pick={() => setPicked("token")} title="Paste an access token">You choose on {name} what it may do</Way>
          </div>
          <div className="dialog-actions">
            <button type="button" className="refuse" onClick={close}>Cancel</button>
            <button type="submit" className="primary" data-testid="account-continue">Continue</button>
          </div>
        </form>
      ) : <Sure key={step} wanted={{ kind, address, how: step }} back={() => setStep("how")} finish={finish} />}
    </Dialog>
  );
}

function programWords(program: CodeProgram | undefined, kind: CodeHostKind): ReactNode {
  const name = programName(kind);
  if (program === undefined) return `Looking for ${name}`;
  return program.state === "ready" ? <>{name} is on {here}, signed in as <span className="code-order">{shown(program.login ?? "")}</span></> : program.state === "missing" ? `${name} is not on ${here}` : `${name} is not signed in to this address`;
}

/** Whether gh or glab can be used for this address. */
function useProgram(kind: CodeHostKind, typed: string): CodeProgram | undefined {
  const [answer, setAnswer] = useState<{ of: string; program: CodeProgram }>();
  const address = kind === "github" ? "https://github.com" : wholeAddress(typed);
  useEffect(() => {
    let isOver = false;
    // A wrong address gets its words later, when it is used.
    client.home.codeProgram(kind, address).catch(() => ({ state: "signed_out" as const, login: null })).then((program) => { if (!isOver) setAnswer({ of: address, program }); });
    return () => { isOver = true; };
  }, [kind, address]);
  return answer?.of === address ? answer.program : undefined;
}

/** The last step: what the account is, and then the yes. */
function Sure({ wanted, back, finish }: { wanted: CodeWanted; back: () => void; finish: (account: CodeAccount) => void }) {
  const { kind, address, how } = wanted;
  const token = useRef<HTMLInputElement>(null);
  const certificate = useRef<HTMLTextAreaElement>(null);
  const called = useRef<HTMLInputElement>(null);
  const [about, setAbout] = useState<CodeAbout>();
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const [ownCertificate, setOwnCertificate] = useState(false);
  const turn = useRef(0);
  useEffect(() => () => { turn.current++; }, []);
  const changed = () => {
    turn.current++;
    setAbout(undefined);
    setProblem("");
    setBusy(false);
  };
  const all = (): CodeWanted => ({ ...wanted, ...(how === "token" ? { token: token.current!.value.trim() } : {}), ...(certificate.current?.value.trim() ? { certificate: certificate.current.value } : {}), ...(called.current?.value.trim() ? { givenName: called.current.value } : {}) });
  const run = <T,>(work: Promise<T>, then: (answer: T) => void) => {
    const mine = ++turn.current;
    setProblem("");
    setBusy(true);
    work.then((answer) => { if (mine === turn.current) { setBusy(false); then(answer); } }, (error: unknown) => {
      if (mine !== turn.current) return;
      setBusy(false);
      setAbout(undefined);
      setProblem(problemWords(error, kind));
      if (error instanceof CodeError && error.code === "certificate" && kind === "gitlab" && how === "token") setOwnCertificate(true);
    });
  };
  const check = () => run(client.home.checkCode(all()), setAbout);
  useEffect(() => {
    if (how === "token") token.current!.focus();
    else check();
  }, []);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    if (about) return run(client.home.addCode(all()), finish);
    if (how === "token" && token.current!.value.trim() === "") return setProblem("Paste a token first");
    check();
  };
  return (
    <form className="variable-form" onSubmit={submit}>
      <Header kind={kind}>{how === "token" ? "With a personal access token" : `Through ${programName(kind)}, which keeps the sign-in`}</Header>
      {how === "token" && (
        <div>
          <label>Token<input ref={token} type="password" className="value-field" data-testid="account-token" maxLength={500} {...PRIVATE} onInput={changed} /></label>
          <p className="form-note">Encrypted on {here}, and sent only to {shown(place(address))}. ADE gives it to no agent. {writeWords(kind)}</p>
        </div>
      )}
      {ownCertificate && (
        <label>Certificate of this server<textarea ref={certificate} className="value-field" data-testid="account-certificate" rows={4} spellCheck={false} autoComplete="off" placeholder="-----BEGIN CERTIFICATE-----" onInput={changed} />
          <span className="form-note">Only if you know this server. Take it from the server itself, or from who runs it, and not from a warning on the way.</span>
        </label>
      )}
      {busy && !about && <p className="status running" data-testid="account-checking">Asking {shown(place(address))}</p>}
      {about && <Facts about={about} kind={kind} how={how} checked />}
      {about && <NameField field={called} value="" login={about.login} />}
      <p className="dialog-error" role="alert" data-testid="account-problem">{shown(problem)}</p>
      <div className="dialog-actions">
        {how === "token" ? <OpenPage address={newTokenPage(kind, address)} testId="account-create">Create a token</OpenPage> : null}
        <button type="button" className={how === "token" ? "refuse" : "refuse apart"} disabled={busy && about !== undefined} onClick={back}>Back</button>
        <button type="submit" className="primary" data-testid="account-connect-sure" disabled={busy}>{about ? (busy ? "Connecting" : "Connect") : "Check"}</button>
      </div>
    </form>
  );
}

export function RenewDialog({ account, close, finish }: { account: CodeAccount; close: () => void; finish: () => void }) {
  const { id, kind, address } = account;
  const token = useRef<HTMLInputElement>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => token.current!.focus(), []);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const value = token.current!.value.trim();
    if (busy) return;
    if (value === "") return setProblem("Paste a token first");
    setProblem("");
    setBusy(true);
    client.home.renewCode(id, value).then(finish, (error: unknown) => {
      setBusy(false);
      setProblem(problemWords(error, kind));
    });
  };
  return (
    <Dialog name="account-renew-dialog" title={`Renew ${shown(accountName(account))}`} about={place(address)} close={() => { if (!busy) close(); }}>
      <form className="variable-form" onSubmit={submit}>
        <div>
          <label>New token<input ref={token} type="password" className="value-field" data-testid="account-token" maxLength={500} readOnly={busy} {...PRIVATE} onInput={() => setProblem("")} /></label>
          <p className="form-note">It must be of the same account. It is checked first, and then takes the place of the old one. {writeWords(kind)}</p>
        </div>
        <p className="dialog-error" role="alert" data-testid="account-problem">{shown(problem)}</p>
        <div className="dialog-actions">
          <OpenPage address={newTokenPage(kind, address)} testId="account-create">Create a token</OpenPage>
          <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="account-renew-sure" disabled={busy}>{busy ? "Checking" : "Renew"}</button>
        </div>
      </form>
    </Dialog>
  );
}

export function AccountDialog({ account, now, close, renew, finish }: { account: CodeAccount; now: number; close: () => void; renew: () => void; finish: (said: string) => void }) {
  const { id, kind, address, login, givenName, how, state, certificate } = account;
  const name = shown(accountName(account));
  const called = useRef<HTMLInputElement>(null);
  const [named, setNamed] = useState("");
  const [asked, setAsked] = useState(false);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const keep = useRef<HTMLButtonElement>(null);
  // Enter must not delete anything by accident.
  useEffect(() => { if (asked) keep.current!.focus(); }, [asked]);
  const remove = () => {
    setBusy(true);
    setProblem("");
    client.home.removeCode(id).then(() => finish(`${name} is disconnected.`), (error: unknown) => {
      setBusy(false);
      setProblem(words(error));
    });
  };
  const rename = (event: FormEvent) => {
    event.preventDefault();
    setProblem("");
    setNamed("");
    client.home.nameCode(id, called.current!.value).then(() => setNamed("Saved"), (error: unknown) => setProblem(words(error)));
  };
  const shownState = stateWords(account, now);
  return (
    <Dialog name="account-dialog" title={asked ? `Disconnect ${name}?` : name} about={place(address)} close={() => { if (!busy) close(); }}>
      <Header kind={kind}>{how === "token" ? "With a personal access token" : `Through ${programName(kind)}`}{certificate ? ", and with a certificate that you gave" : ""}. <span className={`status ${shownState.tone}`}><span>{shownState.words}</span></span></Header>
      {!asked ? (
        <>
          {state === "ok" ? <Facts about={account} kind={kind} how={how} checked={false} /> : <p>{how === "token" ? `${hostName(kind)} doesn't take its token any more.` : `${programName(kind)} is not signed in any more. Sign in there, and ADE goes on.`}</p>}
          <form className="variable-form" onSubmit={rename}>
            <div className="account-name">
              <NameField field={called} value={givenName ?? ""} login={login} />
              <button type="submit" className="secondary" data-testid="account-rename">Save name</button>
            </div>
            <p className="form-note" role="status" data-testid="account-named">{named}</p>
          </form>
          <p className="dialog-error" role="alert" data-testid="account-problem">{shown(problem)}</p>
          <div className="dialog-actions">
            <button type="button" className="secondary error apart" data-testid="account-remove" onClick={() => setAsked(true)}>Disconnect</button>
            {how === "token" && <button type="button" className="secondary" data-testid="account-renew-open" onClick={renew}>New token</button>}
            <button type="button" className="primary" onClick={close}>Close</button>
          </div>
        </>
      ) : (
        <>
          <p>{how === "token" ? `ADE deletes the token on ${here}. At ${hostName(kind)} it still works until it ends, so delete it there too.` : `ADE forgets the account. ${programName(kind)} stays signed in.`}</p>
          <p className="dialog-error" role="alert" data-testid="account-problem">{shown(problem)}</p>
          <div className="dialog-actions">
            {how === "token" && <OpenPage address={tokensPage(kind, address)} testId="account-tokens">{`Your tokens at ${hostName(kind)}`}</OpenPage>}
            <button type="button" className="secondary error" data-testid="account-remove-sure" disabled={busy} onClick={remove}>{busy ? "Disconnecting" : "Disconnect"}</button>
            <button ref={keep} type="button" className="primary" disabled={busy} onClick={close}>Keep it</button>
          </div>
        </>
      )}
    </Dialog>
  );
}
