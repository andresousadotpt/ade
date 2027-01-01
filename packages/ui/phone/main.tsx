import { markPainted } from "../src/bench.ts";
import type { Session, SessionStatus } from "@ade/client";
import { memo, useState, useSyncExternalStore, type MouseEvent } from "react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { Composer } from "../src/composer.tsx";
import { client } from "../src/core.ts";
import { Dialog } from "../src/dialog.tsx";
import { Transcript } from "../src/transcript.tsx";
import { change, closeOffer, computer, disconnect, getScreen, goBack, install, openSession, phoneName, start, subscribeScreen, unreachable } from "./app.ts";
import { CodeScreen, HomeScreenFirst } from "./connect.tsx";

const GROUPS: { status: SessionStatus; title: string; word: string }[] = [
  { status: "needs_you", title: "Needs you", word: "Needs you" },
  { status: "running", title: "Working", word: "Running" },
  { status: "done", title: "Done", word: "Done" },
];
const wordFor = (status: SessionStatus) => GROUPS.find((group) => group.status === status)?.word;

const useLink = () => useSyncExternalStore(client.subscribeConnected, client.link);

function Unreachable() {
  return useLink() === "unreachable" ? <p className="unreachable" role="status" data-testid="freshness">{unreachable}</p> : null;
}
/** In a place that is always there: after each sleep it shows for a moment, and nothing may move for that. */
const Updating = () => <span role="status" data-testid="freshness">Updating…</span>;

const SessionItem = memo(function SessionItem({ session, agent }: { session: Session; agent: string }) {
  return (
    <button type="button" className="session" data-testid={`session-${session.id}`} onClick={() => openSession(session.id)}>
      <span className="project">{session.project}</span>
      <span className={`status ${session.status}`}>{wordFor(session.status)}</span>
      <span className="title">{session.title}</span>
      <span className="agent">{agent}</span>
    </button>
  );
}, (a, b) => {
  // Counts change up to four times a second and are not shown.
  const [x, y] = [a.session, b.session];
  return x.id === y.id && x.title === y.title && x.project === y.project && a.agent === b.agent && x.status === y.status;
});

function Sessions({ offer, canInstall }: { offer: boolean; canInstall: boolean }) {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const agents = useSyncExternalStore(client.subscribeAgents, client.agents);
  const link = useLink();
  const names = new Map(agents?.map(({ id, name }) => [id, name]));
  return (
    <section className="list" data-testid="sessions">
      <header>
        <h1>Sessions</h1>
        <p>{link === "connecting" && <Updating />}</p>
        <button type="button" className="icon" aria-label="This phone" data-testid="menu" onClick={() => change({ menu: true })}>•••</button>
      </header>
      <Unreachable />
      <div className="scroll">
        {offer && (
          <aside className="offer" data-testid="offer">
            <p>Add ADE to your Home Screen, and it opens like an app. {!canInstall && "In your browser's menu, choose Add to Home screen or Add to phone."}</p>
            <div>
              {canInstall && <button type="button" className="primary" data-testid="install" onClick={install}>Add</button>}
              <button type="button" className="quiet-button" data-testid="offer-close" onClick={closeOffer}>{canInstall ? "Not now" : "OK"}</button>
            </div>
          </aside>
        )}
        {GROUPS.map(({ status, title }) => {
          const group = sessions.filter((session) => session.status === status);
          if (group.length === 0) return null;
          return (
            <section key={status} aria-label={title} data-testid={`group-${status}`}>
              <h2>{title}<span>{group.length}</span></h2>
              {group.map((session) => <SessionItem key={session.id} session={session} agent={names.get(session.agent) ?? session.agent} />)}
            </section>
          );
        })}
        {link === "connected" && sessions.length === 0 && <p className="empty">No sessions yet. Start one on your computer.</p>}
      </div>
    </section>
  );
}

function Chat({ sessionId }: { sessionId: string }) {
  const session = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId));
  const current = useSyncExternalStore(client.subscribeRequests, () => client.canAnswer(sessionId));
  const updating = useLink() !== "unreachable" && !current;
  return (
    <section className="chat" data-testid="chat">
      <header>
        <button type="button" className="icon" aria-label="Back to sessions" data-testid="back" onClick={goBack}>←</button>
        <div>
          <h1>{session?.title}</h1>
          <p>{updating ? <Updating /> : session?.project}</p>
        </div>
        {session && <span className={`status ${session.status}`}>{wordFor(session.status)}</span>}
      </header>
      <Unreachable />
      <Transcript />
      <Composer sessionId={sessionId} />
    </section>
  );
}

function Menu({ canInstall }: { canInstall: boolean }) {
  const [sure, setSure] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const leave = () => {
    setBusy(true);
    setProblem("");
    void disconnect().then((words) => {
      setBusy(false);
      setProblem(words ?? "");
    });
  };
  return (
    <Dialog name="this-phone" title={phoneName()} about={`Connected to ${computer}`} close={() => change({ menu: false })}>
      <p className="address">{location.host}</p>
      {canInstall && <button type="button" className="secondary" onClick={install}>Add to Home Screen</button>}
      {sure ? (
        <>
          <p>This deletes the saved sessions on this phone. Your agents go on. To connect again, you need a new code.</p>
          <button type="button" className="primary" data-testid="disconnect-sure" disabled={busy} onClick={leave}>{busy ? "Disconnecting" : "Disconnect"}</button>
          <button type="button" className="secondary" disabled={busy} onClick={() => setSure(false)}>Keep it connected</button>
        </>
      ) : <button type="button" className="secondary error" data-testid="disconnect" onClick={() => setSure(true)}>Disconnect this phone</button>}
      {problem && <p className="dialog-error" role="alert" data-testid="disconnect-problem">{problem}</p>}
    </Dialog>
  );
}

/** Touching a button must not close the keyboard first: the button would move away under the finger. */
const keepKeyboard = (event: MouseEvent) => {
  if ((event.target as Element).closest(".composer button")) event.preventDefault();
};

function App() {
  const { step, removed, sessionId, menu, offer, canInstall } = useSyncExternalStore(subscribeScreen, getScreen);
  return (
    <>
      <main className="phone" data-testid="phone" data-step={step} onMouseDown={keepKeyboard}>
        {step === "starting" ? <p className="starting" role="status">Connecting to {computer}</p>
          : step === "home-screen" ? <HomeScreenFirst />
          : step === "code" ? <CodeScreen removed={removed} />
          : sessionId === undefined ? <Sessions offer={offer} canInstall={canInstall} />
          : <Chat sessionId={sessionId} />}
      </main>
      {menu && <Menu canInstall={canInstall} />}
    </>
  );
}

start();
flushSync(() => createRoot(document.getElementById("root")!).render(<App />));
markPainted("ade:shell-painted");
