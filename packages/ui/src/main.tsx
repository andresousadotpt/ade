import { markPainted } from "./bench.ts";
import { useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { getScreen, loadPanels, panels, start, subscribeScreen } from "./app.ts";
import { ChatHeader } from "./chat-header.tsx";
import { Composer } from "./composer.tsx";
import { NewSession } from "./new-session.tsx";
import { Question } from "./question.tsx";
import { LeftRail, RightRail } from "./rails.tsx";
import { Sessions } from "./sessions.tsx";
import { Side } from "./side.tsx";
import { Transcript } from "./transcript.tsx";

function App() {
  const { sessionId, creating, signIn, list, tool, phones, terminals } = useSyncExternalStore(subscribeScreen, getScreen);
  const { SignIn, Phones } = panels;
  return (
    <>
      <main className="app">
        <LeftRail />
        <div className="window">
          {list && <Sessions key="list" openId={sessionId} creating={creating} />}
          {creating ? <NewSession key="new" canClose={sessionId !== undefined} /> : (
            <section key="chat" className="chat">
              <ChatHeader sessionId={sessionId} />
              <Transcript />
              {sessionId && <Question sessionId={sessionId} />}
              {sessionId && <Composer sessionId={sessionId} />}
            </section>
          )}
          <Side key="side" tool={creating ? undefined : tool} sessionId={sessionId} terminals={terminals.length > 0} loaded={panels.Diff !== undefined} />
        </div>
        <RightRail />
      </main>
      {signIn && SignIn && <SignIn key={signIn.agent} agent={signIn.agent} sessionId={signIn.sessionId} />}
      {phones && Phones && <Phones />}
    </>
  );
}

// Ask the cache and the server first: both can work while React draws the empty screen.
start();
flushSync(() => createRoot(document.getElementById("root")!).render(<App />));
markPainted("ade:shell-painted");
requestIdleCallback(() => void loadPanels(), { timeout: 3_000 });
