import type { CodeCheck, CodeComment, CodeDetail } from "@ade/client";
import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type FormEvent, type KeyboardEvent } from "react";
import { pickOption } from "./agent-choices.ts";
import { useBegin } from "./begin.ts";
import { openSession } from "./app.ts";
import { client, sendPrompt, useServers } from "./core.ts";
import { Dialog } from "./dialog.tsx";
import { useFolderInfo } from "./folder-info.ts";
import { Icon } from "./icons.tsx";
import { firstTask, isProject, lastPart, refOf, sessionsOf, type Item, type View } from "./issue-lists.ts";
import { rememberFolder, useFolderFor } from "./issue-folders.ts";
import { checkKeys } from "./key-check.ts";
import { Menu } from "./menu.tsx";
import { ModelPicker } from "./model-picker.tsx";
import { FolderMenu, noAgent } from "./new-session.tsx";
import { ServerMenu } from "./server-menu.tsx";
import { makeOutside, takenWords, type Ready } from "./outside-text.ts";
import { shown } from "./page.tsx";
import { serverName } from "./server-words.ts";

// From an item to a session: a new one, or one that works on it already. See "Text from outside" in docs/issues.md.

const AGENT = "ade:last-agent";
const lastAgent = (server: string): string => localStorage.getItem(server === "" ? AGENT : `${AGENT}:${server}`) ?? "";

type Props = { item: Item; view: View; detail: CodeDetail; /** Those with a tick. */ comments: CodeComment[]; /** How many have none. */ left: number; checks: CodeCheck[]; /** Threads on lines that are not resolved. */ open: number };

export function IssueTask({ item, view, detail, comments, left, checks, open }: Props) {
  const failed = useMemo(() => checks.filter(({ state }) => state === "failed"), [checks]);
  const ready = useMemo(() => makeOutside(refOf(item), detail, comments, failed), [item, detail, comments, failed]);
  const sessions = useSyncExternalStore(client.subscribeSessions, client.sessions);
  const mine = sessionsOf(sessions, item).filter(({ live }) => live);
  /** A session, "" for a new one, or what ADE proposes. */
  const [picked, setPicked] = useState<string>();
  const chosen = picked === "" ? undefined : (mine.find(({ id }) => id === picked) ?? mine.find(({ settled }) => !settled));
  const first = firstTask(item, view, { failed: failed.length, open });
  const [text, setText] = useState<string>();
  const [looking, setLooking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const field = useRef<HTMLTextAreaElement>(null);
  const servers = useServers();
  const [place, setPlace] = useState(() => ({ server: servers[0]?.key ?? "", agent: undefined as string | undefined, folder: undefined as string | undefined, options: {} as Record<string, string> }));
  const server = servers.find(({ key }) => key === place.server) ?? servers[0];
  const host = server && client.at(server.key);
  const connected = useSyncExternalStore(client.subscribeConnected, () => host?.isConnected() === true);
  const agents = useSyncExternalStore(client.subscribeAgents, () => host?.agents());
  const wanted = place.agent ?? lastAgent(server?.key ?? "");
  const agent = agents?.some(({ id }) => id === wanted) ? wanted : agents?.length === 1 ? agents[0]!.id : "";
  const proposed = useFolderFor(server?.key ?? "", item, chosen === undefined && connected);
  const folder = (place.folder ?? proposed ?? "").trim();
  const { checked, check } = useFolderInfo(server?.key ?? "", folder, connected && server !== undefined);
  const { options, chosen: begin } = useBegin(server?.key ?? "", agent, connected && server !== undefined, place.options);
  const fits = checked?.info && isProject(checked.info.origin, item);
  const said = (text ?? first).trim();
  const canStart = !busy && said !== "" && (chosen !== undefined || (connected && agent !== "" && folder !== ""));

  /** Asks about a key in the words of the user. What other people wrote is theirs. */
  const clean = (where: Parameters<typeof checkKeys>[1], project: string) => new Promise<string | undefined>((resolve) => checkKeys([said], where, project, (change) => resolve(change(said)), () => resolve(undefined)));
  const go = async () => {
    if (chosen) {
      const text = await clean({ session: chosen.id }, chosen.project);
      if (text === undefined) return false;
      client.open(chosen.id);
      const { outside } = ready;
      const sent = await sendPrompt(chosen.id, text, { outside }, chosen.status !== "done");
      if (!sent.ok) throw new Error(sent.message);
      openSession(chosen.id);
      return true;
    }
    const { info, problem } = await check(folder);
    if (!info) throw new Error(problem);
    const text = await clean({ folder, server: server!.key }, info.project);
    if (text === undefined) return false;
    const session = await host!.createGuarded({
      agent, folder, text, title: shown(detail.title).slice(0, 200), outside: ready.outside, ...(info.git ? { worktree: true } : {}),
      ...(Object.keys(begin).length > 0 ? { options: begin } : {}),
    });
    rememberFolder(server!.key, item, folder);
    localStorage.setItem(server!.key === "" ? AGENT : `${AGENT}:${server!.key}`, agent);
    openSession(session.id);
    return true;
  };
  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    if (!canStart) return;
    setBusy(true);
    setProblem("");
    go().then((gone) => { if (!gone) setBusy(false); }, (error: Error) => {
      setProblem(error.message);
      setBusy(false);
    });
  };
  const keyDown = (event: KeyboardEvent) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey) && !event.nativeEvent.isComposing) submit(event as unknown as FormEvent);
  };
  // The words follow what ADE knows, until the user writes.
  useEffect(() => { if (text === undefined && field.current) field.current.value = first; }, [first]);
  const many = ready.outside.parts.length;
  const strangers = [detail.author, ...comments.map(({ author }) => author)].some(({ trust }) => trust !== "inside");
  return (
    <form className="issue-task" aria-label="Task for an agent" data-testid="issue-task" onSubmit={submit}>
      <div className="task">
        <textarea ref={field} data-testid="issue-text" aria-label="Task" rows={1} spellCheck={false} readOnly={busy} defaultValue={first} onInput={(event) => setText(event.currentTarget.value)} onKeyDown={keyDown} />
        <div className="choices">
          {mine.length > 0 && (
            <Menu testId="issue-session" disabled={busy} button={<><Icon name={chosen ? "sessions" : "plus"} /><span className="cut">{chosen ? `Continue “${shown(chosen.title)}”` : "New session"}</span></>}>
              {(close) => (
                <div role="menu" aria-label="Session" className="menu-items">
                  {mine.map(({ id, title }) => (
                    <button key={id} type="button" role="menuitemradio" aria-checked={id === chosen?.id} data-testid="issue-session-choice" onClick={() => { setPicked(id); close(); }}><Icon name="sessions" /><span>Continue “{shown(title)}”</span>{id === chosen?.id && <Icon name="check" />}</button>
                  ))}
                  <button type="button" role="menuitemradio" aria-checked={!chosen} data-testid="issue-session-new" onClick={() => { setPicked(""); close(); }}><Icon name="plus" /><span>New session</span>{!chosen && <Icon name="check" />}</button>
                </div>
              )}
            </Menu>
          )}
          {!chosen && server && (
            <>
              <ModelPicker
                testId="new-session-agent" agents={agents} agent={agents?.find(({ id }) => id === agent)} name={agents?.find(({ id }) => id === agent)?.name ?? noAgent(agents)} options={options} disabled={busy} server={server.key}
                pickAgent={(agent, options) => setPlace({ ...place, agent, options })} pick={(id, value) => setPlace({ ...place, options: pickOption(options, begin, id, value) })}
              />
              {servers.length > 1 && <ServerMenu runs servers={servers} chosen={server} disabled={busy} pick={(server) => setPlace({ server, agent: undefined, folder: undefined, options: {} })} />}
              <FolderMenu key={server.key} here={server.key === ""} folder={folder} disabled={busy} change={(folder) => { setPlace({ ...place, folder }); setProblem(""); }} failed={setProblem} />
            </>
          )}
          <span className="pill issue-rule" title="Asks before commands. Each yes counts once in this session, and it stays so" data-short={!chosen ? "" : undefined}><Icon name="shield" /><span>Asks before commands</span></span>
          <button type="submit" className="primary" data-testid="issue-start" disabled={!canStart}><Icon name="up" />{busy ? "Sending" : chosen ? "Send to agent" : "Start session"}</button>
        </div>
      </div>
      {!chosen && folder !== "" && checked?.info && fits !== true && (
        <p className="form-note warning" data-testid="issue-other-folder">
          {fits === undefined ? `ADE can't tell whether this folder is ${shown(item.project)}.` : `This folder belongs to ${shown(checked.info.origin!)}, and not to ${shown(item.project)}.`}
        </p>
      )}
      {!chosen && folder === "" && connected && proposed === "" && <p className="form-note">ADE knows no folder of {shown(lastPart(item.project))} on {serverName(server)}. Choose it once, and ADE remembers it.</p>}
      <p className="form-note error" role="alert" data-testid="issue-problem">{problem || (chosen ? "" : checked?.problem)}</p>
      <p className="form-note">
        The agent will read <button type="button" className="text-button" data-testid="issue-look" title="See exactly what it will read" onClick={() => setLooking(true)}>text from {strangers ? "people outside the project" : "other people"}</button>. {chosen?.guarded === false ? "From then on, it" : "It"} asks before commands.
      </p>
      {looking && <WillRead ready={ready} count={many} left={left} close={() => setLooking(false)} />}
    </form>
  );
}

/** Exactly what goes to the agent, part by part. */
function WillRead({ ready, count, left, close }: { ready: Ready; count: number; left: number; close: () => void }) {
  return (
    <Dialog name="will-read" wide title="What the agent will read" about={`${count === 1 ? "1 text" : `${count} texts`}, after your task. ADE tells it that this is information, and not a task.`} close={close}>
      {takenWords(ready).map((words) => <p key={words} className="form-note warning" data-testid="taken-out">{words}</p>)}
      <ol className="outside-parts" data-testid="outside-parts">
        {ready.outside.parts.map(({ title, text }, i) => <li key={i}><h3>{shown(title)}</h3><pre className="code-order">{shown(text)}</pre></li>)}
      </ol>
      {left > 0 && <p className="form-note" data-testid="left-out">{left === 1 ? "1 comment has no tick, so the agent doesn't get it." : `${left} comments have no tick, so the agent doesn't get them.`}</p>}
      <p className="form-note">No words can make sure that an agent doesn't follow such a text. So in this session it asks before every command, and each yes counts only once. What its own settings let it run, it runs without asking.</p>
      <div className="dialog-actions"><button type="button" className="primary" onClick={close}>Close</button></div>
    </Dialog>
  );
}
