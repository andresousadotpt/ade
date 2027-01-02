import type { Server } from "@ade/client";
import { serverOf } from "@ade/client";
import { useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { openServers } from "./app.ts";
import { client } from "./core.ts";
import { activeOf, changedIn, isDone, stepsLeft, stepsOf, usedAgents, type Step } from "./cut-off-words.ts";
import { changeCutOff, cutOffOf, endCutOff, lastKnown, putCutOff, useCutOffs } from "./cut-offs.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { MoveSchedules } from "./move-schedules.tsx";
import { OpenPage } from "./open-page.tsx";
import { shown, words } from "./page.tsx";
import { many } from "./schedule-words.ts";
import { linksOf } from "./server-links.ts";
import { isClient, keyWords, serverName, viaTailscale } from "./server-words.ts";
import { PlaceLogo } from "./tool-logo.tsx";
import { useAllVariables } from "./use-variables.ts";
import { list } from "./variables.ts";
import "./settings.css";

// Takes a computer out of the group, from the mockup 30. What follows depends on what happened to it.
// docs/removing.md is the contract.

const TAILSCALE = "https://login.tailscale.com/admin/machines";

/** "DATABASE_URL, STRIPE_KEY and 2 more". */
const someOf = (names: string[]) => (names.length > 6 ? `${names.slice(0, 5).map(shown).join(", ")} and ${names.length - 5} more` : list(names.map(shown)));
/** Undefined while nobody knows it. */
const useMembers = (): ReadonlySet<string> | undefined => {
  const shared = useSyncExternalStore(client.subscribeShared, client.shared);
  return shared && new Set(shared.machines.map(({ id }) => id));
};

/** What it can still know. Nobody else can say what is only there. */
function useSecrets(server: Server, servers: Server[]): { names: string[]; unnamed: number } {
  const { all, shared } = useAllVariables(servers);
  // One that is away says nothing now.
  const before = lastKnown(server.key).secrets;
  const names = [...new Set([...all.filter(({ kind, on, sealedFor }) => kind === "secret" && [...on, ...sealedFor].some((one) => one.server.key === server.key)), ...before].map((one) => one.name))];
  const known = new Set([...all, ...before].map(({ id }) => id));
  return { names, unnamed: (shared?.variables ?? []).filter(({ id, machine }) => machine === server.id && !known.has(id)).length };
}

type Props = { server: Server; servers: Server[]; /** The user has said already that it is lost. */ lost?: boolean; close: () => void };
export function RemoveServer({ server, servers, lost = false, close }: Props) {
  const secrets = useSecrets(server, servers);
  const [step, setStep] = useState<"what" | "schedules" | "sure" | "cut-off">("what");
  const [active, setActive] = useState(() => activeOf(lastKnown(server.key).schedules));
  const ready = server.state === "ready";
  const name = serverName(server);
  const cutOff = () => {
    const { apps } = lastKnown(server.key);
    const links = linksOf([...servers, server].filter((one, i, all) => all.findIndex(({ id }) => id === one.id) === i), client.shared()?.items, new Map()).filter(({ from, to }) => from === server.id || to === server.id).length;
    if (!cutOffOf(server.id!)) putCutOff({
      id: server.id!, name: server.name, at: Date.now(), tailscale: [server.address, ...(server.machine?.addresses ?? [])].some(viaTailscale), links,
      agents: usedAgents(client.server(server.key)?.agents()), apps, secrets: secrets.names, unnamed: secrets.unnamed,
      schedules: active, lost: changedIn(client.sessions().filter(({ id }) => server.key !== "" && serverOf(id) === server.key)), done: [],
    });
    setStep("cut-off");
  };
  if (step === "cut-off") return <CutOffList id={server.id!} close={close} />;
  if (step === "schedules") return <MoveSchedules from={{ key: server.key, name: server.name }} schedules={active} lost={false} left={(ids) => setActive((all) => all.filter(({ id }) => !ids.includes(id)))} done={() => setStep("sure")} close={() => setStep("what")} />;
  if (step === "sure") return <Retire server={server} secrets={secrets} active={active.length} close={close} />;
  return <What name={name} ready={ready} isClientOnly={isClient(server)} first={lost ? "lost" : undefined} close={close} next={(what) => (what === "lost" ? cutOff() : setStep(ready && active.length > 0 ? "schedules" : "sure"))} />;
}

function What({ name, ready, isClientOnly, first, next, close }: { name: string; ready: boolean; isClientOnly: boolean; first: "lost" | undefined; next: (what: "retire" | "lost") => void; close: () => void }) {
  const [what, setWhat] = useState<"retire" | "lost" | undefined>(first);
  const others = (client.shared()?.machines.length ?? 1) - 1;
  // This one has them, too.
  const safe = others < 2 ? "Your settings are safe on this computer" : `Your settings are safe on ${others} other computers`;
  const choice = (one: "retire" | "lost", title: string, about: string) => (
    <label className="server-way"><input type="radio" name="what-happened" data-testid={`remove-${one}`} checked={what === one} onChange={() => setWhat(one)} /><span>{title}<small>{about}</small></span></label>
  );
  return (
    <Dialog name="remove-server" title={`Remove ${name}`} about={safe} close={close}>
      <form className="variable-form" onSubmit={(event) => { event.preventDefault(); if (what) next(what); }}>
        <div className="server-ways" role="radiogroup" aria-label="What happened">
          {choice("retire", "I'm retiring it", isClientOnly ? "You don't need it any more" : ready ? "It is still connected, so its schedules can be moved first" : "You don't need it any more. It is not connected now")}
          {choice("lost", "It is lost, broken or hacked", "Cut it off now, and sort out the rest after")}
        </div>
        <div className="dialog-actions">
          <button type="button" className="refuse" onClick={close}>Cancel</button>
          <button type="submit" className="primary" data-testid="remove-next" disabled={!what}>Continue</button>
        </div>
      </form>
    </Dialog>
  );
}

/** What is lost with it, before it goes. */
function Retire({ server, secrets, active, close }: { server: Server; secrets: { names: string[]; unnamed: number }; /** Schedules that still run there. */ active: number; close: () => void }) {
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const name = serverName(server);
  const keep = useRef<HTMLButtonElement>(null);
  useEffect(() => keep.current!.focus(), []);
  const remove = () => {
    setBusy(true);
    client.home.removeMachine(server.id!).then(() => {
      // The user can have changed their mind after a list was begun.
      endCutOff(server.id!);
      close();
      openServers(isClient(server) ? "shared" : "all");
    }, (error: unknown) => {
      setBusy(false);
      setProblem(words(error));
    });
  };
  const { names, unnamed } = secrets;
  return (
    <Dialog name="remove-server" title={`Remove ${name}?`} about="From all your computers, not only from this one" close={close}>
      <ul className="facts" data-testid="remove-server-facts">
        {isClient(server) ? <li><Icon name="laptop" /><span>Nothing is deleted on {name}. It can't use your other computers any more.</span></li> : (
          <>
            <li><Icon name="server" /><span>Nothing is deleted on {name}. ADE's server goes on there, alone, and so do its agents.</span></li>
            <li className="warn"><Icon name="alert" /><span>Its sessions and chats, and code that was not pushed, are only there. This app forgets what it saved of them.</span></li>
            {active > 0 && server.state !== "ready" && <li className="warn" data-testid="remove-server-schedules"><Icon name="clock" /><span>{many(active, "schedule")} {active === 1 ? "goes" : "go"} on there when it is on. To move {active === 1 ? "it" : "them"}, connect it first.</span></li>}
          </>
        )}
        <li><Icon name="key" /><span>Its key begins with <b className="code-order" data-testid="remove-server-key">{keyWords(server.id!)}</b>. Two computers can have the same name.</span></li>
        <li className="warn"><Icon name="alert" /><span>It can't come back with the same key. To add it again, it needs a new invitation.</span></li>
        {names.length + unnamed > 0 && <li className="warn" data-testid="remove-server-variables"><Icon name="lock" /><span>{names.length > 0 ? `It still knows ${someOf(names)}${unnamed > 0 ? `, and ${unnamed} more without a name here` : ""}` : `It still knows ${unnamed === 1 ? "1 variable" : `${unnamed} variables`}`}. Afterwards, the page Environment shows what to replace.</span></li>}
      </ul>
      <p className="dialog-error" role="alert">{problem}</p>
      <div className="dialog-actions">
        <button type="button" className="secondary error" data-testid="remove-server-sure" disabled={busy} onClick={remove}>{busy ? "Removing" : "Remove"}</button>
        <button ref={keep} type="button" className="primary" disabled={busy} onClick={close}>Keep it</button>
      </div>
    </Dialog>
  );
}

// The list for a lost one

export function CutOffList({ id, close }: { id: string; close: () => void }) {
  const members = useMembers();
  const cut = useCutOffs().find((one) => one.id === id);
  const [moving, setMoving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [dropping, setDropping] = useState(false);
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => cancel.current?.focus(), []);
  if (!cut) return null;
  const name = shown(cut.name);
  const trusted = members?.has(id) ?? true;
  const steps = stepsOf(cut, someOf);
  const left = stepsLeft(steps, cut, trusted);
  const end = () => { endCutOff(id); close(); };
  const lost = cut.lost.sessions > 0 && <li data-testid="cut-off-lost"><Icon name="branch" /><span>{many(cut.lost.sessions, "session")} there had {many(cut.lost.files, "changed file")} the last time. What was not pushed is lost.</span></li>;
  if (moving) return (
    <MoveSchedules from={{ key: id, name: cut.name }} schedules={cut.schedules} lost first={trusted} more={lost}
      left={(ids) => changeCutOff(id, { schedules: cutOffOf(id)!.schedules.filter((one) => !ids.includes(one.id)) })}
      done={() => (left === 0 ? end() : setMoving(false))} close={() => setMoving(false)} />
  );
  const trust = () => {
    setBusy(true);
    setProblem("");
    client.home.removeMachine(id).then(() => client.loadServers()).catch((error: unknown) => setProblem(words(error))).finally(() => setBusy(false));
  };
  const toggle = (step: Step) => changeCutOff(id, { done: cut.done.includes(step.id) ? cut.done.filter((one) => one !== step.id) : [...cut.done, step.id] });
  const control = (step: Step): ReactNode => {
    const done = isDone(step, cut, trusted);
    if (step.kind === "trust") return done ? <span className="status allowed"><span>Done</span></span> : <button type="button" className="secondary" data-testid="cut-off-trust" disabled={busy} onClick={trust}>{busy ? "Removing" : "Confirm"}</button>;
    return (
      <>
        {!done && step.kind === "tailscale" && <OpenPage address={TAILSCALE} testId="cut-off-tailscale">Open page</OpenPage>}
        {!done && step.kind === "variables" && <button type="button" className="secondary" data-testid="cut-off-variables" disabled={trusted} title={trusted ? "Stop trusting it first" : undefined} onClick={() => { close(); openServers("environment"); }}>Replace</button>}
        <button type="button" className={done ? "quiet-button with-icon" : "secondary"} data-testid="cut-off-done" aria-pressed={done} aria-label={`${step.name}: done`} onClick={() => toggle(step)}>{done ? "Done" : "Mark as done"}</button>
      </>
    );
  };
  const picture = (step: Step) => (isDone(step, cut, trusted) ? <Icon name="check" /> : step.kind === "agent" ? <AgentIcon name={step.name} icon={step.icon} /> : step.kind === "app" ? <PlaceLogo url={step.url ?? null} name={step.name} /> : <Icon name={step.kind === "variables" ? "lock" : step.kind === "tailscale" ? "web" : "shield"} />);
  return (
    <Dialog name="cut-off" title={`Cut off ${name}`} about="You can close this and finish later" close={close}>
      <ul className="import-rows cut-off" data-testid="cut-off-steps" data-trusted={trusted}>
        {steps.map((step) => (
          <li key={step.id} data-testid="cut-off-step" data-kind={step.kind} data-done={isDone(step, cut, trusted)}>
            {picture(step)}
            <div><p>{shown(step.name)}</p><small>{shown(step.about)}</small></div>
            {control(step)}
          </li>
        ))}
      </ul>
      <ul className="facts">
        {!trusted && <li><Icon name="check" /><span>It is out of the group. Each of your other computers locks it out as soon as it hears of that.</span></li>}
        {cut.schedules.length === 0 && lost}
        <li><Icon name="alert" /><span>This is what {name} said the last time. Access that ADE doesn't know of is not here, such as its keys for SSH and for Git.</span></li>
      </ul>
      <p className="dialog-error" role="alert" data-testid="cut-off-problem">{problem}</p>
      <div className="dialog-actions">
        <button type="button" className={`quiet-button apart${dropping ? " error" : ""}`} data-testid="cut-off-drop" onClick={() => (dropping ? end() : setDropping(true))}>{dropping ? (trusted ? "Keep the computer, and delete this list" : "Delete it with what is left") : "Delete this list"}</button>
        {cut.schedules.length > 0 ? (
          <>
            <button ref={cancel} type="button" className="secondary" data-testid="cut-off-later" onClick={close}>Finish later</button>
            <button type="button" className="primary" data-testid="cut-off-schedules" disabled={trusted} title={trusted ? "Stop trusting it first" : undefined} onClick={() => setMoving(true)}>Move its schedules</button>
          </>
        ) : left > 0 ? <button ref={cancel} type="button" className="primary" data-testid="cut-off-later" onClick={close}>Finish later</button>
          : <button ref={cancel} type="button" className="primary" data-testid="cut-off-finish" onClick={end}>Finish</button>}
      </div>
    </Dialog>
  );
}

/** On the page with all servers: what was begun and not finished. */
export function OpenCutOffs() {
  const members = useMembers();
  const lists = useCutOffs();
  const [open, setOpen] = useState<string>();
  return (
    <>
      {members && lists.map((cut) => {
        const trusted = members.has(cut.id);
        const left = stepsLeft(stepsOf(cut, someOf), cut, trusted);
        const more = [left > 0 && `${many(left, "step")} left`, cut.schedules.length > 0 && `${many(cut.schedules.length, "schedule")} not moved`].filter(Boolean).join(", ");
        return (
          <div key={cut.id} className="server-box cut-off-box" data-testid="cut-off-open" data-name={cut.name}>
            <p>{shown(cut.name)} {trusted ? "is not cut off yet" : "is out of the group"}.{more && ` ${more}.`}</p>
            <button type="button" className="secondary" data-testid="cut-off-continue" aria-label={`Continue to cut off ${shown(cut.name)}`} onClick={() => setOpen(cut.id)}>Continue</button>
          </div>
        );
      })}
      {open !== undefined && <CutOffList id={open} close={() => setOpen(undefined)} />}
    </>
  );
}
