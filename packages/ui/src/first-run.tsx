import type { BackupState, Tailnet } from "@ade/client";
import { useCallback, useEffect, useState, useSyncExternalStore, type FormEvent, type ReactNode } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { computer, getScreen, openAdd, openMarket, openSignIn, subscribeScreen, type FirstScreen } from "./app.ts";
import { client, useConnected } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon, type IconName } from "./icons.tsx";
import { noTailnet } from "./install-words.ts";
import { NewSession } from "./new-session.tsx";
import { LeaveQuestion } from "./leave-group.tsx";
import { RowView, SectionView, shown, words, type Row } from "./page.tsx";
import Phones from "./phones.tsx";
import { RestoreDialog } from "./restore-dialog.tsx";
import { AGAIN } from "./role-dialog.tsx";
import { saveRole, saveStep, type Role } from "./role.ts";
import "./first-run.css";
import "./servers.css";

// The screens before the app, from the mockups 34, 35 and 36. docs/first-run.md is the contract.

export default function FirstRun({ screen }: { screen: FirstScreen }) {
  return <section className="first" data-testid="first-run" data-screen={screen}>{screen === "role" ? <ChooseRole /> : screen === "ready" ? <Ready /> : <NoServer />}</section>;
}

function Title({ name, children }: { name: string; children: ReactNode }) {
  return <header className="first-title"><h1>{name}</h1><p>{children}</p></header>;
}
const row = (id: string, icon: IconName, name: string, about: string, control: ReactNode): Row => ({ id, name, about, icon: <Icon name={icon} />, control });

// What this computer does

const ROLES: { role: Role; name: string; about: string; facts: [IconName, string][] }[] = [
  { role: "server", name: "Run agents here", about: "Server and client", facts: [["bot", "Agents work on this computer"], ["clock", "They work while ADE is open"], ["phone", "Follow them from your other devices"]] },
  { role: "client", name: "Only control other computers", about: "Client only", facts: [["server", "Agents run on another computer"], ["sessions", "See and guide them from here"], ["check", "Nothing runs in the background"]] },
];

function ChooseRole() {
  const [role, setRole] = useState<Role>("server");
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const [restoring, setRestoring] = useState<BackupState>();
  const [said, setSaid] = useState("");
  const go = (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    setProblem("");
    setBusy(true);
    saveRole(role).catch((error: unknown) => { setBusy(false); setProblem(words(error)); });
  };
  const restore = () => {
    setProblem("");
    setSaid("");
    client.home.backup().then(setRestoring, (error: unknown) => setProblem(words(error)));
  };
  return (
    <>
      <form onSubmit={go}>
        <Title name="What will this computer do?">You can change this later in Settings.</Title>
        <div className="roles" role="radiogroup" aria-label="What this computer does">
          {ROLES.map(({ role: one, name, about, facts }) => (
            <label key={one} className="role" data-testid={`role-${one}`}>
              <input type="radio" name="role" className="only-read" checked={one === role} disabled={busy} onChange={() => setRole(one)} />
              <strong>{name}</strong>
              <small>{about}</small>
              {facts.map(([icon, text]) => <span key={text}><Icon name={icon} />{text}</span>)}
            </label>
          ))}
        </div>
        <p className="form-note" role="status" data-testid="first-said">{said}</p>
        <p className="form-note error" role="alert" data-testid="first-problem">{shown(problem)}</p>
        <div className="first-actions">
          <button type="button" className="refuse with-icon" data-testid="first-restore" disabled={busy} onClick={restore}><Icon name="sync" />Restore from a backup</button>
          <button type="submit" className="primary" data-testid="first-continue" disabled={busy}>{busy ? "Starting" : "Continue"}</button>
        </div>
      </form>
      {restoring && <RestoreDialog state={restoring} close={() => setRestoring(undefined)} finish={(said) => { setRestoring(undefined); setSaid(said); }} />}
    </>
  );
}

// The first task

function Ready() {
  const agents = useSyncExternalStore(client.subscribeAgents, client.home.agents);
  const connected = useConnected();
  const signedIn = useSyncExternalStore(subscribeScreen, () => getScreen().signedIn);
  const [phone, setPhone] = useState(false);
  const [problem, setProblem] = useState("");
  const end = () => void saveStep("done").catch((error: unknown) => setProblem(words(error)));
  const rows = (agents ?? []).map(({ id, name, icon }): Row => ({
    id: `agent-${id}`, testId: "first-agent", dataName: id, name, about: "Sign in starts the agent and asks it how", icon: <AgentIcon name={name} icon={icon} />,
    ...(signedIn?.agent === id && signedIn.server === "" ? { state: { words: "Signed in", tone: "allowed" } as const } : {}),
    control: <button type="button" className="secondary" data-testid="agent-sign-in" data-value={id} disabled={!connected} aria-label={`Sign in to ${shown(name)}`} onClick={() => openSignIn(id)}>Sign in</button>,
  }));
  const none = agents?.length === 0;
  return (
    <>
      <div className="first-ready">
        <Title name={`${computer} is ready`}>{none ? "It has no agents yet." : "Give an agent its first task."}</Title>
        <SectionView section={{
          title: "", rows,
          note: none ? <p className="settings-note" data-testid="first-no-agents">Agents such as Claude Agent, Codex and OpenCode are in the Marketplace. <button type="button" className="text-button" data-testid="first-market" onClick={() => { end(); openMarket("agents"); }}>Choose one</button></p>
            : agents ? undefined : <p className="settings-note">Looking for agents</p>,
        }} />
        {!none && <NewSession first={end} />}
        <SectionView section={{
          title: "When you need it", rows: [
            row("first-phone", "phone", "Add a phone", "Follow your agents from anywhere", <button type="button" className="secondary" data-testid="first-phone" aria-label="Add a phone" onClick={() => setPhone(true)}>Add</button>),
            row("first-computer", "server", "Add another computer", "It runs agents, too, and keeps a copy of your settings", <button type="button" className="secondary" data-testid="first-computer" aria-label="Add another computer" onClick={() => openAdd("choose")}>Add</button>),
          ],
        }} />
        <p className="form-note error" role="alert">{shown(problem)}</p>
        <button type="button" className="refuse first-skip" data-testid="first-skip" onClick={end}>Skip and look around</button>
      </div>
      {phone && <Dialog name="first-phones" title="Add a phone" about="Phones follow and guide agents. They never run them" close={() => setPhone(false)}><Phones /></Dialog>}
    </>
  );
}

// A computer that controls others, and has none

function NoServer() {
  const connected = useConnected();
  const [tailnet, setTailnet] = useState<Tailnet>();
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const look = useCallback(() => {
    setTailnet(undefined);
    client.home.tailnet().then(setTailnet, () => setTailnet({ state: "unknown", machines: [] }));
    void client.loadServers();
  }, []);
  useEffect(() => {
    if (connected) look();
  }, [connected, look]);
  const turnOn = () => {
    setBusy(true);
    setProblem("");
    saveRole("server").catch((error: unknown) => { setBusy(false); setProblem(words(error)); });
  };
  const shared = client.shared();
  const removed = shared?.removedBy;
  // All of them only control others. An invitation works only for a computer that is in no group.
  const others = (shared?.machines.length ?? 1) - 1;
  const count = tailnet?.machines.length ?? 0;
  return (
    <div className="first-none">
      <Title name="No computer runs agents yet">{computer} only controls other computers.</Title>
      {removed && <p className="form-note warning" data-testid="servers-removed">Another computer removed this one from the group.</p>}
      <ul className="settings-rows">
        <RowView row={row("none-install", "server", "Set up another computer", "A Mac or Linux computer, over SSH", <button type="button" className="secondary" data-testid="none-install" disabled={busy || !connected} onClick={() => openAdd("install")}>Set up</button>)} />
        <RowView row={row("none-join", "link", "Use an invitation", others > 0 ? "Leave the group of this computer first" : "ADE runs on another computer already", <button type="button" className="secondary" data-testid="none-join" disabled={busy || !connected || others > 0} onClick={() => openAdd("join")}>Join</button>)} />
        {others > 0 && <RowView row={row("none-leave", "sync", "Leave the group", `The ${others === 1 ? "other computer" : `${others} other computers`} in it only ${others === 1 ? "controls" : "control"} computers, too`, <button type="button" className="secondary" data-testid="none-leave" disabled={busy || !connected} onClick={() => setLeaving(true)}>Leave</button>)} />}
        <RowView row={row("none-here", "laptop", "Run agents here instead", AGAIN, <button type="button" className="secondary" data-testid="none-here" disabled={busy} onClick={turnOn}>{busy ? "Starting" : "Turn on"}</button>)} />
      </ul>
      <ul className="facts" data-testid="none-tailnet">
        {!tailnet ? <li><Icon name="running" /><span>Asking Tailscale</span></li>
          : count > 0 ? <li className="good"><Icon name="check" /><span>Tailscale is connected</span><small>{count} other {count === 1 ? "computer" : "computers"}</small></li>
          : <li className="warn"><Icon name="alert" /><span>{noTailnet(tailnet.state)}</span></li>}
      </ul>
      <p className="form-note error" role="alert">{shown(problem)}</p>
      <div className="first-actions"><span /><button type="button" className="secondary" data-testid="none-look" disabled={!connected || !tailnet} onClick={look}>Look again</button></div>
      {leaving && <LeaveQuestion close={() => setLeaving(false)} />}
    </div>
  );
}
