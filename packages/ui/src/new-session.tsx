import type { Agent, AgentOption, Server } from "@ade/client";
import { useEffect, useRef, useState, useSyncExternalStore, type FormEvent, type KeyboardEvent } from "react";
import { AgentIcon } from "./agent-icon.tsx";
import { closeNewSession, getScreen, isMac, openSession, openSignIn, subscribeScreen } from "./app.ts";
import { AttachButtons, Attached, useAttachments } from "./attach.tsx";
import { attach, detach, readyToSend, uploadAgain } from "./attachments.ts";
import { client, useServers } from "./core.ts";
import { changeServer, newSession, rememberChoices, restoreChoices } from "./drafts.ts";
import { useFolderInfo } from "./folder-info.ts";
import { showHidden } from "./hidden-characters.ts";
import { Icon } from "./icons.tsx";
import { imagesIn } from "./image-files.ts";
import { checkKeys } from "./key-check.ts";
import { Menu } from "./menu.tsx";
import { ModelMenu } from "./model-menu.tsx";
import { awayWords, serverName, STATES } from "./server-words.ts";

const words = (text: string) => showHidden(text).text;
const NONE: AgentOption[] = [];
/** The name of this form for its images. */
const DRAFT = "";

/** What an agent offered the last time, with the user's choices for this session in it. */
function useAgentOptions(server: string, agent: string, connected: boolean, chosen: Record<string, string>): AgentOption[] {
  const [known, setKnown] = useState<{ server: string; agent: string; options: AgentOption[] }>();
  useEffect(() => {
    if (!connected || agent === "") return;
    let on = true;
    client.server(server)?.options.ofAgent(agent).then((options) => on && setKnown({ server, agent, options }), (error: unknown) => console.warn("options", error));
    return () => void (on = false);
  }, [server, agent, connected]);
  if (known?.agent !== agent || known.server !== server) return NONE;
  const model = known.options.find(({ category }) => category === "model");
  const other = model !== undefined && (chosen[model.id] ?? model.value) !== model.value;
  // Another model can have other efforts. Nobody knows them before it runs, so they are not offered then.
  return known.options.filter((option) => option === model || !other).map((option) => (option.id in chosen ? { ...option, value: chosen[option.id]! } : option));
}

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
  const [error, setError] = useState("");
  const [starting, setStarting] = useState(false);
  const task = useRef<HTMLTextAreaElement>(null);
  const folder = fields.folder.trim();
  const { checked, check } = useFolderInfo(server.key, folder, connected);
  const options = useAgentOptions(server.key, fields.agent, connected, fields.options);
  const attached = useAttachments(DRAFT).all.length > 0;
  const agent = agents?.find(({ id }) => id === fields.agent);

  const change = (part: Partial<typeof fields>) => {
    Object.assign(newSession, part);
    setFields((old) => ({ ...old, ...part }));
  };
  useEffect(() => task.current!.focus(), []);
  // The chosen server can go away while the form is open.
  useEffect(() => {
    if (newSession.server !== fields.server) setFields({ ...newSession });
  }, [server]);
  useEffect(() => {
    if (!agents || agents.some(({ id }) => id === newSession.agent)) return;
    change({ agent: agents.length === 1 ? agents[0]!.id : "", options: {} });
  }, [agents]);

  const pickServer = (key: string) => {
    if (key === server.key) return;
    changeServer(key);
    uploadAgain();
    setError("");
    setFields({ ...newSession });
  };
  const ready = connected && !starting && fields.agent !== "" && folder !== "" && (attached || fields.text.trim() !== "");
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
      ...(Object.keys(fields.options).length > 0 ? { options: fields.options } : {}),
      ...(ready.images.length > 0 ? { images: ready.images } : {}),
    };
    const session = await host.createSession(wanted);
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
  const form = (
      <form className="new-session" aria-label={first && "First task"} onSubmit={submit}>
        {!first && <header>
          <h1>What should the agent do?</h1>
          {canClose && <button type="button" className="icon-button" data-testid="new-session-cancel" aria-label="Cancel" title="Cancel" onClick={closeNewSession}><Icon name="close" /></button>}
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
            {servers.length > 1 && <ServerMenu servers={servers} chosen={server} disabled={starting} pick={pickServer} />}
            <AgentMenu agents={agents} chosen={fields.agent} disabled={starting} connected={connected} signIn={(agent) => openSignIn(agent, { server: server.key })} pick={(agent) => change({ agent, options: {} })} />
            {options.length > 0 && <ModelMenu options={options} disabled={starting} pick={(id, value) => change({ options: options.find((o) => o.id === id)?.category === "model" ? { [id]: value } : { ...fields.options, [id]: value } })} />}
            <FolderMenu key={server.key} here={server.key === ""} folder={fields.folder} disabled={starting} change={(folder) => { change({ folder }); setError(""); }} failed={setError} />
            {info?.git && (
              <Menu testId="worktree" disabled={starting} button={<><Icon name={copy ? "branch" : "folder"} /><span className="cut">{copy ? `New worktree from ${from}` : "Work in this folder"}</span></>}>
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
            <AttachButtons draft={DRAFT} disabled={starting} />
            <button type="submit" className="primary" data-testid="new-session-start" disabled={!ready}><Icon name="up" />{starting ? "Starting" : "Start"}</button>
          </div>
        </div>
        {signedIn !== undefined && signedIn.agent === fields.agent && signedIn.server === server.key && <p className="status with-icon allowed" data-testid="signed-in"><Icon name="check" size={14} />Signed in</p>}
        {info?.git && info.dirty && copy && <p className="form-note warning" data-testid="left-behind">This folder has changes that are not committed. They stay there, and the separate copy doesn't have them.</p>}
        {agents?.length === 0 && <p className="form-note warning">{server.key === "" ? "The server has no agents. Start ADE with ADE_AGENTS set to the path of your agents file." : `${serverName(server)} has no agents yet.`}</p>}
        <p className="form-note error" role="alert" data-testid="new-session-error">{error || checked?.problem}</p>
        <p className="form-note">{connected ? `The agent works with the rights of your account${server.key === "" ? "" : ` on ${serverName(server)}`}. What it does without asking also depends on its own settings.` : awayWords(server)}</p>
      </form>
  );
  return first ? form : <section className="chat new" aria-label="New session">{form}</section>;
}

/** The browser owns the text. The form is drawn again only when the field becomes empty or stops being so. */
function typed(text: string, drawn: string, change: (part: { text: string }) => void): void {
  newSession.text = text;
  if ((text.trim() === "") !== (drawn.trim() === "")) change({ text });
}

function ServerMenu({ servers, chosen, disabled, pick }: { servers: Server[]; chosen: Server; disabled: boolean; pick: (key: string) => void }) {
  return (
    <Menu testId="new-session-server" className="pill strong" disabled={disabled} button={<><Icon name={chosen.key === "" ? "laptop" : "server"} /><span className="cut">{serverName(chosen)}</span></>}>
      {(close) => (
        <div role="menu" aria-label="Server" className="menu-items">
          {servers.map((server) => (
            <button key={server.key} type="button" role="menuitemradio" aria-checked={server === chosen} data-testid="server-choice" data-value={server.name} onClick={() => { pick(server.key); close(); }}>
              <Icon name={server.key === "" ? "laptop" : "server"} />
              <span>{serverName(server)}{server.state !== "ready" && <small>{STATES[server.state].words}</small>}</span>
              {server === chosen && <Icon name="check" />}
            </button>
          ))}
        </div>
      )}
    </Menu>
  );
}

function AgentMenu({ agents, chosen, disabled, connected, signIn, pick }: { agents: Agent[] | undefined; chosen: string; disabled: boolean; connected: boolean; signIn: (agent: string) => void; pick: (agent: string) => void }) {
  const agent = agents?.find(({ id }) => id === chosen);
  const name = agent ? words(agent.name) : !agents ? "Loading" : agents.length === 0 ? "No agents" : "Choose an agent";
  return (
    <Menu testId="new-session-agent" className="pill strong" disabled={disabled || !agents?.length} button={<>{agent && <AgentIcon name={agent.name} icon={agent.icon} />}<span className="cut">{name}</span></>}>
      {(close) => (
        <div role="menu" aria-label="Agent" className="menu-items">
          {agents?.map(({ id, name, icon }) => (
            <button key={id} type="button" role="menuitemradio" aria-checked={id === chosen} data-testid="agent-choice" data-value={id} onClick={() => { pick(id); close(); }}>
              <AgentIcon name={name} icon={icon} />
              <span>{words(name)}</span>
              {id === chosen && <Icon name="check" />}
            </button>
          ))}
          {agent && (
            <button type="button" role="menuitem" className="apart" data-testid="new-session-sign-in" disabled={!connected} onClick={() => { close(); signIn(agent.id); }}>
              <span>Sign in to {words(agent.name)}</span>
            </button>
          )}
        </div>
      )}
    </Menu>
  );
}

function FolderMenu({ here, folder, disabled, change, failed }: { /** The server is on this computer, so its folders are in the dialog of the system. */ here: boolean; folder: string; disabled: boolean; change: (folder: string) => void; failed: (problem: string) => void }) {
  const name = words(folder.trim().replace(/\/+$/, "").split("/").at(-1) ?? "");
  return (
    <Menu testId="folder" panel disabled={disabled} button={<><Icon name="project" /><span className="cut">{name || "Choose a folder"}</span></>}>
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
