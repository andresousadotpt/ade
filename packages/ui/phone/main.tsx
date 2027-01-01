import { markPainted } from "../src/bench.ts";
import type { Session } from "@ade/client";
import { useState, useSyncExternalStore, type MouseEvent } from "react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { AboveComposer } from "../src/above-composer.tsx";
import { Composer } from "../src/composer.tsx";
import { client } from "../src/core.ts";
import { Dialog } from "../src/dialog.tsx";
import { showHidden } from "../src/hidden-characters.ts";
import { Icon } from "../src/icons.tsx";
import { groupSessions } from "../src/session-list.ts";
import { SessionRow, Status } from "../src/session-row.tsx";
import { Transcript } from "../src/transcript.tsx";
import { change, closeOffer, computer, disconnect, getScreen, goBack, install, openSession, phoneName, start, subscribeScreen, unreachable } from "./app.ts";
import { CodeScreen, HomeScreenFirst } from "./connect.tsx";
import { KeyWarning } from "./key-warning.tsx";
import { OpenCard } from "./open-card.tsx";

/** First what needs the user. What is settled starts closed. */
const GROUPS = [["needs_you", "Needs you"], ["done", "Done"], ["working", "Working"], ["settled", "Settled"]] as const;

const useLink = () => useSyncExternalStore(client.subscribeConnected, client.link);

function Unreachable() {
  return useLink() === "unreachable" ? <p className="unreachable" role="status" data-testid="freshness">{unreachable}</p> : null;
}
/** In a place that is always there: after each sleep it shows for a moment, and nothing may move for that. */
const Updating = () => <span role="status" data-testid="freshness">Updating…</span>;

function Group({ name, title, sessions }: { name: string; title: string; sessions: Session[] }) {
  const [open, setOpen] = useState(name !== "settled");
  if (sessions.length === 0) return null;
  return (
    <section aria-label={title} data-testid={`group-${name}`}>
      {name === "settled" ? (
        <button type="button" className="group-title" aria-expanded={open} onClick={() => setOpen(!open)}>{title}<span>{sessions.length}</span><Icon name={open ? "down" : "right"} /></button>
      ) : <h2 className="group-title">{title}<span>{sessions.length}</span></h2>}
      {open && sessions.map((session) => <SessionRow key={session.id} session={session} computer={computer} open={false} pick={openSession} />)}
    </section>
  );
}

function Sessions({ offer, canInstall }: { offer: boolean; canInstall: boolean }) {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const link = useLink();
  const groups = groupSessions(sessions);
  return (
    <section className="list" data-testid="sessions">
      <header>
        <h1>Sessions</h1>
        <p>{link === "connecting" && <Updating />}</p>
        <button type="button" className="icon" aria-label="This phone" data-testid="menu" onClick={() => change({ menu: true })}><Icon name="more" size={20} /></button>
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
        {GROUPS.map(([name, title]) => <Group key={name} name={name} title={title} sessions={groups[name]} />)}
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
        <button type="button" className="icon" aria-label="Back to sessions" data-testid="back" onClick={goBack}><Icon name="back" size={20} /></button>
        <div>
          <h1>{session?.title}</h1>
          <p>{updating ? <Updating /> : session && `${computer}, ${showHidden(session.branch ?? session.project).text}`}</p>
        </div>
        {session && <Status session={session} />}
      </header>
      <Unreachable />
      <Transcript />
      <AboveComposer sessionId={sessionId} />
      <OpenCard sessionId={sessionId} />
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
  if ((event.target as Element).closest(".composer button, .question-card button, .above-composer button")) event.preventDefault();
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
      <KeyWarning />
    </>
  );
}

start();
flushSync(() => createRoot(document.getElementById("root")!).render(<App />));
markPainted("ade:shell-painted");
