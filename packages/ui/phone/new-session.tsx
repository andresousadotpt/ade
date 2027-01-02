import type { ProjectFolder } from "@ade/client";
import { useEffect, useRef, useState, useSyncExternalStore, type FormEvent, type ReactNode } from "react";
import { AgentIcon } from "../src/agent-icon.tsx";
import { pickOption } from "../src/agent-choices.ts";
import { useAgentOptions } from "../src/agent-options.ts";
import { AttachButtons, Attached, useAttachments } from "../src/attach.tsx";
import { attach, detach, readyToSend, uploadAgain } from "../src/attachments.ts";
import { client, useServers } from "../src/core.ts";
import { Dialog } from "../src/dialog.tsx";
import { changeServer, newSession, rememberChoices, restoreChoices } from "../src/drafts.ts";
import { useFolderInfo } from "../src/folder-info.ts";
import { showHidden } from "../src/hidden-characters.ts";
import { Icon } from "../src/icons.tsx";
import { imagesIn } from "../src/image-files.ts";
import { checkKeys } from "../src/key-check.ts";
import { knownProjects } from "../src/kept.ts";
import { Choices } from "../src/model-menu.tsx";
import { awayWords, serverName, STATES } from "../src/server-words.ts";
import { Gaps, PERMISSIONS } from "../src/setup-menus.tsx";
import { aboutSetup, gapsAfter, lookAgain, moreOf, pickSetup, useSetup, useSetups } from "../src/setups.ts";
import { goBack, started } from "./app.ts";

/** The name of this form for its images. */
const DRAFT = "";
const shown = (text: string) => showHidden(text).text;

function useProjects(server: string, connected: boolean): { projects: ProjectFolder[] | undefined; failed: boolean } {
  const [, draw] = useState(0);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (!connected) return;
    let on = true;
    setFailed(false);
    client.at(server).projects().then((projects) => {
      knownProjects.set(server, projects);
      if (on) draw((n) => n + 1);
    }, () => on && setFailed(true));
    return () => void (on = false);
  }, [server, connected]);
  return { projects: knownProjects.get(server), failed };
}

/** The task, and one row for each choice. The server checks all of it. */
export function NewSessionScreen() {
  const [fields, setFields] = useState(() => {
    restoreChoices();
    return { ...newSession };
  });
  const servers = useServers();
  const server = servers.find(({ key }) => key === fields.server) ?? servers[0]!;
  const host = client.at(server.key);
  const connected = useSyncExternalStore(client.subscribeConnected, host.isConnected);
  const agents = useSyncExternalStore(client.subscribeAgents, host.agents);
  const options = useAgentOptions(server.key, fields.agent, connected, fields.options);
  const { projects, failed } = useProjects(server.key, connected);
  const { setups } = useSetups();
  const { setup } = fields;
  // The list has only the projects that were used last.
  const project = projects?.find(({ path }) => path === fields.folder) ?? (setup && fields.folder !== "" ? { path: fields.folder, name: fields.folder.split("/").at(-1)! } : undefined);
  const { checked, check } = useFolderInfo(server.key, project?.path ?? "", connected);
  const hasImages = useAttachments(DRAFT).all.length > 0;
  const [picking, setPicking] = useState<"setup" | "permission" | "server" | "project" | "agent" | "model">();
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState("");
  const task = useRef<HTMLTextAreaElement>(null);
  const agent = agents?.find(({ id }) => id === fields.agent);

  const change = (given: Partial<typeof fields>) => {
    const part = { ...given, missing: given.missing ?? gapsAfter(newSession.missing, given) };
    Object.assign(newSession, part);
    setFields((old) => ({ ...old, ...part }));
  };
  const { looking } = useSetup(fields, server.key, connected, change);
  // A server can leave the group while this is open.
  useEffect(() => {
    if (server.key !== newSession.server) pickServer(server.key);
  }, [server.key]);
  useEffect(() => {
    // A setup names its agent and its project. Others are for the user to choose.
    if (newSession.setup && newSession.agent === "") return;
    if (agents && !agents.some(({ id }) => id === newSession.agent)) change({ agent: agents.length === 1 ? agents[0]!.id : "", options: {} });
  }, [agents]);
  useEffect(() => {
    if (!newSession.setup && projects && !projects.some(({ path }) => path === newSession.folder)) change({ folder: projects[0]?.path ?? "" });
  }, [projects]);

  const pickServer = (key: string) => {
    changeServer(key);
    uploadAgain();
    setError("");
    setFields({ ...newSession });
  };
  const choose = (id: string) => {
    pickSetup(setups?.find((one) => one.id === id) ?? null, servers);
    task.current!.value = newSession.text;
    // Without a setup, the first project is as good as before.
    if (!newSession.setup) Object.assign(newSession, { folder: projects?.some(({ path }) => path === newSession.folder) ? newSession.folder : projects?.[0]?.path ?? "" });
    setError("");
    setFields({ ...newSession });
  };
  const close = () => setPicking(undefined);
  const ready = connected && !starting && !looking && fields.missing.length === 0 && agent !== undefined && project !== undefined && (hasImages || fields.text.trim() !== "");
  const start = async () => {
    const images = readyToSend(DRAFT);
    if ("problem" in images) throw new Error(images.problem);
    const folder = project!.path;
    const { info, problem } = await check(folder);
    if (!info) throw new Error(problem);
    const text = newSession.text.trim();
    const clean = await new Promise<((text: string) => string) | undefined>((resolve) => {
      checkKeys([text], { folder, server: server.key }, info.project, resolve, () => resolve(undefined));
    });
    if (!clean) return setStarting(false);
    const wanted = {
      agent: fields.agent, folder, text: clean(text), worktree: info.git,
      ...(Object.keys(fields.options).length > 0 ? { options: fields.options } : {}),
      ...(images.images.length > 0 ? { images: images.images } : {}),
    };
    const more = moreOf(fields, canEdit);
    const session = await (more ? host.createChosen({ ...wanted, ...more }) : host.createSession(wanted));
    rememberChoices(wanted);
    detach(DRAFT, images.keys);
    started(session.id);
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!ready) return;
    setStarting(true);
    setError("");
    start().catch((problem: Error) => {
      setError(problem.message);
      setStarting(false);
    });
  };
  const typed = (text: string) => {
    newSession.text = text;
    // The browser owns the text. Only the button needs to know whether there is some.
    if ((text.trim() === "") !== (fields.text.trim() === "")) setFields((old) => ({ ...old, text }));
  };

  const info = checked?.info;
  // A session of a phone always gets a separate copy, whatever the setup says.
  const canEdit = info?.git === true && agent?.asks === true;
  const model = options.map((option) => shown(option.choices.find(({ value }) => value === option.value)?.name ?? option.value)).join(", ");
  const where = !projects ? (failed ? "The projects could not be loaded" : connected ? "Loading" : awayWords(server))
    : !project ? "No project there has a session yet" : !info ? "" : info.git ? `New branch from ${info.branch === null ? "the current commit" : shown(info.branch)}` : "It doesn't use Git, so the agent works in the folder itself";
  return (
    <form className="over new-session" data-testid="new-session" aria-label="New session" onSubmit={submit}>
      <header>
        <button type="button" className="icon" aria-label="Close" data-testid="new-session-close" onClick={goBack}><Icon name="close" size={20} /></button>
        <div>
          <h1>New session</h1>
          <p>{connected ? `Runs on ${serverName(server)}` : awayWords(server)}</p>
        </div>
      </header>
      <div className="scroll">
        <div className="task">
          <textarea
            ref={task} autoFocus data-testid="new-session-text" aria-label="Task" rows={4} readOnly={starting} placeholder="What should the agent do?" defaultValue={fields.text}
            onInput={(event) => typed(event.currentTarget.value)}
            onPaste={(event) => { const files = imagesIn(event.clipboardData); if (files.length > 0) { event.preventDefault(); attach(DRAFT, files); } }}
          />
          <Attached draft={DRAFT} blind={agent?.seesImages === false ? agent.name : undefined} />
          <div className="attach-row"><AttachButtons draft={DRAFT} disabled={starting} /></div>
        </div>
        <div className="choice-rows">
          {setups && setups.length > 0 && <Choice testId="pick-setup" label="setup" icon={<Icon name="bookmark" />} title={setup ? shown(setup.name) : "No setup"} about="A saved way to start" disabled={starting} open={() => setPicking("setup")} />}
          {servers.length > 1 && <Choice testId="pick-server" label="server" icon={<Icon name={server.key === "" ? "laptop" : "server"} />} title={serverName(server)} about={server.state === "ready" ? "Server" : STATES[server.state].words} disabled={starting} open={() => setPicking("server")} />}
          <Choice testId="pick-project" label="project" icon={<Icon name="project" />} title={project ? shown(project.name) : "No project"} about={where} disabled={starting || !projects || projects.length === 0} open={() => setPicking("project")} />
          <Choice testId="pick-agent" label="agent" icon={agent ? <AgentIcon name={agent.name} icon={agent.icon} /> : <Icon name="bot" />} title={agent ? shown(agent.name) : !agents ? "Loading" : agents.length === 0 ? "No agents" : "Choose an agent"} about="Agent" disabled={starting || !agents?.length} open={() => setPicking("agent")} />
          {options.length > 0 && <Choice testId="pick-model" label="model" icon={<Icon name="think" />} title={model} about={options.map(({ name }) => shown(name)).join(", ")} disabled={starting} open={() => setPicking("model")} />}
          {canEdit && <Choice testId="pick-permission" label="permission" icon={<Icon name="shield" />} title={PERMISSIONS.find(({ id }) => id === fields.permission)!.title} about="What it does without asking" disabled={starting} open={() => setPicking("permission")} />}
        </div>
        {setup && <Gaps gaps={fields.missing} again={{ title: fields.looked.endsWith(" no") ? "Try again" : `Use ${serverName(server)}`, act: () => change(lookAgain) }} />}
        {setup && !looking && fields.missing.length === 0 && <p className="form-note" data-testid="setup-apps">{fields.appNames === null ? "The agent gets all apps that this project may use." : fields.appNames.length === 0 ? "This setup gives the agent no apps." : `The agent gets only these apps: ${fields.appNames.map(shown).join(", ")}.`}</p>}
        {info?.git && info.dirty && <p className="form-note warning" data-testid="left-behind">This project has changes that are not committed. They stay on the computer, and the agent doesn't see them.</p>}
        {projects?.length === 0 && <p className="form-note" data-testid="no-projects">To use a project here, start its first session on a computer.</p>}
        <p className="form-note error" role="alert" data-testid="new-session-error">{error || checked?.problem}</p>
      </div>
      <footer><button type="submit" className="primary" data-testid="new-session-start" disabled={!ready}>{starting ? "Starting" : "Start session"}</button></footer>
      {picking === "setup" && <Pick title="Setup" about="Make and change them on a computer" close={close} all={[{ id: "", name: "No setup", about: "", icon: <Icon name="minus" /> }, ...setups!.map((one) => ({ id: one.id, name: shown(one.name), about: aboutSetup(one, servers), icon: <Icon name="bookmark" /> }))]} chosen={setup?.id ?? ""} pick={choose} />}
      {picking === "permission" && <Pick title="Permission" about="What the agent does without asking" close={close} all={PERMISSIONS.map(({ id, title, about }) => ({ id, name: title, about, icon: <Icon name="shield" /> }))} chosen={fields.permission} pick={(id) => change({ permission: id as typeof fields.permission })} />}
      {picking === "server" && <Pick title="Server" about="Where the agent works" close={close} all={servers.map((one) => ({ id: one.key, name: serverName(one), about: one.state === "ready" ? "" : STATES[one.state].words, icon: <Icon name={one.key === "" ? "laptop" : "server"} /> }))} chosen={server.key} pick={pickServer} />}
      {picking === "project" && <Pick title="Project" about="Those that have a session on this server" close={close} all={(projects ?? []).map(({ path, name }) => ({ id: path, name: shown(name), about: shown(path), icon: <Icon name="project" /> }))} chosen={fields.folder} pick={(folder) => change({ folder })} />}
      {picking === "agent" && <Pick title="Agent" about={`The agents on ${serverName(server)}`} close={close} all={(agents ?? []).map(({ id, name, icon }) => ({ id, name: shown(name), about: "", icon: <AgentIcon name={name} icon={icon} /> }))} chosen={fields.agent} pick={(agent) => change({ agent, options: {} })} />}
      {picking === "model" && (
        <Dialog name="pick" title="Model" about={`What ${agent ? shown(agent.name) : "the agent"} offers`} close={close}>
          <div className="picks"><Choices options={options} pick={(id, value) => { change({ options: pickOption(options, fields.options, id, value) }); close(); }} /></div>
        </Dialog>
      )}
    </form>
  );
}

function Choice({ testId, label, icon, title, about, disabled, open }: { testId: string; label: string; icon: ReactNode; title: string; about: string; disabled: boolean; open: () => void }) {
  return (
    <button type="button" data-testid={testId} aria-label={`Change the ${label}: ${title}`} aria-haspopup="dialog" disabled={disabled} onClick={open}>
      {icon}
      <span>{title}{about && <small>{about}</small>}</span>
      <span className="change" aria-hidden>Change</span>
    </button>
  );
}

type One = { id: string; name: string; about: string; icon: ReactNode };
function Pick({ title, about, all, chosen, pick, close }: { title: string; about: string; all: One[]; chosen: string; pick: (id: string) => void; close: () => void }) {
  return (
    <Dialog name="pick" title={title} about={about} close={close}>
      <div className="picks" role="radiogroup" aria-label={title}>
        {all.map(({ id, name, about, icon }) => (
          <button key={id} type="button" role="radio" aria-checked={id === chosen} data-testid="pick-choice" data-value={id} onClick={() => { if (id !== chosen) pick(id); close(); }}>
            {icon}
            <span>{name}{about && <small className="code-order">{about}</small>}</span>
            {id === chosen && <Icon name="check" />}
          </button>
        ))}
      </div>
    </Dialog>
  );
}
