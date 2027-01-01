import type { RunAnswer } from "@ade/client";
import { useEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent, type MouseEvent } from "react";
import { AboutValues } from "./cautions.tsx";
import { client, frameStore, useServers } from "./core.ts";
import { Guard } from "./guard.tsx";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { notificationsOn } from "./news.ts";
import { serverName } from "./server-words.ts";
import { keyOf, WaitingRuns, type Asked } from "./terminal-runs.ts";
import { useClickGuard } from "./use-click-guard.ts";
import { useRead } from "./use-read.ts";
import { list } from "./variables.ts";

const words = (text: string) => showHidden(text).text;

const store = frameStore();
const waiting = new WaitingRuns(client, (news) => {
  // With a frame, like the rest of the screen.
  store.changed();
  if (news && notificationsOn()) window.ade!.notify({ sessionId: "terminal", title: "A terminal", state: "command" });
});

function watch(): () => void {
  const stops = [client.onRuns((server) => void waiting.ask(server)), client.subscribeConnected(waiting.load), client.subscribeServers(waiting.load)];
  return () => {
    for (const stop of stops) stop();
  };
}

/** Commands from `ade run` in a terminal, the oldest first. They belong to no session, so the card is over every page. */
export function TerminalRuns() {
  const runs = useSyncExternalStore(store.subscribe, waiting.all);
  useEffect(watch, []);
  return <First runs={runs} />;
}

/** One that can't be drawn must not hide those of the other servers. */
function First({ runs: [first, ...rest] }: { runs: readonly Asked[] }) {
  return first ? <Guard key={keyOf(first)} instead={<First runs={rest} />}><TerminalRun run={first} more={rest.length} /></Guard> : null;
}

/** Nothing can tell if the user or an agent typed it, so the card says that, and Enter never allows it. */
function TerminalRun({ run: { server, id, command: given, folder, project, environment, names, cautions }, more }: { run: Asked; more: number }) {
  const connected = useSyncExternalStore(client.subscribeConnected, () => client.server(server)?.isConnected() === true);
  const on = useServers().find(({ key }) => key === server);
  const [sending, setSending] = useState<RunAnswer>();
  const [problem, setProblem] = useState("");
  const card = useRef<HTMLElement>(null);
  const counts = useClickGuard(card, ".question-actions button", id, true);
  const { end, read, long } = useRead();
  const command = showHidden(given);
  const many = names.length > 1;
  const off = !connected || sending !== undefined;
  const answer = (picked: RunAnswer) => (event: MouseEvent) => {
    if (off || !counts(event.nativeEvent)) return;
    setProblem("");
    setSending(picked);
    client.server(server)!.answerRun(id, picked).catch((error: unknown) => {
      setSending(undefined);
      setProblem(error instanceof TypeError ? "The server did not answer" : (error as Error).message);
    });
  };
  const noEnter = (event: KeyboardEvent) => {
    if (event.key === "Enter") event.preventDefault();
  };
  const label = (picked: RunAnswer, text: string) => (sending === picked ? "Sending" : text);
  return (
    <section ref={card} className="question-card value-card terminal-run" data-testid="terminal-run" role="alertdialog" aria-label="A terminal wants to run a command">
      <div className="question-body">
        <div>
          <h2>Run this with <span className="code-order">{words(list(names))}</span>?</h2>
          <p className="question-message">A program in a terminal{server === "" ? "" : ` on ${serverName(on)}`} is asking. That can be you, or an agent</p>
        </div>
        <pre className="ask-detail code-order open" data-testid="run-command" tabIndex={0} aria-label="The whole command">{command.text}<i ref={end} className="text-end" aria-hidden /></pre>
        {long && <p className="form-note">{read ? "This is the whole command" : "Scroll to the end of the command before you allow it"}</p>}
        {command.count > 0 && <p className="form-note warning">{command.count === 1 ? "1 hidden character is" : `${command.count} hidden characters are`} shown by code, such as {"<U+202E>"}</p>}
        <ul className="facts">
          <li><Icon name="folder" /><span>In <span className="code-order">{words(folder)}</span>, with the secrets for <span className="code-order">{words(project)}</span>, {environment}</span></li>
          <AboutValues names={names} cautions={cautions} />
          <li className="warn"><Icon name="alert" /><span>Code that it runs could reveal the {many ? "values" : "value"}</span></li>
        </ul>
        <p className="form-note">“Allow again” counts until ADE's server ends, also when files change that it runs. You can take it back in Servers, Environment</p>
        {more > 0 && <p className="form-note">{more === 1 ? "1 more command waits" : `${more} more commands wait`}</p>}
        <p className="form-note error" role="alert">{problem}</p>
      </div>
      <div className="question-actions to-end">
        <button type="button" className="refuse" data-testid="run-no" disabled={off} onClick={answer("no")}>{label("no", "Don't allow")}</button>
        <button type="button" className="secondary" data-testid="run-again" disabled={off || !read} onKeyDown={noEnter} onClick={answer("again")}>{label("again", "Allow again")}</button>
        <button type="button" className="primary" data-testid="run-once" disabled={off || !read} onKeyDown={noEnter} onClick={answer("once")}>{label("once", "Allow once")}</button>
      </div>
    </section>
  );
}
