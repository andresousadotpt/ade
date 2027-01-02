import type { CommandAnswer, CommandRow, Place, SecretRow } from "@ade/client";
import { memo, useRef, useState, useSyncExternalStore, type KeyboardEvent, type MouseEvent } from "react";
import { AgentIcon, useAgent } from "./agent-icon.tsx";
import { AboutValues } from "./cautions.tsx";
import { client, entry, useServer, useServers, useSession } from "./core.ts";
import { Back, Doubts } from "./doubts.tsx";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { PlaceMenu } from "./place-menu.tsx";
import { ProposalCard } from "./proposal-card.tsx";
import { QuestionCard } from "./question.tsx";
import { serverName } from "./server-words.ts";
import { useAgentName, useCard } from "./use-card.ts";
import { useClickGuard } from "./use-click-guard.ts";
import { useRead } from "./use-read.ts";
import { ValueField, type Field } from "./value-field.tsx";
import { doubts, list, valueProblem, type Doubt } from "./variables.ts";

const words = (text: string) => showHidden(text).text;

/** What waits for the user, above the composer. */
export const OpenCard = memo(function OpenCard({ sessionId }: { sessionId: string }) {
  const row = useCard(sessionId);
  if (!row) return null;
  const key = `${sessionId}:${row.id}`;
  return row.type === "question" ? <QuestionCard key={key} sessionId={sessionId} row={row} />
    : row.type === "secret" ? <SecretCard key={key} sessionId={sessionId} row={row} />
    : row.type === "proposal" ? <ProposalCard key={key} sessionId={sessionId} row={row} />
    : <CommandCard key={key} sessionId={sessionId} row={row} />;
});

/** The name of its server, when there are several. */
function useWhere(sessionId: string): string | undefined {
  const server = useServer(sessionId);
  const several = useServers().length > 1;
  return server && (several || server.key !== "") ? serverName(server) : undefined;
}

/** What a card that answers the server needs. */
function useAnswer(sessionId: string, rowId: string) {
  const ready = useSyncExternalStore(client.subscribeRequests, () => client.canAnswer(sessionId));
  const sending = useSyncExternalStore(client.subscribeRequests, () => client.picked(sessionId, rowId));
  const [problem, setProblem] = useState("");
  return { ready, sending, off: !ready || sending !== undefined, problem, setProblem };
}

/**
 * The agent needs a value. It never takes the focus when it appears. What is typed is only in the field: the card knows
 * nothing about it, and the field is emptied when it is saved and when the card goes away. The focus doesn't move to the
 * composer then, because someone may still be typing the value.
 */
function SecretCard({ sessionId, row }: { sessionId: string; row: SecretRow }) {
  const agent = useAgentName(sessionId);
  const { sending, off, problem, setProblem } = useAnswer(sessionId, row.id);
  const [place, setPlace] = useState<Place>({ allProjects: false, environment: row.environment });
  const [doubt, setDoubt] = useState<{ found: Doubt[]; result: "saved" | "session" }>();
  const card = useRef<HTMLElement>(null);
  const field = useRef<Field>(null);
  const counts = useClickGuard(card, ".question-actions button", doubt);
  const name = words(row.name);
  const on = useWhere(sessionId);

  const send = (result: "saved" | "session", sure = false) => {
    const { value } = field.current!;
    const wrong = valueProblem(value);
    if (wrong !== undefined) {
      setProblem(wrong);
      field.current!.focus();
      return;
    }
    setProblem("");
    const found = sure ? [] : doubts(value, "secret");
    if (found.length > 0) return setDoubt({ found, result });
    void client.answerSecret(sessionId, row.id, result === "saved" ? { result, value, ...place } : { result, value }).then(({ ok, ...answer }) => {
      if (ok && field.current) field.current.value = "";
      if ("message" in answer) setProblem(answer.message);
      setDoubt(undefined);
    });
  };
  const guarded = (action: () => void) => (event: MouseEvent) => {
    if (!off && counts(event.nativeEvent)) action();
  };
  return (
    <section ref={card} className="question-card value-card" data-testid="secret-card" data-row-id={row.id} aria-label={`${agent} needs ${name}`}>
      <div className="question-body" hidden={doubt !== undefined}>
        <h2>{agent} needs <span className="code-order">{name}</span></h2>
        {row.reason !== "" && <p className="question-message">{agent} wrote: {words(row.reason)}</p>}
        {row.usedFor && <pre className="ask-detail code-order">{words(row.usedFor)}</pre>}
        <div className="value-label">Value</div>
        <ValueField field={field} secret testId="secret-value" off={sending !== undefined} changed={() => setProblem("")} enter={() => { if (!off) send("saved"); }} />
        <div className="value-places">
          <PlaceMenu testId="secret-place" project={row.project} environment={row.environment} place={place} change={setPlace} disabled={sending !== undefined} />
          {on !== undefined && <span className="with-icon" data-testid="secret-server"><Icon name="server" />On {on}</span>}
        </div>
        <p className="form-note">{agent} is told only that the variable exists. Commands you approve can use the value, and code they run could reveal it, so use a test value.</p>
        <p className="form-note error" role="alert" data-testid="secret-problem">{problem}</p>
      </div>
      {doubt ? (
        <>
          <div className="question-body" role="alert"><h2>{doubt.found[0]!.title}</h2><p className="question-message">{name} is for {row.environment}</p><Doubts doubts={doubt.found} /></div>
          <div className="question-actions to-end">
            <button type="button" className="refuse" data-testid="secret-anyway" disabled={off} onClick={guarded(() => send(doubt.result, true))}>{sending !== undefined ? "Sending" : doubt.result === "saved" ? "Save anyway" : "Use it anyway"}</button>
            <Back words="Use another value" testId="secret-another" back={() => { setDoubt(undefined); requestAnimationFrame(() => field.current?.focus()); }} />
          </div>
        </>
      ) : (
        <div className="question-actions">
          <button type="button" className="primary" data-testid="secret-save" disabled={off} onClick={guarded(() => send("saved"))}>{sending === "saved" ? "Saving" : "Save variable"}</button>
          <button type="button" className="secondary" data-testid="secret-session" disabled={off} onClick={guarded(() => send("session"))}>Only for this session</button>
          <button type="button" className="quiet-button" data-testid="secret-decline" disabled={off} onClick={guarded(() => void client.answerSecret(sessionId, row.id, { result: "declined" }).then((answer) => { if (!answer.ok) setProblem(answer.message); }))}>Decline</button>
        </div>
      )}
    </section>
  );
}

const files = (count: number) => (count === 1 ? "1 file" : `${count.toLocaleString("en")} files`);

/** The agent wants to run a command with secrets. The whole command is there, and Enter never allows it. */
function CommandCard({ sessionId, row }: { sessionId: string; row: CommandRow }) {
  const own = useAgentName(sessionId);
  const { sending, off, problem, setProblem } = useAnswer(sessionId, row.id);
  const card = useRef<HTMLElement>(null);
  // Changes on disk while the card is open are something new to decide on.
  const session = useSession(sessionId);
  const link = session?.link ?? undefined;
  const logo = useAgent(session?.agent, sessionId);
  const on = useWhere(sessionId);
  // In a session of a link, the other server asks.
  const agent = link ? words(link.name) : own;
  const changes = session?.changes ?? null;
  const counts = useClickGuard(card, ".question-actions button", `${row.id} ${changes?.rev}`);
  const { end, read, long } = useRead();
  const command = showHidden(row.command);
  const many = row.names.length > 1;
  const answer = (picked: CommandAnswer) => (event: MouseEvent) => {
    if (!off && counts(event.nativeEvent)) void client.answerCommand(sessionId, row.id, picked, changes?.rev ?? null).then((result) => { if (!result.ok) setProblem(result.message); });
  };
  const noEnter = (event: KeyboardEvent) => {
    if (event.key === "Enter") event.preventDefault();
  };
  const label = (picked: CommandAnswer, text: string) => (sending === picked ? "Sending" : text);
  const isFile = row.write !== undefined;
  const { helper } = row;
  const what = helper ? "task" : isFile ? "text" : "command";
  return (
    <section ref={card} className="question-card value-card" data-testid="command-card" data-row-id={row.id} aria-label={link ? `${agent} wants to use this server` : `${agent} wants to run a command`}>
      <div className="question-body">
        <div className={link ? undefined : "value-asks"}>
          {link ? (
            <>
              <h2>{helper ? `Let ${words(helper.name)} work here for ${agent}?` : isFile ? <>Let {agent} write <span className="code-order">{words(row.write!)}</span>?</> : `Let ${agent} run this here?`}</h2>
              <p className="question-message">An agent there asks, in its session {words(link.title)}</p>
            </>
          ) : (
            <>
              <AgentIcon name={own} icon={logo?.icon} size={36} />
              <div>
                <h2>Run this with <span className="code-order">{words(list(row.names))}</span>?</h2>
                <p className="question-message">{agent}{on !== undefined && ` on ${on}`} is asking. It uses the {many ? "values" : "value"} for {row.environment}</p>
              </div>
            </>
          )}
        </div>
        <pre className="ask-detail code-order open" data-testid="command-text" tabIndex={0} aria-label={`The whole ${what}`}>{command.text}<i ref={end} className="text-end" aria-hidden /></pre>
        {/* It stays, so that the buttons do not move at the end. */}
        {long && <p className="form-note" data-testid="command-long">{read ? `This is the whole ${what}` : `Scroll to the end of the ${what} before you allow it`}</p>}
        {command.count > 0 && <p className="form-note warning">{command.count === 1 ? "1 hidden character is" : `${command.count} hidden characters are`} shown by code, such as {"<U+202E>"}</p>}
        {link ? <LinkFacts row={row} server={agent} /> : <ul className="facts">
          {row.folder !== "" && <li><Icon name="folder" /><span>In <span className="code-order">{words(row.folder)}</span></span></li>}
          <li><Icon name="server" /><span>The server runs it, not {agent}</span></li>
          <AboutValues names={row.names} cautions={row.cautions} />
          <li className="warn">
            <Icon name="alert" />
            <span>
              {!changes ? "Without Git, ADE can't tell which files changed. Code that it runs" : changes.files === 0 ? "Git shows no changed files. Code that it runs"
                : `${files(changes.files)} changed in this session. Code in ${changes.files === 1 ? "it" : "them"}`} could reveal the {many ? "values" : "value"}
            </span>
            {changes && changes.files > 0 && entry.seeChanges && <button type="button" className="secondary" data-testid="command-changes" onClick={entry.seeChanges}>See changes</button>}
          </li>
        </ul>}
        <p className="form-note error" role="alert">{problem}</p>
      </div>
      <div className="question-actions to-end">
        <button type="button" className="refuse" data-testid="command-no" disabled={off} onClick={answer("no")}>{label("no", "Don't allow")}</button>
        {session?.guarded !== true && !link && <button type="button" className="secondary" data-testid="command-session" title="The same command may run again without asking, until you stop the agent, settle this session, or change a variable" disabled={off || !read} onKeyDown={noEnter} onClick={answer("session")}>{label("session", "Allow in this session")}</button>}
        <button type="button" className="primary" data-testid="command-once" disabled={off || !read} onKeyDown={noEnter} onClick={answer("once")}>{label("once", helper ? "Allow this task" : row.again ? "Allow from now on" : "Allow once")}</button>
      </div>
    </section>
  );
}

/** What is true for everything that another server sends. */
function LinkFacts({ row, server }: { row: CommandRow; server: string }) {
  const { code } = row;
  return (
    <ul className="facts" data-testid="link-facts">
      <li><Icon name="folder" /><span>In a separate copy of the project{row.folder !== "" && <>, in <span className="code-order">{words(row.folder)}</span></>}. {code && <>With the code of {server} at <span className="code-order">{words(code.commit.slice(0, 7))}</span>{code.uncommitted > 0 && `, and ${files(code.uncommitted)} that ${code.uncommitted === 1 ? "is" : "are"} not committed`}</>}</span></li>
      {row.helper ? (
        <>
          {row.helper.model && <li><Icon name="bot" /><span>With the model {words(row.helper.model)}</span></li>}
          <li><Icon name="shield" /><span>It starts in the mode that asks you here before commands and edits. It gets no secret and no connected app of ADE</span></li>
          <li className="warn"><Icon name="alert" /><span>It can read what you can read on this server, and {server} gets its answer and its changes</span></li>
        </>
      ) : row.write === undefined ? (
        <>
          <li><Icon name="key" /><span>It gets the plain variables of this project, and no secret of ADE</span></li>
          <li className="warn"><Icon name="alert" /><span>It can do everything that you can do on this server. ADE did not look at the code that came from {server}</span></li>
        </>
      ) : <li className="warn"><Icon name="alert" /><span>A later command can run what is in this file</span></li>}
      {row.again && <li className="warn" data-testid="command-again"><Icon name="sync" /><span>The same command in the same folder then runs again without asking, also with other code. You can take that back on the map of your servers</span></li>}
    </ul>
  );
}
