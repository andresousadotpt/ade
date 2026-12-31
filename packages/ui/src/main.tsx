import { probe, markPainted } from "./bench.ts";
import type { Session } from "@ade/client";
import { memo, useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { client, getScreen, loadPanels, MAX_TERMINALS, openSession, openTerminal, panels, start, subscribeScreen, toggleDiff } from "./app.ts";
import { Composer } from "./composer.tsx";
import { Transcript } from "./transcript.tsx";

const STATUS = { running: "Running", needs_you: "Needs you", done: "Done" } as const;

const SessionItem = memo(function SessionItem({ session, open }: { session: Session; open: boolean }) {
  return (
    <button
      type="button" className="session" data-testid={`session-${session.id}`} aria-current={open || undefined}
      onClick={() => openSession(session.id)}
    >
      <span className="project">{session.project}</span>
      <span className={`status ${session.status}`}>{STATUS[session.status]}</span>
      <span className="title">{session.title}</span>
      <span className="agent">{session.agent}</span>
    </button>
  );
}, (a, b) => {
  // Counts change up to four times a second and are not shown.
  const [x, y] = [a.session, b.session];
  return a.open === b.open && x.id === y.id && x.title === y.title && x.project === y.project && x.agent === y.agent && x.status === y.status;
});

function Sessions({ openId }: { openId: string | undefined }) {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  return (
    <nav className="sessions" aria-label="Sessions">
      {sessions.map((s) => <SessionItem key={s.id} session={s} open={s.id === openId} />)}
    </nav>
  );
}

function Title({ sessionId }: { sessionId: string | undefined }) {
  const session = useSyncExternalStore(client.subscribeSessions, client.sessions).find((s) => s.id === sessionId);
  return <h1>{session?.title}<span>{session?.project}</span></h1>;
}

function App() {
  const { sessionId, diff, terminals } = useSyncExternalStore(subscribeScreen, getScreen);
  const side = diff || terminals.length > 0;
  const { Diff, Terminal } = panels;
  const full = terminals.length >= MAX_TERMINALS;
  return (
    <main className={side ? "app with-side" : "app"}>
      <Sessions openId={sessionId} />
      <section className="chat">
        <header className="chat-header">
          <Title sessionId={sessionId} />
          <button type="button" data-testid="open-diff" aria-pressed={diff} onClick={toggleDiff}>Changes</button>
          <button type="button" data-testid="open-terminal" disabled={full} onClick={() => openTerminal()}>Terminal</button>
          {probe && <button type="button" data-testid="open-flood" disabled={full} onClick={() => openTerminal(true)}>Flood</button>}
        </header>
        <Transcript />
        {sessionId && <Composer sessionId={sessionId} />}
      </section>
      {side && (
        <aside className="side">
          {diff && Diff && <Diff />}
          {terminals.length > 0 && Terminal && (
            <div className={terminals.length > 2 ? "terminals many" : "terminals"}>
              {terminals.map((t) => <Terminal key={t.id} id={t.id} flood={t.flood} />)}
            </div>
          )}
        </aside>
      )}
    </main>
  );
}

// Ask the cache and the server first: both can work while React draws the empty screen.
start();
flushSync(() => createRoot(document.getElementById("root")!).render(<App />));
markPainted("ade:shell-painted");
requestIdleCallback(() => void loadPanels(), { timeout: 3_000 });
