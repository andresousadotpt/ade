import { markPainted } from "./bench.ts";
import { useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { AboveComposer } from "./above-composer.tsx";
import { getScreen, loadPanels, panels, start, subscribeScreen } from "./app.ts";
import { ChatHeader } from "./chat-header.tsx";
import { Composer } from "./composer.tsx";
import { KeyWarning } from "./key-warning.tsx";
import { NewSession } from "./new-session.tsx";
import { OpenCard } from "./open-card.tsx";
import { LeftRail, RightRail } from "./rails.tsx";
import { Sessions } from "./sessions.tsx";
import { Side } from "./side.tsx";
import { TerminalRuns } from "./terminal-run.tsx";
import { Transcript } from "./transcript.tsx";

function App() {
  const { sessionId, creating, signIn, list, tool, find, settings, terminals } = useSyncExternalStore(subscribeScreen, getScreen);
  const { SignIn, Settings, FindBar } = panels;
  const covered = creating || settings !== undefined;
  return (
    <>
      <main className="app">
        <LeftRail />
        <div className="window">
          {list && !settings && <Sessions key="list" openId={sessionId} creating={creating} />}
          {settings && Settings ? <Settings key="settings" page={settings} />
            : creating ? <NewSession key="new" canClose={sessionId !== undefined} />
            : (
              <section key="chat" className="chat">
                <ChatHeader sessionId={sessionId} />
                <Transcript />
                {sessionId && find > 0 && FindBar && <FindBar key={sessionId} sessionId={sessionId} asked={find} />}
                {sessionId && <AboveComposer sessionId={sessionId} />}
                {sessionId && <OpenCard sessionId={sessionId} />}
                {sessionId && <Composer sessionId={sessionId} />}
              </section>
            )}
          <Side key="side" tool={covered ? undefined : tool} sessionId={sessionId} terminals={terminals.length > 0} loaded={tool === "files" ? panels.Files !== undefined : panels.Diff !== undefined} />
        </div>
        <RightRail />
      </main>
      {signIn && SignIn && <SignIn key={signIn.agent} agent={signIn.agent} sessionId={signIn.sessionId} />}
      <TerminalRuns />
      <KeyWarning />
    </>
  );
}

// Ask the cache and the server first: both can work while React draws the empty screen.
start();
flushSync(() => createRoot(document.getElementById("root")!).render(<App />));
markPainted("ade:shell-painted");
requestIdleCallback(() => void loadPanels(), { timeout: 3_000 });
