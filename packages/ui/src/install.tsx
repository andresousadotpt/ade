import type { Install, Server, Tailnet } from "@ade/client";
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { AgentsStep } from "./agents-step.tsx";
import { CarryHelp } from "./carry-help.tsx";
import { client, useServers } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon, type IconName } from "./icons.tsx";
import { addressFor, hostName, isBusy, noTailnet, PORT, portOf, workHere } from "./install-words.ts";
import { OpenPage } from "./open-page.tsx";
import { shown, words } from "./page.tsx";
import { useLooks } from "./server-looks.ts";
import { addressProblem, countSessions, inTailnet, pathWords, serverName, usedAddress, viaTailscale } from "./server-words.ts";
import { space } from "./settings-pages.ts";
import { useTailnet } from "./use-processes.ts";

// A server on another computer, over the user's own ssh. docs/install.md is the contract, and the picture is mockup 09.

const ASK_EVERY = 500;

export type Wanted = { task: "install" } | { task: "update" | "remove"; server: Server };
/** What the user types, and what stays for the next try. */
type Goal = { host: string; name: string; address: string };

/** One installation, asked for again and again while it does something. It ends with this dialog. */
function useJob() {
  const [job, setJob] = useState<Install>();
  const [problem, setProblem] = useState("");
  const id = useRef<string>(undefined);
  const end = () => {
    if (id.current !== undefined) client.home.stopInstall(id.current).catch(() => {});
    id.current = undefined;
  };
  useEffect(() => end, []);
  useEffect(() => {
    if (!job || !isBusy(job.state)) return;
    let on = true;
    const timer = setTimeout(() => client.home.install(job.id).then((next) => on && setJob(next), (error: unknown) => on && setJob({ ...job, state: "failed", problem: words(error) })), ASK_EVERY);
    return () => {
      on = false;
      clearTimeout(timer);
    };
  }, [job]);
  const take = (next: Promise<Install>) => {
    setProblem("");
    return next.then((next) => {
      id.current = next.id;
      setJob(next);
    }, (error: unknown) => setProblem(words(error)));
  };
  const clear = () => {
    end();
    setJob(undefined);
    setProblem("");
  };
  return { job, problem, clear, look: (host: string, machine?: string) => { end(); return take(client.home.lookAt(host, machine)); }, go: (task: Wanted["task"], goal: Goal) => take(client.home.runInstall(job!.id, task, goal)) };
}

/** `close` also ends what runs there, so it is off while something does. */
export function InstallServer({ wanted, close }: { wanted: Wanted; close: () => void }) {
  const server = wanted.task === "install" ? undefined : wanted.server;
  const known = server?.machine?.host ?? "";
  const { job, problem, clear, look, go } = useJob();
  const [goal, setGoal] = useState<Goal>({ host: known, name: server?.name ?? "", address: "" });
  const [log, setLog] = useState(false);
  const name = shown(goal.name) || hostName(goal.host);
  const start = (host: string) => {
    setGoal((old) => ({ ...old, host }));
    setLog(false);
    void look(host, server?.id);
  };
  useEffect(() => {
    if (known) start(known);
  }, []);

  if (!job) return <Host wanted={wanted} first={goal.host} problem={problem} start={start} close={close} />;
  const { state, found, steps } = job;
  const title = state === "failed" ? `${name} isn't ready` : TITLES[wanted.task](name);
  const logs = steps.length > 0 && (log || state === "failed") && <Log steps={steps} />;
  const see = state !== "failed" && <button type="button" className="quiet-button" data-testid="install-log-button" aria-expanded={log} onClick={() => setLog(!log)}>{log ? "Hide log" : "View log"}</button>;

  if (state === "looked" && found) {
    return <Looked wanted={wanted} job={job} name={name} goal={goal} problem={problem} log={logs} see={see} other={clear} close={close} go={(next) => { setGoal(next); void go(wanted.task, next); }} />;
  }
  if (state === "done") return <Ended wanted={wanted} job={job} name={name} close={close} />;
  if (state === "reaching") {
    if (job.problem) return <Unreached job={job} problem={job.problem} name={name} log={logs} see={see} close={close} />;
    return (
      <Dialog name="install" title={`Connecting to ${name}`} about="ADE's server is installed there and runs" close={close}>
        <p className="status running" role="status" data-testid="install-state" data-state={state}>Asking it directly, without SSH</p>
        {logs}
        <div className="dialog-actions">{see}<button type="button" className="secondary" data-testid="install-later" onClick={close}>Close</button></div>
        <p className="form-note">You can close this. {name} is in the list of servers, and ADE goes on trying.</p>
      </Dialog>
    );
  }
  const failed = state === "failed";
  return (
    <Dialog name="install" wide title={title} about={failed ? (steps.length > 1 ? "What was done until then stays there. Trying again does all of it once more" : "Nothing was changed there") : "SSH is used only for this"} close={() => { if (state !== "working") close(); }}>
      {failed ? <p className="dialog-error" role="alert" data-testid="install-problem">{shown(job.problem ?? "")}</p>
        : <p className="status running" role="status" data-testid="install-state" data-state={state}>{state === "looking" ? "Connecting, and looking what is there. Nothing is changed" : "Working"}</p>}
      {state === "working" && <Steps steps={steps} />}
      {logs}
      <div className="dialog-actions">
        {see}
        {failed && <button type="button" className="secondary" data-testid="install-other" onClick={clear}>Another SSH host</button>}
        {failed && <button type="button" className="primary" data-testid="install-again" onClick={() => start(goal.host)}>Try again</button>}
        {state === "looking" && <button type="button" className="secondary" onClick={close}>Cancel</button>}
        {state === "working" && <button type="button" className="secondary" data-testid="install-stop" onClick={close}>Stop</button>}
      </div>
    </Dialog>
  );
}

/** The server runs there, and this computer can't open its port. It goes on trying. */
function Unreached({ job, problem, name, log, see, close }: { job: Install; problem: string; name: string; log: ReactNode; see: ReactNode; close: () => void }) {
  const [tailnet, setTailnet] = useState<Tailnet>();
  const address = job.address ?? undefined;
  const port = portOf(job.address);
  const there = inTailnet(address, tailnet);
  useEffect(() => {
    if (viaTailscale(address)) client.home.tailnet().then(setTailnet, () => {});
  }, []);
  return (
    <Dialog name="install" title={`Can't reach ${name}`} about="ADE's server is installed there and runs" close={close}>
      <ul className="facts" role="status" data-testid="install-state" data-state={job.state}>
        {there && <Fact icon={there.online ? "check" : "alert"} warn={!there.online} side={there.online ? "Online" : "Offline"}>{there.online ? "It is in your Tailscale network" : "It is in your Tailscale network, but not online now"}</Fact>}
        <li className="bad"><Icon name="alert" /><span>This computer can't open port {port} at <span className="code-order">{shown(address?.replace(/^http:\/\/|:\d+$/g, "") ?? "")}</span>. {shown(problem)}</span></li>
      </ul>
      <CarryHelp port={PORT} at={port} where={name} />
      {viaTailscale(address) && <p className="form-note">If the command runs there already, the access rules of your Tailscale network may close this port.</p>}
      {log}
      <div className="dialog-actions">
        {see}
        {viaTailscale(address) && <OpenPage address="https://login.tailscale.com/admin/acls" testId="tailscale-rules">Open Tailscale rules</OpenPage>}
        <button type="button" className="secondary" data-testid="install-later" onClick={close}>Close</button>
      </div>
      <p className="form-note">ADE tries again every 2 seconds. You can close this: {name} is in the list of servers, and ADE goes on trying.</p>
    </Dialog>
  );
}

const TITLES: Record<Wanted["task"], (name: string) => string> = {
  install: (name) => `Set up ${name}`,
  update: (name) => `Update ${name}`,
  remove: (name) => `Uninstall ADE from ${name}`,
};

// Which computer

function Host({ wanted, first, problem, start, close }: { wanted: Wanted; first: string; problem: string; start: (host: string) => void; close: () => void }) {
  const [tailnet, setTailnet] = useState<Tailnet>();
  const [typed, setTyped] = useState(wanted.task !== "install" || first !== "");
  const [chosen, setChosen] = useState<string>();
  const field = useRef<HTMLInputElement>(null);
  const list = tailnet?.machines ?? [];
  const byHand = typed || (tailnet !== undefined && list.length === 0);
  useEffect(() => {
    if (wanted.task === "install") client.home.tailnet().then(setTailnet, () => setTailnet({ state: "unknown", machines: [] }));
  }, []);
  useEffect(() => {
    if (byHand) field.current?.focus();
  }, [byHand]);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const host = byHand ? field.current!.value.trim() : chosen;
    if (host) start(host);
  };
  if (!byHand) {
    return (
      <Dialog name="install" title="Install over SSH" about="Computers in your Tailscale network" close={close}>
        <form className="variable-form" onSubmit={submit}>
          {!tailnet ? <p className="status running">Asking Tailscale</p> : (
            <div className="server-ways" role="radiogroup" aria-label="Computers">
              {list.map(({ name, address, system, online, ssh }) => (
                <label key={address} className="server-way" data-testid="tailnet-machine" data-name={name}>
                  <input type="radio" name="tailnet-machine" disabled={!online} checked={chosen === address} onChange={() => setChosen(address)} />
                  <span>{shown(name)}<small>{online ? `${system}, signs in with ${ssh ? "Tailscale SSH" : "your own ssh"}` : "Turn it on to add it"}</small></span>
                  <small>{online ? "Online" : "Offline"}</small>
                </label>
              ))}
            </div>
          )}
          <p className="form-note">ADE connects with your own ssh, and the name of your user here. For another user, use the other way.</p>
          <p className="dialog-error" role="alert">{problem}</p>
          <div className="dialog-actions">
            <button type="button" className="secondary" data-testid="install-by-hand" onClick={() => setTyped(true)}>Another SSH host</button>
            <button type="submit" className="primary" data-testid="install-look" disabled={chosen === undefined}>Continue</button>
          </div>
        </form>
      </Dialog>
    );
  }
  return (
    <Dialog name="install" title={wanted.task === "install" ? "Install over SSH" : TITLES[wanted.task](serverName(wanted.server))} about="ADE first looks at the computer, and changes nothing" close={close}>
      <form className="variable-form" onSubmit={submit}>
        {tailnet && noTailnet(tailnet.state) && <p className="form-note" data-testid="tailnet-state">{noTailnet(tailnet.state)}</p>}
        <label>SSH host<input ref={field} type="text" className="value-field" data-testid="install-host" maxLength={500} autoComplete="off" spellCheck={false} placeholder="ade@hetzner-1" defaultValue={first} /></label>
        <p className="form-note">A name from your SSH settings, user@host, or a command such as ssh -p 2222 user@host. It has to work without a password.</p>
        <p className="dialog-error" role="alert" data-testid="install-problem">{problem}</p>
        <div className="dialog-actions">
          {list.length > 0 && <button type="button" className="secondary" onClick={() => setTyped(false)}>Back</button>}
          <button type="submit" className="primary" data-testid="install-look">Continue</button>
        </div>
      </form>
    </Dialog>
  );
}

// What is there, and what would happen

const Fact = ({ icon, warn, side, children }: { icon: IconName; warn?: boolean; side?: string; children: ReactNode }) => (
  <li className={warn ? "warn" : icon === "check" ? "good" : undefined}><Icon name={icon} /><span>{children}</span>{side && <small>{side}</small>}</li>
);

function Looked({ wanted, job, name, goal, problem, log, see, other, close, go }: { wanted: Wanted; job: Install; name: string; goal: Goal; problem: string; log: ReactNode; see: ReactNode; other: () => void; close: () => void; go: (goal: Goal) => void }) {
  const found = job.found!;
  const form = useRef<HTMLFormElement>(null);
  const [wrong, setWrong] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => setBusy(false), [problem]);
  const { task } = wanted;
  const works = wanted.task === "install" ? 0 : workHere(countSessions(client.server(wanted.server.key)?.sessions() ?? []));
  const can = found.problem === null && (task === "remove" || found.size !== null);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!can || busy) return;
    const field = (name: string) => form.current!.querySelector<HTMLInputElement>(`[name="${name}"]`)?.value.trim() ?? "";
    const next = { host: goal.host, name: field("name") || goal.name, address: field("address") };
    const wrong = task !== "install" ? undefined : field("name") === "" ? "It needs a name" : addressProblem(next.address);
    setWrong(wrong ?? "");
    if (wrong) return;
    setBusy(true);
    go(next);
  };
  return (
    <Dialog name="install" title={TITLES[task](name)} about="Nothing is changed yet" close={close}>
      <form ref={form} className="variable-form" data-testid="install-looked" onSubmit={submit} onInput={() => setWrong("")}>
        <ul className="facts">
          <Fact icon="check" side={shown(job.host)}>Signed in</Fact>
          {found.problem === null ? <Fact icon="check" side={`${shown(found.system)}, ${space(found.free)} free`}>System supported</Fact> : <Fact icon="alert" warn side={shown(found.system)}>{found.problem}</Fact>}
          {task === "install" && (found.git === null ? <Fact icon="alert" warn>Git isn't there. Agents need it for separate copies, and ADE for showing changes</Fact> : <Fact icon="check" side={shown(found.git)}>Git found</Fact>)}
          {found.version !== null && <Fact icon="check" side={shown(found.version)}>ADE's server is there{task === "install" ? " already. It gets this version, and keeps its data" : ""}</Fact>}
          {found.problem === null && task !== "remove" && (found.size === null ? <Fact icon="alert" warn>This app has no server program for that system</Fact>
            : <Fact icon="download" side={space(found.size)}>{task === "install" ? "Next: put ADE's server into the home folder there, and let the app on this computer use it. Nothing runs as root. It is open on that computer only" : "Next: put the server of this app in place of that one. Sessions and chats stay"}</Fact>)}
          {task === "update" && works > 0 && <Fact icon="alert" warn>{works === 1 ? "1 session works there now. Its turn is cut off, and goes on" : `${works} sessions work there now. Their turns are cut off, and go on`} after the update, or with your next message</Fact>}
          {task === "remove" && <Fact icon="alert" warn>This deletes ADE's server there, with its sessions, chats and variables{works > 0 ? `. ${works === 1 ? "1 session works" : `${works} sessions work`} there now` : ""}</Fact>}
          {task === "remove" && <Fact icon="folder">Your projects, the separate copies in ~/ade/worktrees, and the sign-ins of agents stay there</Fact>}
        </ul>
        {task === "install" && can && (
          <>
            <label>Name<input name="name" type="text" className="value-field" data-testid="install-name" maxLength={60} autoComplete="off" spellCheck={false} defaultValue={goal.name || hostName(found.tailnet ?? goal.host)} /></label>
            <label>Address<input name="address" type="text" className="value-field" data-testid="install-address" maxLength={300} autoComplete="off" spellCheck={false} defaultValue={goal.address || addressFor(goal.host, found.tailnet)} /></label>
            <p className="form-note">Your computers reach it there. {found.tailnet === null ? "It is not in a Tailscale network, so something else has to carry the connection, and encrypt it." : "That is its name in your Tailscale network."}</p>
          </>
        )}
        {log}
        <p className="dialog-error" role="alert" data-testid="install-problem">{wrong || problem}</p>
        <div className="dialog-actions">
          {see}
          <button type="button" className="secondary" onClick={can ? close : other}>{can ? "Cancel" : "Another SSH host"}</button>
          {can && <button type="submit" className={task === "remove" ? "secondary error" : "primary"} data-testid="install-go" disabled={busy}>{task === "install" ? "Install" : task === "update" ? "Update" : "Uninstall"}</button>}
        </div>
      </form>
    </Dialog>
  );
}

// What it does

const STEP_ICONS = { runs: "running", done: "check", failed: "alert" } as const;

function Steps({ steps }: { steps: Install["steps"] }) {
  return (
    <ul className="facts" data-testid="install-steps">
      {steps.map(({ title, state }, i) => <Fact key={i} icon={STEP_ICONS[state]} warn={state === "failed"}>{title}</Fact>)}
    </ul>
  );
}

/** The exact commands, and what the other computer printed. */
function Log({ steps }: { steps: Install["steps"] }) {
  const end = useRef<HTMLDivElement>(null);
  const last = steps.at(-1)!;
  useEffect(() => {
    end.current!.scrollTop = end.current!.scrollHeight;
  }, [steps.length, last.output]);
  return (
    <div ref={end} className="install-log code-order" data-testid="install-log" tabIndex={0} role="log" aria-label="What runs there">
      {steps.map(({ command, output }, i) => <div key={i}><code>$ {shown(command)}</code>{output.trim() !== "" && <pre>{shown(output.replaceAll("\r", "").trimEnd())}</pre>}</div>)}
    </div>
  );
}

function Ended({ wanted: { task }, job, name, close }: { wanted: Wanted; job: Install; name: string; close: () => void }) {
  const server = useServers().find(({ key }) => key === job.machine);
  const [agents, setAgents] = useState(false);
  const ms = useLooks(server ? [server] : []).get(server?.key ?? "")?.ms;
  const tailnet = useTailnet(server ? [server] : []);
  if (agents && server) return <AgentsStep server={server} close={close} />;
  const found = inTailnet(server && usedAddress(server), tailnet);
  const title = task === "install" ? `${name} is connected` : task === "update" ? `${name} is up to date` : `ADE is removed from ${name}`;
  return (
    <Dialog name="install" title={title} about={task === "remove" ? "It left the group of your computers, too" : "This app talks to it without SSH"} close={close}>
      <ul className="facts" data-testid="install-state" data-state="done">
        {task === "remove" ? <Fact icon="check">The program, its service and its data are deleted there</Fact> : (
          <>
            <Fact icon="check" {...(ms === undefined ? {} : { side: pathWords(undefined, ms) })}>{found?.direct === true ? "Direct connection" : found?.direct === false ? "Connection through a relay of Tailscale" : "It answers"}, and it showed its key</Fact>
            {found && <Fact icon="check" side="Tailscale">Encrypted from end to end</Fact>}
            <Fact icon="check" side="Not needed to run agents">SSH connection closed</Fact>
            {task === "install" && <Fact icon="check" side="Who else can is on its page">The app on this computer can use it</Fact>}
          </>
        )}
      </ul>
      <div className="dialog-actions">
        <button type="button" className={task === "install" ? "secondary" : "primary"} data-testid="install-done" onClick={close}>Done</button>
        {task === "install" && <button type="button" className="primary" data-testid="set-up-agents" disabled={!server} onClick={() => setAgents(true)}>Set up agents</button>}
      </div>
    </Dialog>
  );
}
