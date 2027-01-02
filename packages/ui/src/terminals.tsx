import { useSyncExternalStore } from "react";
import { addTerminal, closeTerminal, getScreen, isFull, pickTerminal, subscribeScreen, type Shell } from "./app.ts";
import { tabNames } from "./beside.ts";
import { client, useServer, useSession } from "./core.ts";
import { Icon } from "./icons.tsx";
import { shortPath } from "./links.ts";
import { serverName } from "./server-words.ts";
import { CommandRow } from "./command-menu.tsx";
import Terminal, { focusTerminal } from "./terminal.tsx";

/** The terminals of every session and server. Only the one in front of this one is on screen. */
export default function Terminals({ sessionId, shown }: { sessionId: string | undefined; shown: boolean }) {
  const screen = useSyncExternalStore(subscribeScreen, getScreen);
  const own = screen.terminals.filter((t) => t.sessionId === sessionId);
  const server = useServer(sessionId);
  const folder = useSession(sessionId)?.folder;
  const names = useTabNames(own);
  const front = sessionId === undefined ? undefined : screen.front[sessionId];
  return (
    <section className="terminals" hidden={!shown} aria-label="Terminals">
      <header className="panel-header">
        <div className="tabs">
          {own.map((shell, i) => {
            const name = names[i]!;
            return (
              <span key={shell.id} className="tab" data-on={shell.id === front || undefined}>
                <button type="button" aria-current={shell.id === front || undefined} data-testid="shell-tab" title={name} onClick={() => { pickTerminal(shell.sessionId, shell.id); requestAnimationFrame(() => focusTerminal(shell.id)); }}>{name}</button>
                <button type="button" aria-label={`Close ${name}`} title="Close" data-testid="close-terminal" onClick={() => closeTerminal(shell)}><Icon name="close" size={12} /></button>
              </span>
            );
          })}
        </div>
        <button type="button" className="icon-button" aria-label="New terminal" title="New terminal" data-testid="new-terminal" disabled={isFull(screen, sessionId)} onClick={() => addTerminal(false, sessionId)}><Icon name="plus" /></button>
      </header>
      <p className="where" data-testid="shell-where">{serverName(server)}<span className="code-order">{folder ? shortPath(folder) : "~"}</span></p>
      {shown && folder && server?.state === "ready" && sessionId !== undefined && <CommandRow sessionId={sessionId} full={isFull(screen, sessionId)} />}
      <div className="screens">
        {screen.terminals.map((shell) => <Terminal key={shell.id} shell={shell} shown={shown && shell.id === front && shell.sessionId === sessionId} />)}
      </div>
    </section>
  );
}

/** They change with what runs in front. */
function useTabNames(own: readonly Shell[]): string[] {
  const names = useSyncExternalStore(client.onFrame, () => JSON.stringify(tabNames(own.map(({ id, sessionId, flood }) => (flood ? "Flood" : client.of(sessionId).terminals.command(id))))));
  return JSON.parse(names) as string[];
}
