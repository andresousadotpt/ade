import { serverOf, type Scheduled } from "@ade/client";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { computer } from "./app.ts";
import { client, useServers } from "./core.ts";
import { activeOf } from "./cut-off-words.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { workHere } from "./install-words.ts";
import { MoveSchedules } from "./move-schedules.tsx";
import { shown, words } from "./page.tsx";
import { runsHere, saveRole, useSetup } from "./role.ts";
import { countSessions } from "./server-words.ts";

// Changes later what this computer does, from the mockup 36.

/** What turning it on brings back. */
export const AGAIN = "Phones and apps that could use it before can do that again";

/** Turning it on ends nothing, so only turning it off asks first. */
export function RoleSwitch() {
  const on = runsHere(useSetup());
  const [asked, setAsked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const turnOn = () => {
    setBusy(true);
    setProblem("");
    saveRole("server").catch((error: unknown) => setProblem(words(error))).finally(() => setBusy(false));
  };
  return (
    <>
      {problem && <span className="status needs_you"><span role="alert">{shown(problem)}</span></span>}
      <button type="button" className="secondary" data-testid="role-switch" aria-label={on ? "Stop running agents here" : "Run agents here"} disabled={busy} onClick={on ? () => setAsked(true) : turnOn}>{busy ? "Starting" : on ? "Turn off" : "Turn on"}</button>
      {asked && <StopHere close={() => setAsked(false)} />}
    </>
  );
}

function StopHere({ close }: { close: () => void }) {
  const servers = useServers();
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const [schedules, setSchedules] = useState<Scheduled[]>([]);
  const [moving, setMoving] = useState(false);
  useEffect(() => {
    let on = true;
    const load = () => void client.home.schedules().then(({ schedules }) => on && setSchedules(activeOf(schedules)), () => {});
    load();
    const stop = client.home.onShared(load);
    return () => { on = false; stop(); };
  }, []);
  const keep = useRef<HTMLButtonElement>(null);
  // Enter must not stop anything by accident.
  useEffect(() => keep.current!.focus(), []);
  const works = workHere(countSessions(sessions.filter(({ id }) => serverOf(id) === "")));
  const others = servers.filter(({ key }) => key !== "").length;
  const stop = () => {
    setBusy(true);
    setProblem("");
    saveRole("client").then(close, (error: unknown) => { setBusy(false); setProblem(words(error)); });
  };
  if (moving) return <MoveAway schedules={schedules} close={() => setMoving(false)} />;
  return (
    <Dialog name="role-question" title="Stop running agents here?" about={`${computer} then only controls other computers`} close={() => { if (!busy) close(); }}>
      <ul className="facts" data-testid="role-facts">
        {works > 0 && <li className="warn"><Icon name="alert" /><span>{works === 1 ? "1 session works here now. Its agent stops." : `${works} sessions work here now. Their agents stop.`}</span></li>}
        <li><Icon name="terminal" /><span>Open terminals end here, with everything that runs in them.</span></li>
        {others === 0 && <li className="warn"><Icon name="alert" /><span>You have no other server. Then no computer runs agents.</span></li>}
        <li><Icon name="sessions" /><span>Your sessions stay on {computer === "This Mac" ? computer : "this computer"}. They are back when you turn this on again.</span></li>
        {schedules.length > 0 && <li data-testid="role-schedules"><Icon name="clock" /><span>{schedules.length === 1 ? "1 schedule runs here. It waits" : `${schedules.length} schedules run here. They wait`} until you turn this on again. You can move {schedules.length === 1 ? "it" : "them"} first.</span></li>}
        <li><Icon name="phone" /><span>Phones and other computers can't reach it any more.</span></li>
        <li><Icon name="sync" /><span>It keeps its copy of your settings and its variables.</span></li>
      </ul>
      <p className="dialog-error" role="alert" data-testid="role-problem">{shown(problem)}</p>
      <div className="dialog-actions">
        {schedules.length > 0 && others > 0 && <button type="button" className="secondary apart" data-testid="role-move" disabled={busy} onClick={() => setMoving(true)}>{schedules.length === 1 ? "Move schedule" : "Move schedules"}</button>}
        <button type="button" className="secondary error" data-testid="role-stop" disabled={busy} onClick={stop}>{busy ? "Stopping" : "Turn off"}</button>
        <button ref={keep} type="button" className="primary" disabled={busy} onClick={close}>Keep it on</button>
      </div>
    </Dialog>
  );
}

/** The list stays as it was, also while the schedules in it are paused one after the other. */
function MoveAway({ schedules: first, close }: { schedules: Scheduled[]; close: () => void }) {
  const [schedules, setSchedules] = useState(first);
  return <MoveSchedules from={{ key: "", name: computer }} schedules={schedules} lost={false} left={(ids) => setSchedules((all) => all.filter(({ id }) => !ids.includes(id)))} done={close} close={close} />;
}
