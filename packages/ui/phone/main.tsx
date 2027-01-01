import { markPainted } from "../src/bench.ts";
import type { Session } from "@ade/client";
import { useEffect, useState, useSyncExternalStore, type MouseEvent } from "react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { AboveComposer } from "../src/above-composer.tsx";
import { Composer } from "../src/composer.tsx";
import { client, useServer, useServers } from "../src/core.ts";
import { Dialog } from "../src/dialog.tsx";
import { foldHelpers } from "../src/helper-words.ts";
import { showHidden } from "../src/hidden-characters.ts";
import { Icon } from "../src/icons.tsx";
import { ProblemCards } from "../src/problem-card.tsx";
import { signWords } from "../src/problems.ts";
import { useProblems } from "../src/use-problems.ts";
import { awayWords, serverName } from "../src/server-words.ts";
import { counts, groupSessions } from "../src/session-list.ts";
import { SessionRow, Status } from "../src/session-row.tsx";
import { Transcript } from "../src/transcript.tsx";
import { change, closeOffer, computer, disconnect, getScreen, goBack, install, openChanges, openForm, openSession, phoneName, start, subscribeScreen, unreachable } from "./app.ts";
import { ChangesScreen } from "./changes.tsx";
import { CodeScreen, HomeScreenFirst } from "./connect.tsx";
import { KeyWarning } from "./key-warning.tsx";
import { NewSessionScreen } from "./new-session.tsx";
import { NotifyRow, NotifyScreen } from "./notify.tsx";
import { OpenCard } from "./open-card.tsx";

/** First what needs the user. What is settled starts closed. */
const GROUPS = [["needs_you", "Needs you"], ["done", "Done"], ["working", "Working"], ["settled", "Settled"]] as const;

const useLink = (sessionId?: string) => useSyncExternalStore(client.subscribeConnected, () => client.link(sessionId));

/** This computer is the way to all others, so without it there is nothing else to say. */
function Unreachable({ sessionId }: { sessionId?: string }) {
  const server = useServer(sessionId);
  const words = useLink() === "unreachable" ? unreachable
    : server !== undefined && server.key !== "" && (server.state === "offline" || server.state === "refused") ? `${awayWords(server)}.` : undefined;
  return words === undefined ? null : <p className="unreachable" role="status" data-testid="freshness">{words}</p>;
}
/** In a place that is always there: after each sleep it shows for a moment, and nothing may move for that. */
const Updating = () => <span role="status" data-testid="freshness">Updating…</span>;

function Group({ name, title, sessions, working }: { name: string; title: string; sessions: Session[]; working: ReadonlyMap<string, number> }) {
  const [open, setOpen] = useState(name !== "settled");
  if (sessions.length === 0) return null;
  return (
    <section aria-label={title} data-testid={`group-${name}`}>
      {name === "settled" ? (
        <button type="button" className="group-title" aria-expanded={open} onClick={() => setOpen(!open)}>{title}<span>{sessions.length}</span><Icon name={open ? "down" : "right"} /></button>
      ) : <h2 className="group-title">{title}<span>{sessions.length}</span></h2>}
      {open && sessions.map((session) => <SessionRow key={session.id} session={session} open={false} pick={openSession} helpers={working.get(session.id)} />)}
    </section>
  );
}

function Sessions({ offer, canInstall, covered }: { offer: boolean; canInstall: boolean; covered: boolean }) {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const link = useLink();
  const folded = foldHelpers(sessions, useServers());
  const groups = groupSessions(folded.sessions);
  return (
    <section className="list" data-testid="sessions" inert={covered}>
      <header>
        <h1>Sessions</h1>
        <p>{link === "connecting" && <Updating />}</p>
        <Problems />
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
        {GROUPS.map(([name, title]) => <Group key={name} name={name} title={title} sessions={groups[name]} working={folded.working} />)}
        {link === "connected" && sessions.length === 0 && <p className="empty">No sessions yet. Start the first one on your computer.</p>}
      </div>
      <button type="button" className="fab" aria-label="New session" data-testid="new" onClick={openForm}><Icon name="plus" size={24} /></button>
    </section>
  );
}

/** Only while a server has a problem that the user did not dismiss. */
function Problems() {
  const found = useProblems();
  const [open, setOpen] = useState(false);
  // A later one shows its sign first.
  useEffect(() => {
    if (found.length === 0) setOpen(false);
  }, [found.length === 0]);
  if (found.length === 0) return null;
  return (
    <>
      <button type="button" className={`icon problem-sign is-${found[0]!.problem.level}`} aria-label={signWords(found)} data-testid="problems-open" onClick={() => setOpen(true)}><Icon name="alert" size={20} /></button>
      {open && <Dialog name="problems-dialog" title={found.length === 1 ? "A server has a problem" : "Problems of your servers"} about="" close={() => setOpen(false)}><ProblemCards found={found} /></Dialog>}
    </>
  );
}

function Chat({ sessionId, covered }: { sessionId: string; covered: boolean }) {
  const session = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId));
  const current = useSyncExternalStore(client.subscribeRequests, () => client.canAnswer(sessionId));
  const server = useServer(sessionId);
  const links = [useLink(), useLink(sessionId)];
  const updating = !links.includes("unreachable") && !current;
  const { changes } = session ?? {};
  return (
    <section className="chat" data-testid="chat" inert={covered}>
      <header>
        <button type="button" className="icon" aria-label="Back to sessions" data-testid="back" onClick={goBack}><Icon name="back" size={20} /></button>
        <div>
          <h1>{session?.title}</h1>
          <p>{updating ? <Updating /> : session && `${serverName(server) || computer}, ${showHidden(session.branch ?? session.project).text}`}</p>
        </div>
        {session && <Status session={session} />}
        {changes && changes.files > 0 && (
          <button type="button" className="icon" aria-label={`See ${changes.files} changed ${changes.files === 1 ? "file" : "files"}`} data-testid="see-all-changes" onClick={openChanges}>
            <Icon name="changes" size={20} /><small>{counts(changes) || changes.files}</small>
          </button>
        )}
      </header>
      <Unreachable sessionId={sessionId} />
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
      <NotifyRow />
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

function Changes({ sessionId }: { sessionId: string }) {
  const session = useSyncExternalStore(client.subscribeSessions, () => client.sessions().find((s) => s.id === sessionId));
  return session ? <ChangesScreen key={sessionId} session={session} /> : null;
}

/** Touching a button must not close the keyboard first: the button would move away under the finger. */
const keepKeyboard = (event: MouseEvent) => {
  if ((event.target as Element).closest(".composer button, .question-card button, .above-composer button")) event.preventDefault();
};

function App() {
  const { step, removed, sessionId, changes, creating, menu, offer, canInstall } = useSyncExternalStore(subscribeScreen, getScreen);
  return (
    <>
      <main className="phone" data-testid="phone" data-step={step} onMouseDown={keepKeyboard}>
        {step === "starting" ? <p className="starting" role="status">Connecting to {computer}</p>
          : step === "home-screen" ? <HomeScreenFirst />
          : step === "code" ? <CodeScreen removed={removed} />
          : step === "notify" ? <NotifyScreen />
          : sessionId === undefined ? <Sessions offer={offer} canInstall={canInstall} covered={creating} />
          : <Chat sessionId={sessionId} covered={changes} />}
        {step === "app" && creating && <NewSessionScreen />}
        {step === "app" && changes && sessionId !== undefined && <Changes sessionId={sessionId} />}
      </main>
      {menu && <Menu canInstall={canInstall} />}
      <KeyWarning />
    </>
  );
}

start();
flushSync(() => createRoot(document.getElementById("root")!).render(<App />));
markPainted("ade:shell-painted");
