import type { AdeClient, SignInLink, SignInMethod, SignInState } from "@ade/client";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { agentName, closeSignIn, finishSignIn, type SignInScreen } from "./app.ts";
import { AgentPicture } from "./app-logo.tsx";
import { isLong } from "./approval.ts";
import { ClickGuard } from "./click-guard.ts";
import { client, serverByKey } from "./core.ts";
import { DialogHead } from "./dialog.tsx";
import { showHidden } from "./hidden-characters.ts";
import { Icon, type IconName } from "./icons.tsx";
import { codeParts, readLink, showCommand } from "./links.ts";
import { TerminalScreen, type Connect } from "./terminal.tsx";
import { whereText } from "./tool-words.ts";
import "./market.css";

type Choose = Extract<SignInState, { step: "choose" }>;
/** The method that the user started, the state in which that happened, and the number of the attempt. */
type Run = { method: SignInMethod; before: SignInState; attempt: number };

const shown = (text: string) => showHidden(text).text;

/**
 * Signs in to any agent. All choices, names and messages come from the agent, so they are shown as
 * plain text, and nothing starts or opens without a click. Nothing in here is saved.
 */
export default function SignIn({ agent, sessionId, server }: SignInScreen) {
  const from = client.at(server);
  const signIn = useSyncExternalStore(client.subscribeRequests, () => from.signIns.get(agent));
  const name = shown(useSyncExternalStore(client.subscribeAgents, () => agentName(agent, server)));
  const icon = useSyncExternalStore(client.subscribeAgents, () => from.agents()?.find(({ id }) => id === agent)?.icon);
  const [picked, setPicked] = useState<string>();
  const [run, setRun] = useState<Run>();
  const dialog = useRef<HTMLDialogElement>(null);
  const finished = useRef(false);
  const state = signIn?.state;
  const step = state?.step;
  const link = useLink(state?.step === "working" ? state.link : null);
  const own = serverByKey(server);

  useLayoutEffect(() => {
    const element = dialog.current!;
    const before = document.activeElement;
    // Escape is handled below. The browser's own way would also close it from inside the terminal.
    element.setAttribute("closedby", "none");
    element.showModal();
    element.focus();
    return () => {
      element.close();
      // After a success the chat goes on, and the button that opened this goes away.
      const next = (finished.current && document.querySelector<HTMLElement>('[data-testid="composer"]')) || before;
      if (next instanceof HTMLElement && next.isConnected) next.focus();
    };
  }, []);
  // What had the focus may be gone in the next step.
  useEffect(() => {
    if (!dialog.current!.contains(document.activeElement)) dialog.current!.focus();
  });
  const finish = () => {
    finished.current = true;
    finishSignIn();
  };
  useEffect(() => {
    if (step === "done") finish();
    else if (state?.step === "closed" && state.error === null) closeSignIn();
  }, [state, step]);

  if (!signIn || !state) return <dialog ref={dialog} className="dialog" />;

  const back = () => setRun(undefined);
  const cancel = () => {
    back();
    from.signIns.cancel(agent);
  };
  const begin = (method: SignInMethod) => {
    link.forget();
    setPicked(method.id);
    setRun((old) => ({ method, before: state, attempt: (old?.attempt ?? 0) + 1 }));
    // A terminal method starts when its screen is there, because the server needs the size.
    if (method.type === "agent") from.signIns.start(agent, method);
  };
  /** The method ended without success, or never started. A terminal stays, because it may say why. */
  const failed = run !== undefined && state.step === "choose" && (state !== run.before || signIn.problem !== "");
  const inTerminal = run?.method.type === "terminal" && state.step !== "closed";
  const running = state.step === "working" || (inTerminal && !failed);
  const keyDown = (event: KeyboardEvent) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    // Escape belongs to the program in the terminal. And a login that runs only ends with a click.
    if (!running && !(event.target as Element).closest(".sign-in-terminal")) closeSignIn();
  };

  const chosen = failed && state.step === "choose" ? state.methods.find(({ id, refused }) => id === run.method.id && refused === null) : undefined;
  const several = run?.before.step === "choose" && run.before.methods.length > 1;
  const kept = sessionId !== undefined && <Fact icon="comment">Your message is kept, and sent after you sign in</Fact>;
  const failedActions = (
    <Actions>
      {several && <button type="button" className="secondary" data-testid="sign-in-other" onClick={back}>Other method</button>}
      <button type="button" className="primary" data-testid="sign-in-again" disabled={!chosen} onClick={() => begin(chosen!)}>Try again</button>
    </Actions>
  );
  const runningActions = (more?: ReactNode) => (
    <Actions>
      {several && !link.asks && <button type="button" className="quiet-button" data-testid="sign-in-other" onClick={cancel}>Other method</button>}
      <button type="button" className="secondary" data-testid="sign-in-cancel" onClick={closeSignIn}>Cancel</button>
      {more}
    </Actions>
  );

  let body: ReactNode;
  let title = `Sign in to ${name}`;
  let about = "";
  if (state.step === "closed") {
    about = "The sign-in ended before it was finished";
    body = (
      <>
        <ul className="facts">
          {state.error && <Fact icon="alert" warn testId="sign-in-error">{shown(state.error)}</Fact>}
          {kept}
        </ul>
        <Actions>
          <button type="button" className="secondary" onClick={closeSignIn}>Close</button>
          <button type="button" className="primary" data-testid="sign-in-again" onClick={() => { back(); from.signIns.open(agent); }}>Try again</button>
        </Actions>
      </>
    );
  } else if (inTerminal) {
    about = failed ? "The login ended without success" : `Runs on ${own ? shown(whereText(own)) : "the server"}. Answer in the terminal`;
    body = (
      <>
        <LoginTerminal key={run.attempt} from={from} agent={agent} method={run.method} />
        {failed && <Failure text={signIn.problem || ((state as Choose).error ?? "")} />}
        <ul className="facts">
          <Fact icon="lock">ADE doesn't save what you type here, or what it shows</Fact>
          {failed && kept}
        </ul>
        {failed ? failedActions : runningActions()}
      </>
    );
  } else if (state.step === "working") {
    const stops = signIn.waiting || run?.method.type !== "agent";
    if (!stops && !link.asks) title = "Finish in your browser";
    about = link.asks || stops ? `${name} runs its own login` : link.last ? `You opened the page that ${name} asked for` : `${name} runs its own login, and can open your browser`;
    body = stops ? <p className="status running">Stopping</p> : <Waiting from={from} agent={agent} name={name} link={link} actions={runningActions} />;
  } else if (failed && state.step === "choose") {
    // Not every agent says whether it is signed in. But a message that waits was refused for that.
    const isOut = state.status === "signed_out" || (state.status === "unknown" && sessionId !== undefined);
    const why = signIn.problem || state.error;
    title = isOut ? `${name} isn't signed in` : "The sign-in didn't work";
    about = "The sign-in ended before it was finished";
    body = (
      <>
        <ul className="facts">
          {why && <Fact icon="alert" warn testId="sign-in-error">{shown(why)}</Fact>}
          {kept}
        </ul>
        {failedActions}
      </>
    );
  } else if (state.step === "choose") {
    // Someone signed in elsewhere, or it was never needed. Then a message that waits can go now.
    const ready = sessionId !== undefined && (state.status === "signed_in" || state.status === "not_needed");
    about = state.methods.length === 0 ? "" : ready ? "Send your message again, or choose a sign-in method" : "Choose one of its sign-in methods";
    body = <Methods from={from} agent={agent} state={state} sendAgain={ready ? finish : undefined} waiting={signIn.waiting} problem={signIn.problem} picked={picked} pick={setPicked} begin={begin} />;
  } else {
    about = state.step === "done" ? "Signed in" : "Asking how you can sign in";
    body = <p className="status running">{state.step === "done" ? "Signed in" : `Starting ${name}`}</p>;
  }
  return (
    <dialog
      ref={dialog} className={inTerminal ? "dialog wide" : "dialog"} data-testid="sign-in"
      data-step={state.step} aria-labelledby="sign-in-title" tabIndex={-1} onKeyDown={keyDown}
    >
      <DialogHead id="sign-in-title" title={title} about={about} name="sign-in" picture={<AgentPicture name={name} icon={icon} />} close={closeSignIn} />
      {body}
    </dialog>
  );
}

const Actions = ({ children }: { children: ReactNode }) => <div className="dialog-actions">{children}</div>;

const Fact = ({ icon, warn = false, testId, children }: { icon: IconName; warn?: boolean; testId?: string; children: ReactNode }) => (
  <li className={warn ? "warn" : undefined} role={warn ? "alert" : undefined} data-testid={testId}><Icon name={icon} /><span>{children}</span></li>
);

function Failure({ text }: { text: string }) {
  return text ? <p className="dialog-error" role="alert" data-testid="sign-in-error">{shown(text)}</p> : null;
}

const STATUS = { signed_in: "Signed in", signed_out: "Signed out", not_needed: "This agent needs no sign-in", unknown: "" };

function Methods({ from, agent, state, sendAgain, waiting, problem, picked, pick, begin }: {
  from: AdeClient;
  agent: string; state: Choose; sendAgain: (() => void) | undefined; waiting: boolean; problem: string;
  picked: string | undefined; pick: (id: string) => void; begin: (method: SignInMethod) => void;
}) {
  const { methods, status, accounts } = state;
  const method = methods.find(({ id }) => id === picked) ?? (methods.length === 1 ? methods[0] : methods.find(({ refused }) => refused === null));
  return (
    <>
      {status !== "unknown" && (
        <p className="sign-in-status">
          <span className={`status ${status === "signed_in" ? "allowed" : "info"}`} data-testid="sign-in-status">{STATUS[status]}</span>
          {accounts.map((account, i) => <span key={i} className="code-order">{shown(account)}</span>)}
        </p>
      )}
      <Failure text={problem || (state.error ?? "")} />
      {methods.length === 0 && <p className="form-note">This agent offers no way to sign in from here.</p>}
      <div className="methods" role="radiogroup" aria-label="Sign-in methods">
        {methods.map((m) => (
          <label key={m.id} className="method" data-testid="sign-in-method" data-method-id={m.id}>
            <input type="radio" name="sign-in-method" checked={m === method} onChange={() => pick(m.id)} />
            <span>
              <span>{shown(m.name)}</span>
              {m.description && <span className="form-note">{shown(m.description)}</span>}
              {m.refused !== null && <span className="form-note warning" data-testid="sign-in-refused">ADE won't run this: {shown(m.refused)}</span>}
            </span>
          </label>
        ))}
      </div>
      {method?.type === "terminal" && <Command method={method} />}
      <Actions>
        {state.canSignOut && (
          <button type="button" className="quiet-button apart" data-testid="sign-out" disabled={waiting} onClick={() => from.signIns.signOut(agent)}>Sign out</button>
        )}
        <button type="button" className="secondary" onClick={closeSignIn}>Cancel</button>
        <button
          type="button" className={sendAgain ? "secondary" : "primary"} data-testid="sign-in-continue"
          disabled={waiting || !method || method.refused !== null} onClick={() => begin(method!)}
        >
          Continue
        </button>
        {sendAgain && <button type="button" className="primary" data-testid="send-again" disabled={waiting} onClick={sendAgain}>Send message again</button>}
      </Actions>
    </>
  );
}

/** Everything that a terminal method would run, before it runs. */
function Command({ method }: { method: SignInMethod }) {
  const env = Object.entries(method.env).map(([key, value]) => `${key}=${showCommand([value])}`);
  const text = [...env, showCommand(method.command)].join("\n");
  const visible = showHidden(text);
  return (
    <div>
      <p className="form-note">
        {method.refused === null ? "This runs in a terminal on the server's computer" : "The agent asked for this"}
        {env.length > 0 && `, with ${env.length === 1 ? "1 variable" : `${env.length} variables`}`}
        {isLong(visible.text, false) && ". Scroll in the box to read all of it"}
      </p>
      <pre className="ask-detail code-order" data-testid="sign-in-command" tabIndex={0}>{visible.text}</pre>
      {visible.count > 0 && <p className="form-note warning">Hidden characters are shown by code, such as {"<U+202E>"}</p>}
    </div>
  );
}

function LoginTerminal({ from, agent, method }: { from: AdeClient; agent: string; method: SignInMethod }) {
  const connect: Connect = (cols, rows, handlers) => {
    const termId = from.terminals.adopt(cols, rows, handlers);
    from.signIns.start(agent, method, { termId, cols, rows });
    return termId;
  };
  return <div className="sign-in-terminal" data-testid="sign-in-terminal"><TerminalScreen from={from} connect={connect} /></div>;
}

/** The page that the agent asked for. It stays after the answer, because the message can hold a code that the page asks for. */
function useLink(link: SignInLink | null) {
  const [last, setLast] = useState(link);
  if (link && link.id !== last?.id) setLast(link);
  const [answered, setAnswered] = useState<{ id: string; accept: boolean }>();
  const answer = answered?.id === last?.id ? answered : undefined;
  return {
    /** Nothing when the user refused it. */
    last: answer?.accept === false ? null : last,
    /** It waits for the user. */
    asks: last !== null && answer === undefined,
    answer: (accept: boolean) => setAnswered({ id: last!.id, accept }),
    forget: () => setLast(null),
  };
}

/** An agent method runs: the agent may open the browser itself, or ask us to open a link. */
function Waiting({ from, agent, name, link, actions }: { from: AdeClient; agent: string; name: string; link: ReturnType<typeof useLink>; actions: (more?: ReactNode) => ReactNode }) {
  const [failed, setFailed] = useState(false);
  const { last, asks } = link;
  const address = last ? readLink(last.url) : undefined;

  const open = () => {
    setFailed(false);
    window.ade!.openLink(address!.href).then((opened) => {
      setFailed(!opened);
      if (!opened || !asks) return;
      link.answer(true);
      from.signIns.answerLink(agent, last!.id, true);
    }, () => setFailed(true));
  };
  const refuse = () => {
    link.answer(false);
    from.signIns.answerLink(agent, last!.id, false);
  };
  return (
    <>
      {last && <LinkView message={last.message} address={address} />}
      {failed && <p className="dialog-error" role="alert">The page could not be opened. You can copy the address instead</p>}
      <ul className="facts">
        {!asks && <Fact icon="running" testId="sign-in-waiting">Waiting for {name}</Fact>}
        <Fact icon="lock">{name} keeps your sign-in. ADE never reads it</Fact>
      </ul>
      {actions(
        <>
          {asks && <button type="button" className="secondary" data-testid="link-refuse" onClick={refuse}>Don't open</button>}
          {last && address && <OpenButton key={last.id} again={!asks} open={open} />}
        </>,
      )}
    </>
  );
}

function LinkView({ message, address }: { message: string; address: ReturnType<typeof readLink> }) {
  return (
    <>
      {message && (
        <p className="link-message" data-testid="link-message">
          {codeParts(shown(message)).map(({ text, code }, i) => (code ? <code key={i} title="Click to select">{text}</code> : text))}
        </p>
      )}
      {address ? (
        <div>
          <p className="form-note">It wants to open this page</p>
          <p className="address code-order" data-testid="link-address">https://<strong>{address.host}</strong>{address.rest}</p>
          {address.unusual && <p className="form-note warning">The name of this site has unusual letters. "xn--" marks where. It may look like another site.</p>}
        </div>
      ) : <p className="dialog-error">ADE can't open this address, because it is not a normal https address.</p>}
    </>
  );
}

/** The agent decides when this appears, so a click that was already on its way does not count. */
function OpenButton({ again, open }: { again: boolean; open: () => void }) {
  const [guard] = useState(() => new ClickGuard(performance.now()));
  const click = (event: MouseEvent) => {
    if (guard.allows(event.nativeEvent.timeStamp)) open();
  };
  return <button type="button" className={again ? "secondary" : "primary"} data-testid="link-open" onClick={click}>{again ? "Open again" : "Open page"}</button>;
}
