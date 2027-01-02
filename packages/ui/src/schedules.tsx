import type { Agent as AgentOf, Allowed, Run, Scheduled, Server } from "@ade/client";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { closeSchedules, openSession, showSchedules, type SchedulesPage } from "./app.ts";
import { getNow, subscribeNow } from "./clock.ts";
import { client, serverByKey, useServers } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { Icon } from "./icons.tsx";
import { moveFocus, shown, words } from "./page.tsx";
import { ScheduleDialog } from "./schedule-dialog.tsx";
import { StartsSection, useHost } from "./schedule-event.tsx";
import { aboutRun, appsWords, endWords, foldRuns, headWords, isEvent, limitWords, many, markOf, momentWords, needsYou, nextWords, pausesWords, RESULTS, shortTimes, spanWords, weekWords, type Line } from "./schedule-words.ts";
import { isClient, serverName, span, STATES } from "./server-words.ts";
import { useRuns, useSchedules, type Answer, type At } from "./use-schedules.ts";
import "./settings.css";
import "./issues.css";
import "./schedules.css";

// The section Schedules, from the mockup 26. See docs/schedules.md.

const LISTS = [
  { id: "all", name: "All schedules", icon: "clock", none: "" },
  { id: "needs_you", name: "Needs you", icon: "alert", none: "No schedule waits for you." },
  { id: "paused", name: "Paused", icon: "pause", none: "No schedule is paused." },
] as const;
const HERE = Intl.DateTimeFormat().resolvedOptions().timeZone;
/** The timer looks every 30 seconds. */
const LATE = 150_000;
const useNow = () => useSyncExternalStore(subscribeNow, getNow);

type Waits = (run: Run | null) => boolean | undefined;
/** What the session of a run says: whether it still waits. Undefined while nobody knows. */
function useWaits(): Waits {
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  return (run) => (run?.session ? sessions.find(({ id }) => id === run.session)?.schedule?.waits : undefined);
}

export default function Schedules({ page }: { page: SchedulesPage }) {
  const { view, open } = page;
  const servers = useServers().filter((server) => !isClient(server));
  const { all, answers, loaded, load } = useSchedules(servers);
  const waits = useWaits();
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<At | "new">();
  const nav = useRef<HTMLElement>(null);
  const inView = (of: SchedulesPage["view"]) => all.filter((at) => (of === "all" ? true : of === "paused" ? at.one.paused !== null : of === "needs_you" ? needsYou(at.one, waits(at.one.last)) : at.server.key === of.server));
  const wanted = query.trim().toLowerCase();
  const found = inView(view).filter(({ server, one }) => [one.name, one.setup.project.name, one.setup.agent.name, one.setup.text, server.name].some((text) => text.toLowerCase().includes(wanted)))
    .sort((a, b) => (a.one.next ?? Infinity) - (b.one.next ?? Infinity) || a.one.name.localeCompare(b.one.name));
  const opened = open && all.find(({ server, one }) => server.key === open.server && one.id === open.id);

  useLayoutEffect(() => nav.current!.querySelector<HTMLElement>("[aria-current]")?.focus(), []);
  useEffect(() => {
    const keyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing || event.defaultPrevented || document.querySelector("dialog[open], .popover")) return;
      event.preventDefault();
      closeSchedules();
      document.querySelector<HTMLElement>('[data-testid="rail-schedules"]')?.focus();
    };
    window.addEventListener("keydown", keyDown);
    return () => window.removeEventListener("keydown", keyDown);
  }, []);

  const pick = (next: SchedulesPage["view"]) => {
    setQuery("");
    showSchedules({ view: next, open: undefined });
  };
  const list = typeof view === "string" ? LISTS.find(({ id }) => id === view)! : undefined;
  return (
    <div className="issues" data-testid="schedules" data-open={opened !== undefined || undefined}>
      <nav ref={nav} className="issue-nav" aria-label="Schedules" onKeyDown={(event) => moveFocus(event, [...nav.current!.querySelectorAll<HTMLElement>("button")])}>
        <h1>Schedules</h1>
        <div className="settings-group">
          {LISTS.map(({ id, name, icon }) => (
            <button key={id} type="button" data-testid="schedule-list" data-list={id} aria-current={view === id || undefined} onClick={() => pick(id)}>
              <Icon name={icon} /><span>{name}</span>{loaded && <small data-testid="schedule-count">{inView(id).length}</small>}
            </button>
          ))}
        </div>
        <div className="settings-group">
          <h2>Servers</h2>
          {servers.map((server) => <ServerRow key={server.key} server={server} answer={answers.get(server.key)} on={typeof view === "object" && view.server === server.key} pick={() => pick({ server: server.key })} />)}
        </div>
      </nav>
      <section className="issue-list" aria-label={list?.name ?? serverName(serverByKey((view as { server: string }).server))}>
        <div className="issue-search">
          <Icon name="search" />
          <input key={JSON.stringify(view)} type="text" data-testid="schedule-search" placeholder="Search schedules" aria-label="Search schedules" spellCheck={false} onInput={(event) => setQuery(event.currentTarget.value)} />
          <button type="button" className="icon-button" data-testid="schedule-new" aria-label="New schedule" title="New schedule" onClick={() => setEditing("new")}><Icon name="plus" /></button>
        </div>
        <div className="issue-rows" data-testid="schedule-rows" onKeyDown={(event) => moveFocus(event, [...event.currentTarget.querySelectorAll<HTMLElement>("button")])}>
          {found.map((at) => <ScheduleRow key={`${at.server.key} ${at.one.id}`} at={at} waits={waits(at.one.last)} open={at === opened} click={() => showSchedules({ view, open: { server: at.server.key, id: at.one.id } })} />)}
          {!loaded && <p className="note">Loading</p>}
          {loaded && found.length === 0 && <p className="note" data-testid="schedule-none">{query !== "" ? "No schedule here has these words." : list?.none || "Nothing is planned here. A schedule starts a saved setup at set times or when something happens, also when this app is closed."}</p>}
        </div>
      </section>
      {opened ? <Detail key={`${opened.server.key} ${opened.one.id}`} at={opened} waits={waits} edit={() => setEditing(opened)} load={() => load(opened.server.key)} close={() => showSchedules({ view, open: undefined })} />
        : <section className="issue-detail issue-nothing" aria-label="Nothing is open"><p className="note">{all.length > 0 ? "Choose one to see what it does and what it found." : ""}</p></section>}
      {editing && (
        <ScheduleDialog
          at={editing === "new" ? undefined : editing} servers={servers} first={typeof view === "object" ? view.server : undefined} close={() => setEditing(undefined)}
          saved={async (key, id) => {
            await load(key);
            setEditing(undefined);
            showSchedules({ view: editing === "new" ? "all" : view, open: id === null ? undefined : { server: key, id } });
          }}
        />
      )}
    </div>
  );
}

function ServerRow({ server, answer, on, pick }: { server: Server; answer: Answer | undefined; on: boolean; pick: () => void }) {
  const now = useNow();
  return (
    <button type="button" data-testid="schedule-server" data-name={server.name} aria-current={on || undefined} title={answer?.problem && shown(answer.problem)} onClick={pick}>
      <Icon name={server.key === "" ? "laptop" : "server"} /><span className="cut">{serverName(server)}</span><small>{timerWords(server, answer, now)}</small>
    </button>
  );
}
/** Whether its timer does its work, as far as this app can know. */
function timerWords(server: Server, answer: Answer | undefined, now: number): string {
  if (server.state !== "ready") return STATES[server.state].words;
  if (!answer) return "";
  if (answer.problem !== undefined) return "No answer";
  if (!answer.schedules!.some(({ next, when, paused }) => next !== null || (isEvent(when) && paused === null))) return "None";
  // The server says its own time, so another clock there changes nothing.
  const since = answer.checkedAt == null ? Infinity : answer.now! - answer.checkedAt + Math.max(0, now - answer.at);
  return since < LATE ? "On time" : since === Infinity ? "Not looked yet" : `Stopped ${span(now - since, now)} ago`;
}

function ScheduleRow({ at: { server, one }, waits, open, click }: { at: At; waits: boolean | undefined; open: boolean; click: () => void }) {
  const now = useNow();
  const mark = markOf(one, waits);
  const host = useHost(one.when, server.key);
  return (
    <button type="button" className="issue-row" data-testid="schedule" data-name={one.name} aria-current={open || undefined} onClick={click}>
      <Agent server={server} one={one} />
      <span className="issue-title cut">{shown(one.name)}</span>
      <span className="issue-age">{one.next !== null ? nextWords(one.next, now) : isEvent(one.when) && one.paused === null ? "Any time" : "Not scheduled"}</span>
      <span className="issue-about">
        <Icon name={server.key === "" ? "laptop" : "server"} />
        <span className="cut">{shown(one.setup.project.name)} on {serverName(server)}</span>
        <span className="issue-label cut">{shortTimes(one.when, host)}</span>
      </span>
      <span className={`status with-icon ${mark.tone}`} data-testid="schedule-mark"><Icon name={mark.icon} />{mark.words}</span>
    </button>
  );
}

function useAgentOf({ server, one }: At) {
  const agents = useSyncExternalStore(client.subscribeAgents, () => client.server(server.key)?.agents());
  return agents?.find(({ id }) => id === (one.agent ?? one.setup.agent.id));
}
function Agent({ server, one }: At) {
  const agent = useAgentOf({ server, one });
  return <AgentIcon name={agent?.name ?? one.setup.agent.name} icon={agent?.icon} />;
}

const nameList = ({ names }: Allowed) => (names.length === 0 ? "" : ` with ${names.map(shown).join(", ")}`);

function Detail({ at: { server, one }, waits, edit, load, close }: { at: At; waits: Waits; edit: () => void; load: () => Promise<void>; close: () => void }) {
  const now = useNow();
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const [allowing, setAllowing] = useState<Run>();
  const { runs, problem: unread } = useRuns(server.key, one.id, one);
  const away = server.state !== "ready";
  const at = client.at(server.key);
  const act = (what: () => Promise<unknown>) => {
    setBusy(true);
    setProblem("");
    what().then(load).catch((error: unknown) => setProblem(words(error))).finally(() => setBusy(false));
  };
  const { setup } = one;
  const agent = useAgentOf({ server, one });
  const host = useHost(one.when, server.key);
  const event = isEvent(one.when);
  const never = runs !== undefined && !runs.some(({ state }) => state !== "missed" && state !== "skipped" && state !== "refused");
  return (
    <section className="issue-detail" data-testid="schedule-detail" aria-label={shown(one.name)}>
      <header className="panel-header">
        <button type="button" className="icon-button issue-back" aria-label="Back to the list" title="Back to the list" onClick={close}><Icon name="back" /></button>
        <p className="schedule-next cut" data-testid="schedule-next" title={one.zone === HERE || event ? undefined : `On the clock in ${shown(one.zone)}. The next time is on the clock here`}>{headWords(one, HERE, now, host)}</p>
        <button type="button" className="quiet-button with-icon" data-testid="schedule-pause" disabled={away || busy || one.paused === "ended"} onClick={() => act(() => at.pauseSchedule(one.id, one.paused === null))}><Icon name={one.paused ? "play" : "pause"} />{one.paused ? "Resume" : "Pause"}</button>
        <button type="button" className="quiet-button with-icon" data-testid="schedule-edit" disabled={away || busy} onClick={edit}><Icon name="edit" />Edit</button>
        <button type="button" className="primary" data-testid="schedule-run" disabled={away || busy || one.working} onClick={() => act(() => at.runNow(one.id))}>{one.working ? "Running" : "Run now"}</button>
      </header>
      <div className="issue-body">
        <h2>{shown(one.name)}</h2>
        <p className="schedule-task" data-testid="schedule-task">{shown(setup.text)}</p>
        {problem && <p className="error" role="alert" data-testid="schedule-problem">{shown(problem)}</p>}
        {away && <p className="settings-note">{serverName(server)} can't be reached now. This is what it said last.</p>}
        <dl className="schedule-facts">
          <div><dt>Agent</dt><dd>{shown(agent?.name ?? setup.agent.name)} on {serverName(server)}</dd></div>
          <div><dt>Project</dt><dd className="code-order">{shown(setup.project.name)}</dd></div>
          <div><dt>Ends</dt><dd>{endWords(one.ends)}</dd></div>
        </dl>
        <StartsSection one={one} server={server} now={now} away={away} load={load} />
        <section className="schedule-may" aria-label="Without asking" data-testid="schedule-may">
          <h3>Without asking</h3>
          <ul className="facts">
            <li><Icon name="shield" /><span>{event ? "What the agent does by itself in the mode that asks, such as reading, and what its own settings let it run. Other commands and edits ask first" : `What the agent does by itself in the mode that asks${setup.permission === "edits" ? ", and it edits files in its copy" : ""}`}</span></li>
            <li><Icon name="servers" /><span>{appsWords(setup, event)}</span></li>
            {one.commands.map((allowed) => <li key={JSON.stringify(allowed)}><Icon name={allowed.names.length > 0 ? "key" : "terminal"} /><span><code className="code-order">{shown(allowed.command)}</code>{nameList(allowed)}</span></li>)}
          </ul>
          <p className="settings-note">{event ? "A question ends the run as Needs you, and the agent waits for your answer. When 2 of them wait already, a message of yours goes on with it." : "Anything else that it would ask ends the run as Needs you."}</p>
        </section>
        {weekWords(one) && <p className="schedule-week">{weekWords(one)}</p>}
        {never && <p className="schedule-week" data-testid="schedule-try">{one.when.kind === "request" ? "It has not run yet. Send it a request and look at what it asks for. Run now takes the last one once more." : event ? "It has not run yet. Run now takes the newest one that is there. Look at what the agent asks for." : "It has not run yet. Press Run now and look at what it asks for, so that it doesn't stop at night."}</p>}
        {unread && !away && <p className="error" role="alert">{shown(unread)}</p>}
        {runs && runs.length > 0 && (
          <ul className="schedule-runs" aria-label="History" data-testid="schedule-runs">
            {foldRuns(runs).map((line) => <LineRow key={line.runs.at(-1)!.id} line={line} one={one} agent={agent} waits={waits} now={now} away={away} allow={setAllowing} />)}
          </ul>
        )}
      </div>
      <footer className="schedule-limits">{limitWords(one)} {pausesWords(one.when)}{one.missed === "once" && !event ? " After missed times it runs once." : ""}</footer>
      {allowing && <AllowDialog one={one} run={allowing} close={() => setAllowing(undefined)} allow={() => at.allowInSchedule(one.id, allowing.id).then(load)} />}
    </section>
  );
}

function LineRow({ line, one, agent, waits, now, away, allow }: { line: Line; one: Scheduled; agent: AgentOf | undefined; waits: Waits; now: number; away: boolean; allow: (run: Run) => void }) {
  const [open, setOpen] = useState(false);
  const [run] = line.runs as [Run, ...Run[]];
  const row = (run: Run, title: string, about: string, more?: React.ReactNode) => {
    const { icon, tone, words } = RESULTS[run.state];
    const isLoud = run.state === "news" || run.state === "failed" || run.state === "needs_you";
    const over = run.state === "needs_you" && waits(run) === false;
    const isNew = run.wanted && !one.commands.some((known) => JSON.stringify([known.command, known.names]) === JSON.stringify([run.wanted!.command, run.wanted!.names]));
    return (
      <li key={run.id} data-testid="schedule-run-line" data-state={run.state}>
        <span className={`schedule-sign ${over ? "" : tone}`}>{run.state === "news" ? <AgentIcon name={agent?.name ?? one.setup.agent.name} icon={agent?.icon} /> : <Icon name={icon} />}</span>
        <div><p>{title}</p><small>{about}</small></div>
        {(isLoud || run.session || isNew || more) && <div className="schedule-actions">
          {isLoud && <span className={`status ${over ? "" : tone}`}><span>{over ? "You looked after it" : words}</span></span>}
          {isNew && <button type="button" className="secondary" data-testid="schedule-allow" disabled={away} onClick={() => allow(run)}>Allow from now on</button>}
          {run.session && <button type="button" className="secondary" data-testid="schedule-session" onClick={() => openSession(run.session!)}>Open session</button>}
          {more}
        </div>}
      </li>
    );
  };
  if (line.runs.length === 1) return row(run, momentWords(run.planned, now), aboutRun(run));
  const more = <button type="button" className="secondary" data-testid="schedule-unfold" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? "Show less" : "Show each"}</button>;
  return (
    <>
      {row({ ...run, session: null, wanted: null }, spanWords(line, now), `Nothing new, ${many(line.runs.length, "run")}`, more)}
      {open && line.runs.map((one) => row(one, momentWords(one.planned, now), aboutRun(one)))}
    </>
  );
}

/** It shows the exact words, because these run at night with nobody there. */
function AllowDialog({ one, run, close, allow }: { one: Scheduled; run: Run; close: () => void; allow: () => Promise<unknown> }) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const { command, names } = run.wanted!;
  const lines = command.split("\n").length;
  const yes = () => {
    setBusy(true);
    allow().then(close, (error: unknown) => {
      setBusy(false);
      setProblem(words(error));
    });
  };
  return (
    <Dialog name="allow-command" title="Allow this command from now on?" about={`In each run of ${shown(one.name)}, also when nobody is there`} close={() => { if (!busy) close(); }}>
      <pre className="schedule-command code-order" data-testid="allow-words">{shown(command)}</pre>
      {lines > 8 && <p className="form-note">It has {lines.toLocaleString("en")} lines. Scroll to read all of them.</p>}
      <ul className="facts">
        {names.length > 0 && <li><Icon name="key" /><span>It gets the values of {names.map(shown).join(", ")}, for development</span></li>}
        <li className="warn"><Icon name="alert" /><span>ADE compares the words, not what they do. Scripts of the project can change, and the agent can change them, too.</span></li>
        <li><Icon name="clock" /><span>Nothing starts now. You can take it out again under Edit.</span></li>
      </ul>
      <p className="dialog-error" role="alert">{problem}</p>
      <div className="dialog-actions">
        <button type="button" className="refuse" disabled={busy} onClick={close}>Cancel</button>
        <button type="button" className="primary" data-testid="allow-now" disabled={busy} onClick={yes}>{busy ? "Saving" : "Allow"}</button>
      </div>
    </Dialog>
  );
}
