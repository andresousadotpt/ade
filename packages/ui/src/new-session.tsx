import type { Agent, AgentOption, ModelRun, SavedSetup, Server } from "@ade/client";
import { useEffect, useRef, useState, useSyncExternalStore, type FormEvent, type KeyboardEvent } from "react";
import { pickOption } from "./agent-choices.ts";
import { closeNewSession, getScreen, isMac, openAdd, openCommands, openCompare, openMarket, openSession, openSignIn, subscribeScreen } from "./app.ts";
import { AttachButtons, Attached, useAttachments } from "./attach.tsx";
import { attach, detach, readyToSend, uploadAgain } from "./attachments.ts";
import { beginOf, useBegin, wholeOf } from "./begin.ts";
import { client, useServers } from "./core.ts";
import { changeServer, newSession, rememberChoices, restoreChoices } from "./drafts.ts";
import { useFolderInfo } from "./folder-info.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { imagesIn } from "./image-files.ts";
import { checkKeys } from "./key-check.ts";
import { Menu } from "./menu.tsx";
import { ModelPicker } from "./model-picker.tsx";
import { firstWords } from "./project-commands.ts";
import { readEdits } from "./shared-values.ts";
import { MOST_MODELS, sameRun, withRun } from "./several.ts";
import { useSetting } from "./synced.ts";
import { ServerMenu } from "./server-menu.tsx";
import { awayWords, serverName } from "./server-words.ts";
import { useCommands } from "./use-commands.ts";
import { AppsMenu, Gaps, PermissionMenu, SetupDialog, SetupMenu } from "./setup-menus.tsx";
import { gapsAfter, justSaved, lookAgain, moreOf, pickSetup, takeOpening, useChoices, useSetup, useSetups } from "./setups.ts";

const words = (text: string) => showHidden(text).text;
/** The name of this form for its images. */
const DRAFT = "";

/**
 * The task and one row of choices. The server checks all of it, because the page can't read folders. `first`: it is a
 * part of the first run, and this is called when a session starts.
 */
export function NewSession({ canClose = false, first }: { canClose?: boolean; first?: () => void }) {
  const signedIn = useSyncExternalStore(subscribeScreen, () => getScreen().signedIn);
  const [fields, setFields] = useState(() => {
    restoreChoices();
    return { ...newSession };
  });
  const servers = useServers();
  const server = servers.find(({ key }) => key === fields.server) ?? servers[0]!;
  const host = client.at(server.key);
  const connected = useSyncExternalStore(client.subscribeConnected, host.isConnected);
  const agents = useSyncExternalStore(client.subscribeAgents, host.agents);
  const [opening] = useState(takeOpening);
  const [error, setError] = useState(opening.problem ?? "");
  const [saving, setSaving] = useState<"new" | "chosen" | undefined>(opening.save ? "new" : undefined);
  const { setups, load } = useSetups();
  const [starting, setStarting] = useState(false);
  const task = useRef<HTMLTextAreaElement>(null);
  const folder = fields.folder.trim();
  const { checked, check } = useFolderInfo(server.key, folder, connected);
  const { options, chosen } = useBegin(server.key, fields.agent, connected, fields.options, fields.setup !== null);
  const always = readEdits(useSetting("edits")) === "never";
  const attached = useAttachments(DRAFT).all.length > 0;
  const agent = agents?.find(({ id }) => id === fields.agent);

  const change = (given: Partial<typeof fields>) => {
    const part = { ...given, missing: gapsAfter(newSession.missing, given) };
    Object.assign(newSession, given.missing ? given : part);
    setFields((old) => ({ ...old, ...(given.missing ? given : part) }));
  };
  const { looking } = useSetup(fields, server.key, connected, change);
  useEffect(() => task.current!.focus(), []);
  // The chosen server can go away while the form is open.
  useEffect(() => {
    if (newSession.server !== fields.server) setFields({ ...newSession });
  }, [server]);
  useEffect(() => {
    if (!agents || agents.some(({ id }) => id === newSession.agent)) return;
    // A setup names its agent. Another one is for the user to choose.
    if (newSession.setup && newSession.agent === "") return;
    change({ agent: agents.length === 1 ? agents[0]!.id : "", options: {} });
  }, [agents]);

  const pickServer = (key: string) => {
    if (key === server.key) return;
    changeServer(key);
    uploadAgain();
    setError("");
    setFields({ ...newSession });
  };
  const choose = (setup: SavedSetup | null) => {
    pickSetup(setup, servers);
    // The browser owns the text.
    task.current!.value = newSession.text;
    setError("");
    setFields({ ...newSession });
    task.current!.focus();
  };
  const ready = connected && !starting && !looking && fields.missing.length === 0 && fields.agent !== "" && folder !== "" && (attached || fields.text.trim() !== "");
  const start = async () => {
    const ready = readyToSend(DRAFT);
    if ("problem" in ready) throw new Error(ready.problem);
    const { info, problem } = await check(folder);
    if (!info) throw new Error(problem);
    const text = newSession.text.trim();
    const clean = await new Promise<((text: string) => string) | undefined>((resolve) => {
      checkKeys([text], { folder, server: server.key }, info.project, resolve, () => resolve(undefined));
    });
    if (!clean) return setStarting(false);
    const wanted = {
      agent: fields.agent, folder, text: clean(text),
      ...(info.git ? { worktree: fields.worktree ?? true } : {}),
      ...(Object.keys(chosen).length > 0 ? { options: chosen } : {}),
      ...(ready.images.length > 0 ? { images: ready.images } : {}),
    };
    const more = moreOf(own, canEdit);
    if (several) {
      const runs = await Promise.all([{ agent: fields.agent, options: chosen }, ...others].map((run) => beginOf(server.key, run)));
      const { agent: _, worktree: __, options: ___, ...task } = { options: {}, worktree: true, ...wanted };
      const [one] = await host.createSeveral({ ...task, setup: null, permission: "ask", apps: null, variables: [], ...more, runs });
      rememberChoices(wanted);
      detach(DRAFT, ready.keys);
      return openCompare(one!.several!.id);
    }
    const session = await (more ? host.createChosen({ ...wanted, ...more }) : host.createSession(wanted));
    rememberChoices(wanted);
    detach(DRAFT, ready.keys);
    openSession(session.id);
    first?.();
  };
  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    if (!ready) return;
    setStarting(true);
    setError("");
    start().catch((problem: Error) => {
      setError(problem.message);
      setStarting(false);
    });
  };
  const keyDown = (event: KeyboardEvent) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey) && !event.nativeEvent.isComposing) submit(event);
  };

  const info = checked?.info;
  const copy = fields.worktree ?? true;
  const from = info?.branch == null ? "the current commit" : words(info.branch);
  const isThere = ({ agent }: ModelRun) => agents?.some(({ id }) => id === agent) === true;
  const canAdd = !first && info?.git === true && info.commits !== false && copy && agent !== undefined;
  const others = canAdd ? fields.others.filter(isThere) : [];
  const several = others.length > 0;
  const add = async (run: ModelRun) => {
    const runs = [{ agent: fields.agent, options: chosen }, ...others];
    const [wanted, ...whole] = await Promise.all([run, ...runs].map((one) => wholeOf(server.key, one)));
    if (!whole.some((one) => sameRun(one, wanted!))) change({ others: withRun(runs, run).slice(1) });
  };
  const all = [fields.agent, ...others.map(({ agent }) => agent)];
  const mayEdit = info?.git === true && copy && all.every((id) => agents?.find((agent) => agent.id === id)?.asks === true);
  const canEdit = mayEdit && !always;
  const choices = useChoices(server.key, info ? folder : undefined);
  /** The chosen agent is there, and was signed out the last time. */
  const outThere = ({ key, state }: Server) => {
    const there = state === "ready" && client.server(key)?.agents()?.find(({ id }) => id === fields.agent);
    return there && there.last?.how === "signed_out" ? `${words(there.name)} needs a sign-in there` : undefined;
  };
  const isForAgent = ({ agents }: { agents?: string[] | null }) => !agents || all.every((id) => agents.includes(id));
  const apps = choices?.apps.filter(isForAgent) ?? [];
  const otherApps = choices?.apps.filter((app) => !isForAgent(app)).map(({ id }) => id) ?? [];
  /** What goes to the server has no app that this agent may not use. */
  const own = { ...fields, options: chosen, apps: fields.apps?.filter((id) => !otherApps.includes(id)) ?? null };
  const model = options.find(({ category }) => category === "model");
  const form = (
      <form className="new-session" aria-label={first && "First task"} onSubmit={submit}>
        {!first && <header>
          <h1>What should the agent do?</h1>
          <div>
          {setups && <SetupMenu setups={setups} servers={servers} chosen={fields.setup} disabled={starting} canSave={connected && agent !== undefined && info !== undefined} pick={choose} save={setSaving} />}
          {canClose && <button type="button" className="icon-button" data-testid="new-session-cancel" aria-label="Cancel" title="Cancel" onClick={closeNewSession}><Icon name="close" /></button>}
          </div>
        </header>}
        <div
          className="task"
          onDragOver={(event) => { if (event.dataTransfer.types.includes("Files")) event.preventDefault(); }}
          onDrop={(event) => { if (event.dataTransfer.files.length > 0) { event.preventDefault(); attach(DRAFT, [...event.dataTransfer.files]); } }}
        >
          <Attached draft={DRAFT} blind={agent?.seesImages === false ? agent.name : undefined} />
          <textarea
            ref={task} data-testid="new-session-text" aria-label="Task" rows={2} spellCheck={false} readOnly={starting} placeholder={first ? "What should the agent do first?" : "Describe the task"}
            defaultValue={fields.text} onInput={(e) => typed(e.currentTarget.value, fields.text, change)} onKeyDown={keyDown}
            onPaste={(event) => { const files = imagesIn(event.clipboardData); if (files.length > 0) { event.preventDefault(); attach(DRAFT, files); } }}
          />
          <div className="choices">
            <AttachButtons draft={DRAFT} disabled={starting} />
            {canEdit && <PermissionMenu chosen={fields.permission} disabled={starting} pick={(permission) => change({ permission })} />}
            {apps.length > 0 && <AppsMenu apps={apps} others={otherApps} chosen={fields.apps} disabled={starting} pick={(apps) => change({ apps })} />}
            <span className="space" />
            {several && <span className="models" role="group" aria-label="Models">
              <Model {...{ agents, options, server: server.key, disabled: starting }} agent={agent!} pick={(run) => change(run)} chosen={chosen} remove={() => { const [next, ...rest] = others; change({ ...next!, others: rest }); }} />
              {others.map((run, i) => <OtherModel key={i} {...{ agents, run, connected, server: server.key, disabled: starting }} pick={(run) => change({ others: others.with(i, run) })} remove={() => change({ others: others.toSpliced(i, 1) })} />)}
            </span>}
            {!several && <ModelPicker
              testId="new-session-agent" end leave={first} agents={agents} agent={agent} name={agent?.name ?? noAgent(agents)} options={options} disabled={starting} server={server.key} signIn={{ disabled: !connected, open: (agent) => openSignIn(agent, { server: server.key }) }}
              pickAgent={(agent, options) => change({ agent, options })} pick={(id, value) => change({ options: pickOption(options, chosen, id, value) })}
            />}
            {canAdd && all.length < MOST_MODELS && <ModelPicker testId="add-model" end adds={fields.agent} agents={agents} agent={undefined} name="Add a model, which gets the same task" options={[]} disabled={starting} server={server.key} pick={() => {}} pickAgent={(agent, options) => void add({ agent, options })} />}
            <button type="submit" className="primary" data-testid="new-session-start" disabled={!ready}><Icon name="up" />{starting ? "Starting" : several ? `Start ${all.length} agents` : "Start"}</button>
          </div>
        </div>
        <div className="choices where">
          {(servers.length > 1 || !first) && <ServerMenu runs note={outThere} servers={servers} chosen={server} disabled={starting} pick={pickServer} add={first ? undefined : () => openAdd("choose")} />}
          <FolderMenu key={server.key} here={server.key === ""} folder={fields.folder} disabled={starting} change={(folder) => { change({ folder }); setError(""); }} failed={setError} />
          {info?.git && (
            <Menu testId="worktree" disabled={starting} button={<><Icon name={copy ? "branch" : "folder"} /><span className="cut">{copy ? `New worktree${several ? "s" : ""} from ${from}` : "Work in this folder"}</span></>}>
              {(close) => (
                <div role="menu" aria-label="Where the agent works" className="menu-items">
                  {([[true, `New worktree from ${from}`, "A separate copy of the project, on its own branch"], [false, "Work in this folder", "The agent changes the files that you see"]] as const).map(([worktree, title, about]) => (
                    <button key={title} type="button" role="menuitemradio" aria-checked={copy === worktree} data-testid="worktree-choice" data-value={worktree} onClick={() => { change({ worktree }); close(); }}>
                      <span>{title}<small>{about}</small></span>
                      {copy === worktree && <Icon name="check" />}
                    </button>
                  ))}
                </div>
              )}
            </Menu>
          )}
        </div>
        {fields.setup && <Gaps gaps={fields.missing} again={{ title: fields.looked.endsWith(" no") ? "Try again" : `Use ${serverName(server)}`, act: () => change(lookAgain) }} />}
        {several && <SeveralNote count={all.length} server={server.key} connected={connected} />}
        {always && fields.permission === "edits" && <p className="form-note" data-testid="always-asks">This agent asks before each edit. You chose that for all servers in Settings.</p>}
        {signedIn !== undefined && signedIn.agent === fields.agent && signedIn.server === server.key && <p className="status with-icon allowed" data-testid="signed-in"><Icon name="check" size={14} />Signed in</p>}
        {info?.git && info.dirty && copy && <p className="form-note warning" data-testid="left-behind">This folder has changes that are not committed. They stay there, and the separate copy doesn't have them.</p>}
        {info?.git && copy && <FirstCommands server={server.key} folder={folder} />}
        {agents?.length === 0 && <p className="form-note warning" data-testid="no-agents">{serverName(server)} has no agents yet. <button type="button" className="text-button" onClick={() => openMarket("agents")}>Get one from the Marketplace</button></p>}
        <p className="form-note error" role="alert" data-testid="new-session-error">{error || checked?.problem}</p>
        <p className="form-note">{connected ? `The agent works with the rights of your account${server.key === "" ? "" : ` on ${serverName(server)}`}. What it does without asking also depends on its own settings.` : awayWords(server)}</p>
      </form>
  );
  if (first) return form;
  return (
    <section className="chat new" aria-label="New session">
      {form}
      {saving && agent && info && (
        <SetupDialog
          old={saving === "chosen" ? fields.setup : null} fields={{ ...own, text: newSession.text }} about={{ agent: agent.name, worktree: copy, permission: mayEdit ? fields.permission : "ask", model: model?.choices.find(({ value }) => value === model.value)?.name ?? null }}
          server={servers.length > 1 && server.id !== undefined ? server : undefined} shares={servers.length > 1} variables={choices?.variables ?? []} project={info.project} close={() => setSaving(undefined)}
          saved={async (id) => {
            const now = (await load())?.find((one) => one.id === id);
            change(now ? justSaved(now, server.key) : { setup: null });
            setSaving(undefined);
          }}
        />
      )}
    </section>
  );
}

type ModelProps = { agents: Agent[] | undefined; server: string; disabled: boolean; remove: () => void; pick: (run: ModelRun) => void };
/** One of several models that get the same task. */
function Model({ agents, agent, options, chosen, server, disabled, pick, remove }: ModelProps & { agent: Agent; options: AgentOption[]; chosen: Record<string, string> }) {
  const name = options.find(({ category }) => category === "model");
  const called = words(name?.choices.find(({ value }) => value === name.value)?.name ?? agent.name);
  return (
    <span className="model-entry">
      <ModelPicker testId="new-session-agent" end agents={agents} agent={agent} name={agent.name} options={options} disabled={disabled} server={server} pickAgent={(agent, options) => pick({ agent, options })} pick={(id, value) => pick({ agent: agent.id, options: pickOption(options, chosen, id, value) })} />
      <button type="button" className="icon-button" data-testid="remove-model" data-value={called} aria-label={`Without ${called}`} title={`Without ${called}`} disabled={disabled} onClick={remove}><Icon name="close" size={14} /></button>
    </span>
  );
}
function OtherModel({ run, connected, ...props }: ModelProps & { run: ModelRun; connected: boolean }) {
  const { options, chosen } = useBegin(props.server, run.agent, connected, run.options);
  const agent = props.agents?.find(({ id }) => id === run.agent);
  return agent && <Model {...props} agent={agent} options={options} chosen={chosen} />;
}

/** How many agents will run, before the user starts them. */
function SeveralNote({ count, server, connected }: { count: number; server: string; connected: boolean }) {
  const [reached, setReached] = useState<string | null>(null);
  useEffect(() => {
    let on = true;
    // An older server has no limits to tell about.
    if (connected) void client.at(server).used().then(({ reached }) => on && setReached(reached), () => {});
    return () => void (on = false);
  }, [server, connected]);
  return (
    <p className={reached ? "form-note warning" : "form-note"} data-testid="several-note">
      {count} agents get this task at the same time, each in its own copy of the project. All of their work counts for your usage limits.{reached && ` ${words(reached)} is reached already. They start anyway, because you start them.`}
    </p>
  );
}

/** What runs in the new copy before the agent starts, and what needs a yes for that. */
function FirstCommands({ server, folder }: { server: string; folder: string }) {
  const { known } = useCommands(server, { folder });
  const told = known && firstWords(known.commands);
  const open = <button type="button" className="text-button" data-testid="first-commands-open" onClick={() => openCommands({ server, of: { folder } })}>Look at them</button>;
  if (known?.problem) return <p className="form-note warning" data-testid="first-commands">The commands of this project can't be used. {words(known.problem)}. {open}</p>;
  return told ? <p className={told.asks ? "form-note warning" : "form-note"} data-testid="first-commands">{words([told.runs, told.asks].filter(Boolean).join(" "))} {open}</p> : null;
}

/** The browser owns the text. The form is drawn again only when the field becomes empty or stops being so. */
function typed(text: string, drawn: string, change: (part: { text: string }) => void): void {
  newSession.text = text;
  if ((text.trim() === "") !== (drawn.trim() === "")) change({ text });
}

/** The button that chooses an agent, when there is none yet. */
export const noAgent = (agents: readonly unknown[] | undefined): string => (!agents ? "Loading" : agents.length === 0 ? "No agents" : "Choose an agent");

export function FolderMenu({ here, folder, disabled, change, failed }: { /** The server is on this computer, so its folders are in the dialog of the system. */ here: boolean; folder: string; disabled: boolean; change: (folder: string) => void; failed: (problem: string) => void }) {
  const name = words(folder.trim().replace(/\/+$/, "").split("/").at(-1) ?? "");
  return (
    <Menu testId="folder" panel disabled={disabled} button={<><Icon name="project" /><span className="cut" title={words(folder)}>{name || "Choose a folder"}</span></>}>
      {(close) => (
        <div className="folder-menu">
          <input
            className="menu-search" type="text" spellCheck={false} placeholder="The full path of a folder" aria-label="Folder" data-testid="new-session-folder" defaultValue={folder}
            onInput={(e) => change(e.currentTarget.value)}
            onKeyDown={(e) => { if (e.key === "Enter" && !e.nativeEvent.isComposing) { e.preventDefault(); close(); } }}
          />
          {here && <button
            type="button" className="secondary" data-testid="new-session-choose"
            onClick={() => window.ade!.pickFolder().then((picked) => { if (picked) { change(picked); close(); } }, () => failed("The folder dialog could not be opened"))}
          >
            {isMac ? "Choose in Finder" : "Choose a folder"}
          </button>}
        </div>
      )}
    </Menu>
  );
}
