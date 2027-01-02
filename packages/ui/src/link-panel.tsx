import type { Access, LinkProject, Level, Server, WaitingAccess } from "@ade/client";
import { useEffect, useRef, useState, type FormEvent, type MouseEvent, type ReactNode } from "react";
import { client } from "./core.ts";
import { Icon } from "./icons.tsx";
import { Menu } from "./menu.tsx";
import { shown, words } from "./page.tsx";
import { couldWords, isMore, isSame, linkKey, NOTHING, projectWords, ruleName, RULES, type LinkLook, type MapLink } from "./server-links.ts";
import { RemoveServer } from "./remove-server.tsx";
import { clientsOf, keyWords, serverName, span } from "./server-words.ts";
import { useClickGuard } from "./use-click-guard.ts";

// The panel beside the map: what one link allows, and a new one.

/** The server that is opened up hears it itself when this app can use it. This is then the yes, too. */
export const saveLink = (to: Server, from: string, access: Access): Promise<unknown> => (to.state === "ready" ? client.at(to.key) : client.home).setLink(to.id!, from, access);

function Panel({ title, close, children }: { title: string; close: () => void; children: ReactNode }) {
  return (
    <aside className="link-panel" data-testid="link-panel" aria-label={title}>
      <header className="panel-header"><h2>{title}</h2><span className="map-gap" /><button type="button" className="icon-button" aria-label="Close" data-testid="link-close" onClick={close}><Icon name="close" /></button></header>
      <div>{children}</div>
    </aside>
  );
}

/** The rules and the projects. Nothing counts before the button: the arrow keys go through the rules. */
function Rules({ from, to, now, projects, action, save }: { from: Server; to: Server; now: Access; /** Those of the server that is opened up, if it has said them. */ projects: LinkProject[] | undefined; action: string; save: (access: Access) => Promise<unknown> }) {
  const [level, setLevel] = useState<Level | undefined>(now.level === "none" ? undefined : now.level);
  const [only, setOnly] = useState(now.projects);
  const [choosing, setChoosing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ words: string; bad: boolean }>();
  const isNew = now.level === "none";
  const counts = JSON.stringify(now);
  // It can change while the panel is open, such as by another app.
  const known = useRef(counts);
  useEffect(() => {
    if (known.current === counts) return;
    known.current = counts;
    setLevel(now.level === "none" ? undefined : now.level);
    setOnly(now.projects);
  }, [counts]);
  const fromName = serverName(from);
  const toName = serverName(to);
  const ready = to.state === "ready";
  const next: Access = { level: level ?? "none", projects: only };
  const changed = level !== undefined && !isSame(next, now);
  const choices = projects ?? [];
  // One that the server doesn't name any more can still be taken out.
  const all = [...choices, ...(only ?? []).filter(({ id }) => !choices.some((one) => one.id === id))];
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!changed || busy || only?.length === 0) return;
    setBusy(true);
    setSaid(undefined);
    const more = isMore(next, now);
    save(next).then(() => setSaid({ words: ready ? "Saved. It counts now" : more ? `Saved. It counts after somebody says yes in an app that uses ${toName}` : `Saved. It counts as soon as ${toName} hears of it`, bad: false }), (error: unknown) => setSaid({ words: words(error), bad: true })).finally(() => setBusy(false));
  };
  const tick = (project: LinkProject, on: boolean) => {
    setOnly(on ? [...(only ?? []), project] : (only ?? []).filter(({ id }) => id !== project.id));
    setSaid(undefined);
  };
  return (
    <form className="link-form" onSubmit={submit}>
      <fieldset>
        <legend>What agents on {fromName} may do on {toName}</legend>
        {RULES.map((rule) => (
          <label key={rule.level} className="server-way"><input type="radio" name="link-level" value={rule.level} data-testid={`link-${rule.level}`} checked={level === rule.level} onChange={() => { setLevel(rule.level); setSaid(undefined); }} /><span>{rule.name}<small>{rule.about}</small></span></label>
        ))}
      </fieldset>
      {(level === "auto" || level === "full") && <p className="form-note warning" data-testid="link-warning"><Icon name="alert" size={14} /><span>{level === "full" ? `As good as a login on ${toName}: a command can do everything that you can do there.` : `After a yes, an agent can send other code to the same command. For the projects you choose, that is as good as a login on ${toName}.`}</span></p>}
      {choosing ? <fieldset>
        <legend>Projects</legend>
        <label className="tick"><input type="radio" name="link-projects" data-testid="link-all" checked={only === null} onChange={() => { setOnly(null); setSaid(undefined); }} /><span>All projects<small>Also those that come later</small></span></label>
        <label className="tick"><input type="radio" name="link-projects" data-testid="link-only" disabled={all.length === 0} checked={only !== null} onChange={() => { setOnly(now.projects ?? []); setSaid(undefined); }} /><span>Only these{all.length === 0 && <small>{projects ? `${toName} has no projects yet` : `ADE asks for them when ${toName} is connected`}</small>}</span></label>
        {only !== null && <div className="link-projects">{all.map((project) => <label key={project.id} className="tick"><input type="checkbox" data-testid="link-project" data-name={project.name} checked={only.some(({ id }) => id === project.id)} onChange={(event) => tick(project, event.target.checked)} /><span>{shown(project.name)}</span></label>)}</div>}
      </fieldset> : (
        <div className="link-line">
          <Icon name="project" /><span>Projects</span><small data-testid="link-projects-now">{projectWords(next)}</small>
          <button type="button" className="text-button" data-testid="link-projects-change" aria-label="Change the projects" onClick={() => setChoosing(true)}>Change</button>
        </div>
      )}
      {(isNew || changed || busy || only?.length === 0 || said) && <div className="link-save">
        <button type="submit" className="primary" data-testid="link-save" disabled={!changed || busy || only?.length === 0}>{busy ? "Saving" : action}</button>
        {said && <p className={said.bad ? "form-note error" : "form-note"} role={said.bad ? "alert" : "status"} data-testid="link-said">{said.words}</p>}
      </div>}
    </form>
  );
}

export function LinkPanel({ link, from, to, servers, look, now, close, reload }: { link: MapLink; from: Server; to: Server; servers: Server[]; look: LinkLook | undefined; now: number; close: () => void; reload: () => Promise<void> }) {
  const [problem, setProblem] = useState("");
  const [sure, setSure] = useState(false);
  const fromName = serverName(from);
  const toName = serverName(to);
  const keep = useRef<HTMLButtonElement>(null);
  useEffect(() => { if (sure) keep.current?.focus(); }, [sure]);
  const save = (access: Access) => saveLink(to, link.from, access).then(reload);
  const remove = () => void save(NOTHING).then(close, (error: unknown) => setProblem(words(error)));
  const projectOf = (id: string) => look?.links.projects.find((project) => project.id === id)?.name ?? "A project that is gone";
  return (
    <Panel title={`${fromName} to ${toName}`} close={close}>
      {link.wants && <Yes wants={link.wants} from={from} to={to} servers={servers} done={reload} />}
      <Rules from={from} to={to} now={link.access} projects={look?.links.projects} action="Save" save={save} />
      <ul className="facts link-facts">
        <li><Icon name="clock" /><span>Last used</span><small>{!link.sure ? "Not known now" : link.lastUsed === null ? "Never" : `${span(link.lastUsed, now)} ago`}</small></li>
        <li><Icon name="lock" /><span>{toName} enforces this rule. {fromName} can't allow itself more{to.state !== "ready" && `. ${toName} can't be asked now, so this is what your computers wrote down`}.</span></li>
      </ul>
      {link.commands.length > 0 && (
        <section className="link-commands">
          <h3>Run without asking</h3>
          <ul data-testid="link-commands">
            {link.commands.map((command) => (
              <li key={JSON.stringify(command)}>
                <div><code className="code-order">{shown(command.command)}</code><small>{shown(projectOf(command.project))}{command.folder && `, in ${shown(command.folder)}`}</small></div>
                <button type="button" className="secondary" aria-label={`Ask again before ${shown(command.command)}`} onClick={() => void client.at(to.key).forgetCommand(link.from, command).then(reload, (error: unknown) => setProblem(words(error)))}>Ask again</button>
              </li>
            ))}
          </ul>
        </section>
      )}
      <p className="form-note error" role="alert">{problem}</p>
      {sure ? (
        <div className="link-remove" role="group" aria-label="Remove link">
          <p>What its agents do on {toName} now ends at once.</p>
          <button type="button" className="secondary error" data-testid="link-remove-sure" onClick={remove}>Remove</button>
          <button ref={keep} type="button" className="secondary" onClick={() => setSure(false)}>Keep it</button>
        </div>
      ) : <button type="button" className="secondary" data-testid="link-remove" onClick={() => setSure(true)}>Remove link</button>}
    </Panel>
  );
}

/** The button that changes nothing. */
const KEEP: Partial<Record<Level, string>> = { none: "Don't allow", read: "Keep it read only", ask: "Keep asking me" };

/** More access that another computer of the group wrote down. It counts only after a yes on the server that is opened up. From the mockup 30. */
export function Yes({ wants, from, to, servers, done }: { wants: WaitingAccess; from: Server; to: Server; servers: Server[]; done: () => Promise<void> }) {
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  /** The one that was clicked. The question can change below it. */
  const [cutting, setCutting] = useState<Server>();
  // One that only controls others can ask for it, too.
  const by = [...servers, ...clientsOf(servers, client.shared())].find(({ id }) => id === wants.by);
  const shared = client.shared();
  const own = wants.by === shared?.me;
  const where = by ? serverName(by) : "a computer that is not in the list";
  // Another server says here who asked. It could name one that it wants to be rid of, so this computer looks at its own copy.
  const copy = shared?.items?.find(({ item }) => item === `access/${to.id}/${wants.from}`);
  const isKnown = to.key === "" || [copy, ...(copy?.others ?? [])].some((one) => one?.by === wants.by);
  const ready = to.state === "ready";
  const box = useRef<HTMLElement>(null);
  // It can turn into another question at any moment.
  const counts = useClickGuard(box, "button", JSON.stringify([wants.from, wants.by, wants.level, wants.projects, wants.now, isKnown]), true);
  const answer = (access: Access) => (event: MouseEvent) => {
    if (!counts(event.nativeEvent)) return;
    setBusy(true);
    setProblem("");
    client.at(to.key).setLink(to.id!, wants.from, access).then(done, (error: unknown) => setProblem(words(error))).finally(() => setBusy(false));
  };
  const [name, there] = [serverName(from), serverName(to)];
  return (
    <section ref={box} className="link-yes" data-testid="link-yes">
      <h3>Give {name} more access?</h3>
      <p className="form-note">{isKnown ? "This change was made on " : `${there} says that this change was made on `}{own ? "this computer" : where}{!own && <>, key <span className="code-order">{keyWords(wants.by)}</span></>}{!isKnown && ". This computer doesn't know of it"}</p>
      <ul className="facts">
        <li className={wants.level === "full" || wants.level === "auto" ? "bad" : "warn"}><Icon name="alert" /><span>{couldWords(wants, name, there)}</span></li>
        <li><Icon name="link" /><span><b>{ruleName(wants.level)}</b>, {projectWords(wants).replace(/^All/, "all")}. {wants.now.level === "none" ? "Now it may do nothing." : `Until you say yes: ${ruleName(wants.now.level)}, ${projectWords(wants.now).replace(/^All/, "all")}.`} Key of {name}: <span className="code-order">{keyWords(wants.from)}</span></span></li>
        {(!own || !isKnown) && <li><Icon name="shield" /><span>If you didn't make this change, {isKnown ? where : "one of your computers"} may be hacked.</span></li>}
      </ul>
      <p className="form-note error" role="alert">{problem}</p>
      <div>
        {by && isKnown && !own && by.id !== to.id && <button type="button" className="quiet-button apart" data-testid="link-yes-cut" disabled={busy} onClick={(event) => { if (counts(event.nativeEvent)) setCutting(by); }}>Cut off {where}</button>}
        <button type="button" className="secondary" data-testid="link-yes-sure" disabled={!ready || busy} onClick={answer({ level: wants.level, projects: wants.projects })}>Allow</button>
        <button type="button" className="primary" data-testid="link-yes-no" disabled={!ready || busy} onClick={answer(wants.now)}>{KEEP[wants.now.level] ?? "Keep it as it is"}</button>
      </div>
      {cutting && <RemoveServer server={cutting} servers={servers} lost close={() => setCutting(undefined)} />}
    </section>
  );
}

function ServerChoice({ label, testId, servers, on, change }: { label: string; testId: string; servers: Server[]; on: Server | undefined; change: (id: string) => void }) {
  return (
    <div className="link-choice">
      <span>{label}</span>
      <Menu testId={testId} label={`${label} ${on ? serverName(on) : "Choose a server"}`} className="pill strong" button={<><Icon name={on?.key === "" ? "laptop" : "server"} /><span className="cut">{on ? serverName(on) : "Choose a server"}</span><Icon name="down" size={14} /></>}>
        {(close) => (
          <div role="menu" aria-label={label} className="menu-items">
            {servers.map((server) => <button key={server.key} type="button" role="menuitemradio" aria-checked={server === on} data-testid={`${testId}-choice`} data-name={server.name} onClick={() => { change(server.id!); close(); }}><span>{serverName(server)}</span>{server === on && <Icon name="check" />}</button>)}
          </div>
        )}
      </Menu>
    </div>
  );
}

export function NewLink({ servers, links, looks, first, close, done, pick }: { servers: Server[]; links: MapLink[]; looks: ReadonlyMap<string, LinkLook>; first: { from: string | undefined; to: string | undefined }; close: () => void; done: (link: { from: string; to: string }) => void; pick: (link: MapLink) => void }) {
  const [ends, setEnds] = useState(first);
  const from = servers.find(({ id }) => id !== undefined && id === ends.from);
  const to = servers.find(({ id }) => id !== undefined && id === ends.to);
  const known = servers.filter(({ id }) => id !== undefined);
  const old = links.find((link) => link.from === ends.from && link.to === ends.to);
  return (
    <Panel title="New link" close={close}>
      <ServerChoice label="Agents on" testId="link-from" servers={known.filter(({ id }) => id !== ends.to)} on={from} change={(id) => setEnds({ ...ends, from: id })} />
      <ServerChoice label="may use" testId="link-to" servers={known.filter(({ id }) => id !== ends.from)} on={to} change={(id) => setEnds({ ...ends, to: id })} />
      {old ? <div className="link-old"><p className="form-note">This link is there already.</p><button type="button" className="secondary" onClick={() => pick(old)}>Show it</button></div>
        : from && to ? (
          <>
            <Rules key={linkKey({ from: from.id!, to: to.id! })} from={from} to={to} now={NOTHING} projects={looks.get(to.id!)?.links.projects} action="Add link" save={(access) => saveLink(to, from.id!, access).then(() => done({ from: from.id!, to: to.id! }))} />
            <p className="form-note">A link goes one way. {serverName(to)} can't use {serverName(from)} because of it.</p>
          </>
        ) : <p className="form-note">A link goes one way: agents on the first server may use the second one.</p>}
    </Panel>
  );
}
