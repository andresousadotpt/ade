import { markPainted } from "./bench.ts";
import { useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { AboveComposer } from "./above-composer.tsx";
import { closeAdd, closeBack, closeCommands, closeRequest, closeSnooze, closeWatch, firstScreen, getScreen, loadAhead, ownerOf, panels, start, subscribeScreen } from "./app.ts";
import { ChatHeader } from "./chat-header.tsx";
import { Composer } from "./composer.tsx";
import { useServers } from "./core.ts";
import { Guard } from "./guard.tsx";
import { KeyWarning } from "./key-warning.tsx";
import { NewSession } from "./new-session.tsx";
import { OpenCard } from "./open-card.tsx";
import { ReplyToThis } from "./reply.tsx";
import { useSetup } from "./role.ts";
import { LeftRail, RightRail } from "./rails.tsx";
import { Sessions } from "./sessions.tsx";
import { Side } from "./side.tsx";
import { SnoozeDialog } from "./snooze.tsx";
import { TerminalRuns } from "./terminal-run.tsx";
import { Transcript } from "./transcript.tsx";

function App() {
  const { sessionId, creating, signIn, list, tool, find, findFor, settings, setting, servers, market, issues, schedules, usage, request, watch, back, compare, snooze, everything, commands, adding, terminals } = useSyncExternalStore(subscribeScreen, getScreen);
  const { SignIn, Settings, Servers, Market, Issues, Schedules, Usage, Request, Watch, Back, Compare, Commands, FindBar, Everything, FirstRun, AddServer } = panels;
  useSetup();
  useServers();
  const first = firstScreen();
  const at = typeof servers === "object" && "server" in servers ? ownerOf(servers.server) : undefined;
  const covered = creating || compare !== undefined || settings !== undefined || servers !== undefined || market !== undefined || issues !== undefined || schedules !== undefined || usage !== undefined;
  return (
    <>
      {first ? <main className="app first-run"><div className="window">{FirstRun && <Guard><FirstRun screen={first} /></Guard>}</div></main> : <main className="app">
        <LeftRail />
        <div className="window">
          {list && !settings && !servers && !market && !issues && !schedules && !usage && <Guard key="list"><Sessions openId={sessionId} creating={creating} compare={compare} /></Guard>}
          <Guard key="page" shows={JSON.stringify([settings, servers, market, issues?.view, issues?.open?.url, schedules, usage, creating, compare, sessionId])}>{settings && Settings ? <Settings key="settings" page={settings} setting={setting} />
            : servers && Servers ? <Servers key="servers" page={servers} />
            : market && Market ? <Market key="market" page={market} />
            : issues && Issues ? <Issues key="issues" page={issues} />
            : schedules && Schedules ? <Schedules key="schedules" page={schedules} />
            : usage && Usage ? <Usage key="usage" page={usage} />
            : compare !== undefined && Compare ? <Compare key={`compare ${compare}`} group={compare} />
            : creating ? <NewSession key="new" canClose={sessionId !== undefined} />
            : (
              <section key="chat" className="chat">
                <ChatHeader sessionId={sessionId} />
                <Transcript />
                {sessionId && find > 0 && FindBar && <FindBar key={sessionId} sessionId={sessionId} asked={find} first={findFor} />}
                {sessionId && <AboveComposer sessionId={sessionId} />}
                {sessionId && <OpenCard sessionId={sessionId} />}
                {sessionId && <Composer sessionId={sessionId} />}
              </section>
            )}</Guard>
          <Guard key="side" shows={`${at ?? sessionId} ${tool}`}><Side tool={at !== undefined && terminals.some((shell) => shell.sessionId === at) ? "terminal" : covered ? undefined : tool} sessionId={at ?? sessionId} terminals={terminals.length > 0} loaded={tool === "files" ? panels.Files !== undefined : panels.Diff !== undefined} /></Guard>
        </div>
        <RightRail />
      </main>}
      {adding && AddServer && <Guard instead={null}><AddServer first={adding} close={closeAdd} /></Guard>}
      {commands && Commands && <Guard instead={null}><Commands {...commands} close={closeCommands} /></Guard>}
      {request && Request && <Guard instead={null}><Request key={request.sessionId} {...request} close={closeRequest} /></Guard>}
      {back && Back && <Guard instead={null}><Back key={`${back.sessionId} ${back.row.id}`} {...back} close={closeBack} /></Guard>}
      {watch !== undefined && Watch && <Guard instead={null}><Watch key={watch} sessionId={watch} close={closeWatch} /></Guard>}
      {snooze !== undefined && <Guard instead={null}><SnoozeDialog key={snooze} sessionId={snooze} close={closeSnooze} /></Guard>}
      {everything && Everything && <Guard instead={null}><Everything /></Guard>}
      {signIn && SignIn && <Guard key={`${signIn.server} ${signIn.agent}`}><SignIn {...signIn} /></Guard>}
      <Guard instead={null}><TerminalRuns /></Guard>
      <Guard instead={null}><ReplyToThis /></Guard>
      <KeyWarning />
    </>
  );
}

// Ask the cache and the server first: both can work while React draws the empty screen.
start();
flushSync(() => createRoot(document.getElementById("root")!).render(<App />));
markPainted("ade:shell-painted");
requestIdleCallback(() => void loadAhead(), { timeout: 3_000 });
