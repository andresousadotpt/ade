import type { Invitation, Tailnet } from "@ade/client";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { AgentsStep } from "./agents-step.tsx";
import type { AddStep } from "./app.ts";
import { copyText } from "./copy.ts";
import { client, useServers } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { InstallServer } from "./install.tsx";
import { words } from "./page.tsx";
import { CarryHelp } from "./carry-help.tsx";
import { runsHere } from "./role.ts";
import { addressProblem, serverName, timeLeft } from "./server-words.ts";
import { isOff, TailscaleHelp } from "./tailscale-help.tsx";
import { PRIVATE } from "./value-field.tsx";

// Two computers get to know each other. One of them makes an invitation, and the user carries it to the other one.

type Step = AddStep | "address" | "invite";

export function AddServer({ first, close }: { first: AddStep; close: () => void }) {
  const servers = useServers();
  const home = client.shared();
  const address = home?.machines.find(({ id }) => id === home.me)?.addresses[0];
  const [step, setStep] = useState<Step>(first);
  const [tailnet, setTailnet] = useState<Tailnet>();
  /** The user wants to go on without Tailscale, or it works now. */
  const [passed, setPassed] = useState(false);
  useEffect(() => {
    let on = true;
    client.home.tailnet().then((next) => on && setTailnet(next), () => {});
    return () => void (on = false);
  }, []);
  /** The servers from before, so that a new one is known when it is here. */
  const [before] = useState(() => new Set(servers.map(({ key }) => key)));
  const added = servers.find(({ key }) => !before.has(key));
  const [agents, setAgents] = useState(false);
  if (agents && added) return <AgentsStep server={added} close={close} />;
  const pick = (next: Step) => {
    // What comes later must not take a field away that somebody is typing in.
    if (!isOff(tailnet)) setPassed(true);
    setStep(next);
  };
  if (!passed && !added && (step === "install" || step === "invite" || step === "address") && isOff(tailnet)) return <TailscaleHelp state={tailnet!.state} go={() => setPassed(true)} close={close} />;
  if (step === "invite" && added) return <Added name={serverName(added)} refused={added.state === "refused"} ready={added.state === "ready"} open={() => setAgents(true)} close={close} />;
  if (step === "address") return <Address first={address ?? ""} door={home?.door ?? null} close={close} next={() => setStep("invite")} />;
  if (step === "invite") return <Invite close={close} />;
  if (step === "install") return <InstallServer wanted={{ task: "install" }} close={close} />;
  if (step === "join") return <Join close={close} />;
  const choice = (to: Step, testId: string, icon: "download" | "plus" | "link", title: string, about: string) => (
    <button type="button" className="server-way" data-testid={testId} disabled={!home} onClick={() => pick(to)}><Icon name={icon} /><span>{title}<small>{about}</small></span><Icon name="right" /></button>
  );
  return (
    <Dialog name="add-server" title="Add a server" about="Another computer that runs your agents" close={close}>
      <div className="server-ways">
        {choice("install", "add-install", "download", "Install over SSH", "Puts ADE's server on a computer that you reach with ssh")}
        {/* Others can't reach a computer that only controls them, so the invitation comes from the other one. */}
        {runsHere() && choice(address ? "invite" : "address", "add-invite", "plus", "Invite another computer", "ADE runs there already. Makes a line of text that you use there")}
        {choice("join", "add-join", "link", "Use an invitation", "You have a line of text from the other computer")}
      </div>
    </Dialog>
  );
}

function Address({ first, door, close, next }: { first: string; door: number | null; close: () => void; next: () => void }) {
  const field = useRef<HTMLInputElement>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => field.current?.focus(), []);
  const save = (event: FormEvent) => {
    event.preventDefault();
    const address = field.current!.value.trim();
    const wrong = addressProblem(address);
    if (wrong) return setProblem(wrong);
    const { me, machines } = client.shared()!;
    setBusy(true);
    client.home.setMachine(me, machines.find(({ id }) => id === me)!.name, [address]).then(next, (error: unknown) => {
      setBusy(false);
      setProblem(words(error));
    });
  };
  if (door === null) {
    return (
      <Dialog name="add-server" title="Other computers can't connect" about="The port for them is in use" close={close}>
        <p>Another ADE may run on this computer. You can still use an invitation from another computer here.</p>
        <div className="dialog-actions"><button type="button" className="primary" onClick={close}>Close</button></div>
      </Dialog>
    );
  }
  return (
    <Dialog name="add-server" title="Where others reach this computer" about="They connect to this one at an address" close={close}>
      <form className="variable-form" onSubmit={save}>
        <label>Address<input ref={field} type="text" className="value-field" data-testid="add-address" maxLength={300} autoComplete="off" spellCheck={false} placeholder={`http://this-computer:${door}`} defaultValue={first} readOnly={busy} onInput={() => setProblem("")} /></label>
        <CarryHelp port={door} />
        <p className="dialog-error" role="alert" data-testid="add-problem">{problem}</p>
        <div className="dialog-actions">
          <button type="button" className="refuse" onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="add-address-save" disabled={busy}>Continue</button>
        </div>
      </form>
    </Dialog>
  );
}

/** The line has a secret in it. It is only in this component, works once, and for 10 minutes. */
function Invite({ close }: { close: () => void }) {
  const [made, setMade] = useState<Invitation>();
  const [problem, setProblem] = useState("");
  const [copied, setCopied] = useState(false);
  const [now, setNow] = useState(Date.now);
  const make = () => {
    setProblem("");
    setCopied(false);
    client.home.invite().then((next) => { setNow(Date.now()); setMade(next); }, (error: unknown) => setProblem(words(error)));
  };
  useEffect(make, []);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1_000);
    return () => clearInterval(timer);
  }, []);
  const left = made && timeLeft(made.expiresAt, now);
  return (
    <Dialog name="add-server" title="Invite another computer" about="In ADE there: Servers, Add server, Use an invitation" close={close}>
      <div className="variable-form">
        {left !== undefined && (
          <div className="terminal-line invitation">
            <code className="copy-path" data-testid="invitation">{made!.invitation}</code>
            <button type="button" className="secondary" data-testid="invitation-copy" onClick={() => setCopied(copyText(made!.invitation))}>{copied ? "Copied" : "Copy"}</button>
          </div>
        )}
        {made && <p className={left ? "status running" : "form-note"} role="status" data-testid="invitation-state">{left ? `Waiting for the other computer, ${left} left` : "This invitation is too old"}</p>}
        <p className="form-note">Who has this line can add one computer to your group, and read your shared settings. It works once. Don't send it to anyone.</p>
        <p className="dialog-error" role="alert" data-testid="add-problem">{problem}</p>
        <div className="dialog-actions">
          <button type="button" className="secondary" onClick={close}>{left ? "Cancel" : "Close"}</button>
          {(problem || (made && left === undefined)) && <button type="button" className="primary" data-testid="invitation-again" onClick={make}>New invitation</button>}
        </div>
      </div>
    </Dialog>
  );
}

function Added({ name, refused, ready, open, close }: { name: string; refused: boolean; ready: boolean; open: () => void; close: () => void }) {
  const line = (icon: "check" | "alert" | "running", text: string, warn = false) => <li className={warn ? "warn" : undefined}><Icon name={icon} /><span>{text}</span></li>;
  return (
    <Dialog name="add-server" title={`${name} is added`} about="Both computers know each other now" close={close}>
      <ul className="facts" data-testid="server-added" data-ready={ready}>
        {line("check", "It has your shared settings")}
        {ready ? line("check", "This app can use it") : refused ? line("alert", `This app can't use it yet. On ${name}, open Servers, choose that computer, and turn on this one under "Apps that can use it"`, true) : line("running", "Connecting to it")}
      </ul>
      <div className="dialog-actions">
        <button type="button" className="secondary" onClick={close}>Done</button>
        <button type="button" className="primary" data-testid="set-up-agents" disabled={!ready} onClick={open}>Set up agents</button>
      </div>
    </Dialog>
  );
}

function Join({ close }: { close: () => void }) {
  const line = useRef<HTMLInputElement>(null);
  const name = useRef<HTMLInputElement>(null);
  const [control, setControl] = useState(false);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const shared = client.shared();
  const own = shared?.machines.find(({ id }) => id === shared.me)?.name ?? "";
  useEffect(() => line.current!.focus(), []);
  const join = (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const invitation = line.current!.value.trim();
    if (invitation === "") return setProblem("Paste the line from the other computer");
    if (name.current!.value.trim() === "") return setProblem("This computer needs a name");
    setProblem("");
    setBusy(true);
    client.home.join(invitation, name.current!.value.trim(), control).then(async () => {
      await client.loadServers();
      close();
    }, (error: unknown) => {
      setBusy(false);
      setProblem(words(error));
    });
  };
  return (
    <Dialog name="add-server" title="Use an invitation" about="From ADE on the other computer: Servers, Add server" close={() => { if (!busy) close(); }}>
      <form className="variable-form" onSubmit={join}>
        <label>The line of text<input {...PRIVATE} ref={line} type="password" className="value-field" data-testid="join-line" readOnly={busy} onInput={() => setProblem("")} /></label>
        <label>Name of this computer<input ref={name} type="text" className="value-field" data-testid="join-name" maxLength={60} autoComplete="off" spellCheck={false} defaultValue={own} readOnly={busy} onInput={() => setProblem("")} /></label>
        {runsHere() && <label className="tick"><input type="checkbox" data-testid="join-control" checked={control} disabled={busy} onChange={() => setControl(!control)} /><span>Let the app on the other computer use this one<small>It can then do everything here: start agents, open terminals, answer requests and change variables. Agents on that computer could use this, too. You can turn it off again.</small></span></label>}
        <p className="form-note">Both computers then share their settings. Sessions, secrets and sign-ins stay where they are.</p>
        <p className="dialog-error" role="alert" data-testid="add-problem">{problem}</p>
        <div className="dialog-actions">
          <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="join-now" disabled={busy}>{busy ? "Joining" : "Join"}</button>
        </div>
      </form>
    </Dialog>
  );
}
