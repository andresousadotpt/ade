import { markPainted } from "../src/bench.ts";
import { useState, useSyncExternalStore, type MouseEvent } from "react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { client } from "../src/core.ts";
import { Dialog } from "../src/dialog.tsx";
import { change, computer, disconnect, getScreen, install, phoneName, start, subscribeScreen } from "./app.ts";
import { ChangesScreen } from "./changes.tsx";
import { Chat } from "./chat.tsx";
import { CodeScreen, HomeScreenFirst } from "./connect.tsx";
import { KeyWarning } from "./key-warning.tsx";
import { NewSessionScreen } from "./new-session.tsx";
import { NotifyRow, NotifyScreen } from "./notify.tsx";
import { Sessions } from "./sessions.tsx";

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
  if ((event.target as Element).closest(".composer button, .question-card button, .chat > .card button, .above-composer button")) event.preventDefault();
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
